#![cfg_attr(feature = "nightly", feature(error_generic_member_access))]

//! The connection engine under `transit-client` and `transit-server`. You
//! won't need it unless you're building one of those.

mod flight;
mod io;
mod registry;

use std::{borrow::Cow, io::ErrorKind, mem, pin::pin, sync::Arc, time::Duration};

use async_lock::{Semaphore, SemaphoreGuardArc};
use futures::{
    AsyncRead, AsyncReadExt, AsyncWrite, SinkExt,
    channel::{
        mpsc::{self, SendError},
        oneshot::{self, Canceled},
    },
    future::{self, Either},
};
use snafu::prelude::*;
use tracing::{debug, trace, warn};
use transit_core::{
    InternalError, Routable,
    frame::{
        self, Buffer, Direction, FrameTooLong, MIN_FRAME_LEN, MessageId, MetaResponse,
        PFRAME_OVERHEAD, RequestId,
    },
};
use transit_macros::core_error;
use transit_rt::{
    Runtime,
    cancel::CancellationToken,
    send::{ArchSend, ArchSync},
};

pub use crate::io::FrameIOError;
use crate::{
    flight::{InFlight, InFlightCounter},
    registry::{MessageError, Registry},
};

#[derive(Clone, Debug)]
pub struct PeerOptions {
    /// Requests at once.
    pub max_in_flight: usize,
    /// The longest allowed frame (bidirectional)
    pub max_len: usize,
    /// Accept the dispatch bit, i.e. are a client
    pub dispatch: bool,
    /// `Some` to close the connection when idle
    pub idle: Option<Idle>,
    /// Compress responses above 512B
    pub compress: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Idle {
    /// Send a goaway after this long with no new frames.
    pub timeout: Duration,
    /// How long to keep reading after the goaway.
    pub goaway_grace: Duration,
}

#[core_error]
pub enum RequestError {
    #[snafu(display("tx was dropped"))]
    Tx { source: Canceled },

    #[snafu(display("send failed"))]
    Send { source: SendError },
}

#[core_error]
pub enum ConnectionError {
    #[snafu(display("{source}"), context(false))]
    FrameTooLong { source: FrameTooLong },

    #[snafu(display("failed to decode"))]
    Decode { source: bitcode::Error },

    #[snafu(display("connection closed"))]
    Closed,

    #[snafu(display("error sending request"))]
    Request { source: RequestError },

    #[snafu(display("{source}"))]
    Protocol { source: MessageError },
}

pub trait RequestHandler: ArchSend + ArchSync + Sized + 'static {
    fn handle<'a>(
        self: &'a Arc<Self>,
        id: RequestId,
        dframe: &'a [u8],
        peer: &'a Arc<Peer<Self>>,
    ) -> impl Future<Output = Option<Vec<u8>>> + ArchSend + 'a;

    fn internal<'a>(
        self: &'a Arc<Self>,
        id: RequestId,
        error: InternalError,
    ) -> impl Future<Output = Option<Vec<u8>>> + ArchSend + 'a;
}

pub struct Peer<Q: RequestHandler> {
    tx: mpsc::Sender<Vec<u8>>,
    notify: CancellationToken,

    permits: Semaphore,
    incoming: Arc<Semaphore>,
    in_flight: InFlightCounter,

    requests: Arc<Q>,
    responses: Arc<Registry>,

    opts: PeerOptions,
}

impl<Q: RequestHandler> Peer<Q> {
    pub fn start<Rt: Runtime, IO: AsyncRead + AsyncWrite + Unpin + ArchSend + 'static>(
        io: IO,
        requests: Arc<Q>,
        opts: PeerOptions,
    ) -> (Arc<Self>, impl Future<Output = ()> + ArchSend + 'static) {
        let notify = CancellationToken::new();
        let (read, write) = io.split();
        let (tx, rx) = mpsc::channel(opts.max_in_flight);

        let this = Arc::new(Self {
            tx,
            permits: Semaphore::new(opts.max_in_flight),
            incoming: Arc::new(Semaphore::new(opts.max_in_flight)),
            in_flight: InFlightCounter::default(),
            requests,
            responses: Registry::new(notify.clone(), opts.max_len),
            notify: notify.clone(),
            opts,
        });

        let done = {
            let this = Arc::clone(&this);

            async move {
                let writer = io::encode_thread::<Rt, _, _>(write, rx, notify);
                future::join(this.read::<Rt, _>(read), writer).await;
            }
        };

        (this, done)
    }

    pub fn notify(&self) -> &CancellationToken {
        &self.notify
    }

    pub fn requests(&self) -> &Arc<Q> {
        &self.requests
    }

    pub fn in_flight(&self) -> usize {
        self.in_flight.count()
    }

    pub async fn run_until_closed<F: Future>(&self, fut: F) -> Option<F::Output> {
        self.notify.run_until_cancelled(fut).await
    }

    pub async fn send(&self, wframe: Vec<u8>) -> Result<(), SendError> {
        self.tx.clone().send(wframe).await
    }

    async fn read<Rt: Runtime, R: AsyncRead + Unpin + ArchSend>(self: Arc<Self>, mut read: R) {
        let mut draining = false;

        let job = async {
            loop {
                let Some(next) = self.next::<Rt, _>(&mut read, &mut draining).await else {
                    trace!("Connection idle, closing");
                    return true;
                };

                let frame = match next {
                    Ok(frame) => frame,
                    Err(FrameIOError::Read { source, .. })
                        if source.kind() == ErrorKind::UnexpectedEof =>
                    {
                        trace!("Peer disconnected");
                        return true;
                    }
                    Err(e) => {
                        warn!(
                            "Failed to decode frame, closing connection. Full report:\n{}",
                            snafu::Report::from_error(e).to_string()
                        );
                        return false;
                    }
                };

                if !self.frame::<Rt>(frame).await {
                    return false;
                }
            }
        };

        match self.notify.run_until_cancelled(job).await {
            Some(true) => self.close().await,
            Some(false) => self.notify.cancel(),
            None => debug!("Peer cancelled"),
        }
    }

    async fn next<Rt: Runtime, R: AsyncRead + Unpin + ArchSend>(
        &self,
        read: &mut R,
        draining: &mut bool,
    ) -> Option<Result<Vec<u8>, FrameIOError>> {
        let mut framejob = pin!(io::next::<Rt, _>(read, self.opts.max_len));

        let Some(idle) = self.opts.idle else {
            return Some(framejob.await);
        };

        loop {
            let empty = pin!(self.in_flight.empty());
            if let Either::Left((next, _)) = future::select(framejob.as_mut(), empty).await {
                return Some(next);
            }

            let wait = match *draining {
                true => idle.goaway_grace,
                false => idle.timeout,
            };

            match future::select(framejob.as_mut(), pin!(Rt::sleep(wait))).await {
                Either::Left((next, _)) => return Some(next),
                Either::Right(_) if self.in_flight() > 0 => continue,
                Either::Right(_) if *draining => return None,
                Either::Right(_) => {
                    trace!("Connection idle, sending goaway");
                    *draining = true;

                    if self.goaway().await.is_err() {
                        return None;
                    }
                }
            }
        }
    }

    async fn goaway(&self) -> Result<(), SendError> {
        let wframe = frame::pwframe_encode(MessageId::empty(MetaResponse::new(true, false)), &[])
            .expect("Just a message id, shouldn't be too long");

        self.send(wframe).await
    }

    async fn close(&self) {
        let drained = self.notify.run_until_cancelled(async {
            let mut permits = Vec::with_capacity(self.opts.max_in_flight);
            for _ in 0..self.opts.max_in_flight {
                permits.push(self.incoming.acquire_arc().await);
            }
        });

        if drained.await.is_some() {
            self.tx.clone().close_channel();
        }
    }

    async fn frame<Rt: Runtime>(self: &Arc<Self>, frame: Vec<u8>) -> bool {
        if frame.len() < MIN_FRAME_LEN {
            warn!("Frame too short, closing connection");
            return false;
        }

        let mut cdframe = frame.as_slice();
        let msgid = MessageId::from(u64::from_le_bytes(cdframe.consume_array()));

        match msgid.direction() {
            Direction::Request(req) if req.dispatch() == self.opts.dispatch => {
                if cdframe.len() < mem::size_of::<RequestId>() {
                    warn!("Request frame too short, closing connection");
                    return false;
                }

                let in_flight = self.in_flight.acq();

                match self.incoming.try_acquire_arc() {
                    Some(permit) => {
                        Rt::spawn(Arc::clone(self).request(frame, Some(permit), in_flight));
                    }
                    None => Arc::clone(self).request(frame, None, in_flight).await,
                }
            }
            Direction::Request(_) => {
                warn!("Got a request with the wrong dispatch bit, ignoring");
            }
            Direction::Response(_) => self.responses.handle(msgid, cdframe).await,
        }

        true
    }

    async fn request(
        self: Arc<Self>,
        frame: Vec<u8>,
        permit: Option<SemaphoreGuardArc>,
        in_flight: InFlight,
    ) {
        let _permit = permit;
        let _in_flight = in_flight;

        let mut cdframe = frame.as_slice();
        let mut msgid = MessageId::from(u64::from_le_bytes(cdframe.consume_array()));
        let id = u64::from_le_bytes(cdframe.consume_array());

        trace!(msgid = hex::encode(msgid.to_bytes()), "Received request");

        msgid.set_meta(MetaResponse::new(false, false));

        let result = match msgid.has_equivalent_stability() {
            true if _permit.is_none() => {
                warn!(
                    msgid = hex::encode(msgid.to_bytes()),
                    "Too many requests in flight, returning internal error"
                );

                match self
                    .requests
                    .internal(
                        id,
                        InternalError {
                            message: "too many requests in flight".to_string(),
                        },
                    )
                    .await
                {
                    Some(result) => result,
                    None => {
                        msgid.set_meta(MetaResponse::new(false, true));
                        vec![]
                    }
                }
            }
            true => {
                let dframe = if msgid.compressed() {
                    registry::decompress(cdframe, self.opts.max_len)
                        .ok()
                        .map(Cow::Owned)
                } else {
                    Some(Cow::Borrowed(cdframe))
                };

                match dframe {
                    Some(dframe) => match self.requests.handle(id, dframe.as_ref(), &self).await {
                        Some(result) if PFRAME_OVERHEAD + result.len() <= self.opts.max_len => {
                            result
                        }
                        Some(result) => {
                            warn!(
                                msgid = hex::encode(msgid.to_bytes()),
                                len = result.len(),
                                "Response too large, returning internal error"
                            );

                            self.requests
                                .internal(
                                    id,
                                    InternalError {
                                        message: "response too large".to_string(),
                                    },
                                )
                                .await
                                .unwrap_or_default()
                        }
                        None => {
                            msgid.set_meta(MetaResponse::new(false, true));
                            vec![]
                        }
                    },
                    None => {
                        match self
                            .requests
                            .internal(
                                id,
                                InternalError {
                                    message: "decompression failed".to_string(),
                                },
                            )
                            .await
                        {
                            Some(result) => result,
                            None => {
                                msgid.set_meta(MetaResponse::new(false, true));
                                vec![]
                            }
                        }
                    }
                }
            }
            false => {
                msgid.set_stability();
                vec![]
            }
        };

        msgid.set_compressed(self.opts.compress && !result.is_empty());

        let Ok(pwframe) = frame::pwframe_encode(msgid, result.as_slice()) else {
            warn!(
                msgid = hex::encode(msgid.to_bytes()),
                "Response too long, dropping it"
            );
            return;
        };

        let Ok(_) = self.send(pwframe).await else {
            warn!("Rx was dropped, closing connection.");
            self.notify.cancel();
            return;
        };
    }
}

impl<Q: RequestHandler> Peer<Q> {
    pub fn options(&self) -> &PeerOptions {
        &self.opts
    }

    pub async fn call<R: Routable>(
        &self,
        q: R::Request,
        id: MessageId,
        to: RequestId,
    ) -> Result<R::Response, ConnectionError> {
        let dframe = bitcode::encode(&q);
        let wframe = frame::qwframe_encode(id, to, dframe)?;
        let (tx, rx) = oneshot::channel();

        trace!(
            msgid = hex::encode(id.to_bytes()),
            to = hex::encode(to.to_le_bytes()),
            "Sending request"
        );

        let dframe = self
            .notify
            .run_until_cancelled(async move {
                let _permit = self.permits.acquire().await;
                let _in_flight = self.in_flight.acq();

                let mut txs = self.responses.txs.write().await;
                txs.retain(|_, tx| !tx.is_canceled());
                txs.insert(id.tail(), tx);
                drop(txs);

                self.send(wframe).await.context(SendSnafu)?;
                rx.await.context(TxSnafu)
            })
            .await
            .context(ClosedSnafu)?
            .context(RequestSnafu)?
            .context(ProtocolSnafu)?;

        let res = bitcode::decode(&dframe).context(DecodeSnafu)?;
        Ok(res)
    }
}

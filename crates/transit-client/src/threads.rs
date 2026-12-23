use std::{mem, sync::Arc};

use futures::{AsyncRead, Sink, SinkExt, Stream, StreamExt, lock::Mutex};
use tracing::{debug, trace, warn};
use transit_core::frame::{self, *};
use transit_macros::core_error;
use transit_rt::{Runtime, cancel::CancellationToken, send::ArchSend};

use crate::{connection::Registry, dispatch::DispatchRegistry};

#[core_error]
pub enum MessageError {
    #[snafu(display("unknown route"))]
    UnknownRoute,

    #[snafu(display("stability mismatch"))]
    StabilityMismatch,

    #[snafu(display("service unavailable (goaway)"))]
    Goaway,
}

pub(super) async fn frame_decode_thread<
    Rt: Runtime,
    R: AsyncRead + Unpin + ArchSend,
    T: Sink<Vec<u8>> + Unpin,
>(
    mut reader: R,
    max_len: usize,
    tx: Arc<Mutex<Registry>>,
    mut dtx: T,
    notify: CancellationToken,
) {
    debug!("Frame decode thread started");

    let job = async {
        loop {
            let frame = match frame::next::<Rt, _>(&mut reader, max_len).await {
                Ok(frame) => frame,
                Err(err) => {
                    warn!(
                        "Error reading frame, closing connection. Full report:\n{}",
                        snafu::Report::from_error(err).to_string()
                    );
                    notify.cancel();
                    return;
                }
            };

            if frame.len() < MIN_FRAME_LEN {
                warn!("Frame less than minimum size, ignoring");
                continue;
            }

            let mut dframe = frame.as_slice();
            let msgid = MessageId::from(u64::from_le_bytes(dframe.consume_array()));
            let meta = match msgid.direction() {
                Direction::Request(req) if req.dispatch() => {
                    if dtx.send(frame).await.is_err() {
                        debug!("drx dropped, shutting down");
                        notify.cancel();
                    };

                    continue;
                }
                Direction::Request(_) => {
                    warn!("Got a non-dispatch request from the server, ignoring");
                    continue;
                }
                Direction::Response(res) => res,
            };

            let mut txs = tx.lock().await;
            let tx = txs.remove(&msgid.tail());
            let empty = txs.is_empty();
            drop(txs);

            let Some(tx) = tx else {
                debug!(
                    msgid = hex::encode(msgid.to_bytes()),
                    "Unknown message id, ignoring"
                );
                continue;
            };

            let res = if meta.goaway() {
                if empty {
                    debug!("Server sent goaway, new requests will reconnect");
                    notify.cancel();
                }

                Err(GoawaySnafu.build())
            } else if meta.unknown() {
                Err(UnknownRouteSnafu.build())
            } else if !msgid.has_equivalent_stability() {
                Err(StabilityMismatchSnafu.build())
            } else {
                Ok(dframe.to_vec())
            };

            trace!(msgid = hex::encode(msgid.to_bytes()), "Received response");
            let Ok(_) = tx.send(res) else {
                warn!(
                    msgid = hex::encode(msgid.to_bytes()),
                    "rx dropped, ignoring"
                );
                continue;
            };
        }
    };

    if notify.run_until_cancelled(job).await.is_none() {
        warn!("Frame decode thread cancelled");
    }
}

pub(super) async fn dispatch_thread<
    Rt: Runtime,
    R: Stream<Item = Vec<u8>> + Unpin,
    T: Sink<Vec<u8>> + ArchSend + Clone + Unpin + 'static,
>(
    mut rx: R,
    tx: T,
    drx: Arc<DispatchRegistry>,
    notify: CancellationToken,
) {
    debug!("Dispatch thread started");

    let job = async {
        loop {
            // {message id}{stream id}{dframe}
            let qframe = match rx.next().await {
                Some(frame) => frame,
                None => {
                    trace!("rx dropped, closing connection");
                    notify.cancel();
                    return;
                }
            };

            if qframe.len() < MIN_FRAME_LEN + mem::size_of::<StreamId>() {
                warn!("Frame less than minimum size, ignoring");
                continue;
            }

            let mut tx = tx.clone();
            let notify = notify.clone();
            let drx = Arc::clone(&drx);

            Rt::spawn(async move {
                let mut dframe = qframe.as_slice();
                let msgid = MessageId::from(u64::from_le_bytes(dframe.consume_array()));
                let streamid = StreamId::from_le_bytes(dframe.consume_array());

                let mut pid = msgid;
                pid.set_meta(MetaResponse::new(false, false));

                let mut pframe;

                if !msgid.has_equivalent_stability() {
                    let fixed = pid.with_stability();
                    pframe = fixed.to_bytes().to_vec();
                } else if let Some(pdframe) = drx.run(streamid, dframe).await {
                    pframe = Vec::with_capacity(pdframe.len() + mem::size_of::<MessageId>());
                    pframe.extend(pid.to_bytes());
                    pframe.extend(dframe);
                } else {
                    pid.set_meta(MetaResponse::new(false, true));
                    pframe = pid.to_bytes().to_vec();
                }

                if tx.send(pframe).await.is_err() {
                    trace!("rx dropped, shutting down");
                    notify.cancel();
                }
            });
        }
    };

    if notify.run_until_cancelled(job).await.is_none() {
        warn!("Frame decode thread cancelled");
    }
}

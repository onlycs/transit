#![cfg_attr(feature = "nightly", feature(error_generic_member_access))]

pub mod connection;
pub mod dispatch;
mod threads;
pub mod transport;

use std::{marker, sync::Arc, time::Duration};

use async_lock::Semaphore;
use futures::{AsyncReadExt, channel::mpsc, lock::Mutex};
use snafu::{AsErrorSource, prelude::*};
use tracing::{debug, info};
use transit_core::{
    DispatchRx, InternalSnafu, Routable, Route,
    frame::{self, MAX_FRAME_LEN, MessageId, MetaRequest, PFRAME_OVERHEAD},
};
use transit_macros::core_error;
use transit_rt::{Runtime, cancel::CancellationToken, send::ArchSend};

use crate::{
    connection::{Connection, ConnectionError, Registry},
    dispatch::DispatchRegistry,
    transport::ClientTransport,
};

#[core_error]
pub enum RouteError<E: AsErrorSource> {
    #[snafu(display("{source}"), context(false))]
    Inner { source: ConnectionError },

    #[snafu(display("connection failed"))]
    Connect { source: E },

    #[snafu(display("failed to generate message id"))]
    MessageId { source: getrandom::Error },

    #[snafu(display("timed out"))]
    Timeout,
}

#[derive(Clone)]
pub struct ClientOptions {
    pub timeout: Duration,
    pub max_in_flight: usize,
    pub max_response_len: usize,
}

impl Default for ClientOptions {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(60),
            max_in_flight: 64,
            max_response_len: 5 * 1024 * 1024,
        }
    }
}

pub struct TransitClient<Rt: Runtime, Tr: ClientTransport> {
    connection: Mutex<Arc<Connection>>,
    connect_opts: Tr::ConnectOptions,
    client_opts: ClientOptions,
    dispatch: Arc<DispatchRegistry>,
    _rt: marker::PhantomData<Rt>,
}

impl<Rt: Runtime, Tr: ClientTransport> TransitClient<Rt, Tr> {
    async fn connection(&self) -> Result<Arc<Connection>, Tr::ConnectError> {
        let mut conn = self.connection.lock().await;

        if conn.closed.is_cancelled() {
            info!("Connection closed, reconnecting");
            *conn = Arc::new(
                Self::_connect(
                    &self.connect_opts,
                    &self.client_opts,
                    Arc::clone(&self.dispatch),
                )
                .await?,
            );
        }

        Ok(Arc::clone(&conn))
    }

    async fn _connect(
        connect: &Tr::ConnectOptions,
        client: &ClientOptions,
        reg: Arc<DispatchRegistry>,
    ) -> Result<Connection, Tr::ConnectError> {
        let registry = Arc::new(Mutex::new(Registry::default()));
        let notify = CancellationToken::default();
        let (read, write) = Tr::connect::<Rt>(connect.clone()).await?.split();
        let (tx, rx) = mpsc::unbounded::<Vec<u8>>();
        let (dtx, drx) = mpsc::unbounded::<Vec<u8>>();

        Rt::spawn(threads::frame_decode_thread::<Rt, _, _>(
            read,
            client.max_response_len,
            Arc::clone(&registry),
            dtx,
            notify.clone(),
        ));

        Rt::spawn(frame::encode_thread::<Rt, _, _>(write, rx, notify.clone()));

        Rt::spawn(threads::dispatch_thread::<Rt, _, _>(
            drx,
            tx.clone(),
            reg,
            notify.clone(),
        ));

        debug!("Connection established");

        Ok(Connection {
            write_tx: tx,
            registry,
            closed: notify,
            permits: Semaphore::new(client.max_in_flight),
        })
    }

    pub async fn route<R: Route>(
        &self,
        q: R::Request,
    ) -> Result<R::Response, RouteError<Tr::ConnectError>> {
        let conn = self.connection().await.context(ConnectSnafu)?;
        let id = MessageId::generate(MetaRequest::default()).context(MessageIdSnafu)?;
        let timeout = self.client_opts.timeout;

        match transit_rt::timeout::<Rt, _>(timeout, conn.route::<R>(q, id)).await {
            Some(Ok(data)) => Ok(data),
            Some(Err(err)) => {
                debug!(msgid = hex::encode(id.to_bytes()), %err, "Request failed");
                conn.drop_tx(id).await;
                Err(RouteError::from(err))
            }
            None => {
                debug!(msgid = hex::encode(id.to_bytes()), "Request timed out");
                conn.drop_tx(id).await;
                Err(TimeoutSnafu.build())
            }
        }
    }

    pub async fn on<D: DispatchRx, F, Fut>(&self, rx: D, f: F)
    where
        F: Fn(<D::Dispatch as Routable>::Request) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = <D::Dispatch as Routable>::Response> + ArchSend + 'static,
    {
        self.dispatch
            .add(
                rx.id(),
                Arc::new(
                    move |req| match bitcode::decode(req).context(InternalSnafu) {
                        Ok(dser) => {
                            let fut = f(dser);
                            Box::pin(async move { bitcode::encode(&fut.await) })
                        }
                        Err(internal) => Box::pin(async move { bitcode::encode(&internal) }),
                    },
                ),
            )
            .await;
    }

    pub async fn connect(
        connect: Tr::ConnectOptions,
        client: ClientOptions,
    ) -> Result<Self, Tr::ConnectError> {
        assert!(
            client.max_response_len >= PFRAME_OVERHEAD,
            "Max response len is too short, must be at least {PFRAME_OVERHEAD}"
        );

        assert!(
            client.max_response_len <= MAX_FRAME_LEN,
            "Max response len is too long, can be at most {MAX_FRAME_LEN}"
        );

        let dsp = Arc::default();

        Ok(Self {
            connection: Mutex::new(Arc::new(
                Self::_connect(&connect, &client, Arc::clone(&dsp)).await?,
            )),
            connect_opts: connect,
            client_opts: client,
            dispatch: dsp,
            _rt: marker::PhantomData,
        })
    }
}

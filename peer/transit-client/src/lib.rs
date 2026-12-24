#![cfg_attr(feature = "nightly", feature(error_generic_member_access))]

pub mod connection;
pub mod dispatch;

use std::{marker, sync::Arc, time::Duration};

use async_lock::{Mutex, RwLock};
use snafu::{AsErrorSource, prelude::*};
use tracing::{debug, info};
use transit_core::{
    __private::DispatchTx,
    Dispatch, InternalSnafu, Route,
    frame::{MAX_FRAME_LEN, MessageId, MetaRequest, PFRAME_OVERHEAD},
    route::{FromInternal, RoutableExt},
};
use transit_macros::core_error;
use transit_peer::PeerOptions;
use transit_rt::{
    Runtime,
    send::{ArchSend, ArchSync},
};
use transit_transport::ClientTransport;

use crate::{
    connection::{Connection, ConnectionError},
    dispatch::DispatchRegistry,
};

#[core_error]
pub enum RouteError<E: AsErrorSource> {
    #[snafu(display("{source}"), context(false))]
    Inner { source: ConnectionError },

    #[snafu(display("connection failed"))]
    Connect { source: E },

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

trait CloseFn: Fn() + ArchSend + ArchSync {}
impl<T: Fn() + ArchSend + ArchSync> CloseFn for T {}

type CloseHandler = Arc<dyn CloseFn>;
type CloseHandlers = Arc<RwLock<Vec<CloseHandler>>>;

pub struct TransitClient<Rt: Runtime, Tr: ClientTransport> {
    connection: Mutex<Arc<Connection>>,
    connect_opts: Tr::ConnectOptions,
    client_opts: ClientOptions,
    dispatch: Arc<DispatchRegistry>,
    on_close: CloseHandlers,
    _rt: marker::PhantomData<Rt>,
}

impl<Rt: Runtime, Tr: ClientTransport> TransitClient<Rt, Tr> {
    async fn connection(&self) -> Result<Arc<Connection>, Tr::ConnectError> {
        let mut conn = self.connection.lock().await;

        if conn.notify().is_cancelled() {
            info!("Connection closed, reconnecting");
            *conn = Self::_connect(
                &self.connect_opts,
                &self.client_opts,
                Arc::clone(&self.dispatch),
                Arc::clone(&self.on_close),
            )
            .await?;
        }

        Ok(Arc::clone(&conn))
    }

    async fn _connect(
        connect: &Tr::ConnectOptions,
        client: &ClientOptions,
        reg: Arc<DispatchRegistry>,
        on_close: CloseHandlers,
    ) -> Result<Arc<Connection>, Tr::ConnectError> {
        let io = Tr::connect::<Rt>(connect.clone()).await?;

        let (conn, done) = Connection::start::<Rt, _>(
            io,
            reg,
            PeerOptions {
                max_in_flight: client.max_in_flight,
                max_len: client.max_response_len,
                dispatch: true,
                idle: None,
            },
        );

        Rt::spawn(async move {
            done.await;

            let handlers = on_close.read().await.clone();
            for handler in handlers {
                handler();
            }
        });

        debug!("Connection established");
        Ok(conn)
    }

    pub async fn route<R: Route>(
        &self,
        q: R::Request,
    ) -> Result<R::Response, RouteError<Tr::ConnectError>> {
        let conn = self.connection().await.context(ConnectSnafu)?;
        let id = MessageId::generate(MetaRequest::default());
        let timeout = self.client_opts.timeout;

        match transit_rt::timeout::<Rt, _>(timeout, conn.call::<R>(q, id, R::ID)).await {
            Some(Ok(data)) => Ok(data),
            Some(Err(err)) => {
                debug!(msgid = hex::encode(id.to_bytes()), %err, "Request failed");
                Err(RouteError::from(err))
            }
            None => {
                debug!(msgid = hex::encode(id.to_bytes()), "Request timed out");
                Err(TimeoutSnafu.build())
            }
        }
    }

    pub async fn dispatch<D: Dispatch, F, Fut>(&self, f: F) -> D::Tx
    where
        F: Fn(D::Request) -> Fut + ArchSend + ArchSync + 'static,
        Fut: Future<Output = D::Response> + ArchSend + 'static,
    {
        let id = self
            .dispatch
            .add(
                Arc::new(
                    move |req| match bitcode::decode(req).context(InternalSnafu) {
                        Ok(dser) => {
                            let fut = f(dser);
                            Box::pin(async move { bitcode::encode(&fut.await) })
                        }
                        Err(internal) => Box::pin(async move {
                            bitcode::encode(&D::Response::from_internal(internal))
                        }),
                    },
                ),
                |e| bitcode::encode(&D::Response::from_internal(e)),
            )
            .await;

        D::Tx::new(id)
    }

    pub async fn dispatch_cancel(&self, tx: impl DispatchTx) {
        self.dispatch.remove(tx.id()).await
    }

    pub async fn on_close(&self, f: impl Fn() + ArchSend + ArchSync + 'static) {
        self.on_close.write().await.push(Arc::new(f));
    }

    pub async fn connect(
        connect: Tr::ConnectOptions,
        client: ClientOptions,
    ) -> Result<Self, Tr::ConnectError> {
        assert!(
            client.max_response_len >= PFRAME_OVERHEAD,
            "Max response len is too short, must be at least {PFRAME_OVERHEAD}"
        );

        #[allow(clippy::absurd_extreme_comparisons)]
        let fits = client.max_response_len <= MAX_FRAME_LEN;
        assert!(
            fits,
            "Max response len is too long, can be at most {MAX_FRAME_LEN}"
        );

        let dsp = Arc::default();
        let on_close = CloseHandlers::default();

        Ok(Self {
            connection: Mutex::new(
                Self::_connect(&connect, &client, Arc::clone(&dsp), Arc::clone(&on_close)).await?,
            ),
            connect_opts: connect,
            client_opts: client,
            dispatch: dsp,
            on_close,
            _rt: marker::PhantomData,
        })
    }
}

impl<Rt: Runtime, Tr: ClientTransport> Drop for TransitClient<Rt, Tr> {
    fn drop(&mut self) {
        self.connection.get_mut().notify().cancel();
    }
}

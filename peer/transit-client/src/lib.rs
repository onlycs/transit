#![cfg_attr(feature = "nightly", feature(error_generic_member_access))]

//! The Rust client for [transit], a typed RPC framework.
//!
//! [`connect`](TransitClient::connect) to a server, then call its routes with
//! [`route`](TransitClient::route). See the [client guide].
//!
//! [transit]: https://codeberg.org/tendulkar/transit
//! [client guide]: https://codeberg.org/tendulkar/transit/wiki/client-rust

pub mod connection;
pub mod dispatch;

use std::{marker, panic::AssertUnwindSafe, sync::Arc, time::Duration};

use async_lock::{Mutex, RwLock};
use snafu::{AsErrorSource, prelude::*};
use tracing::{debug, error, info};
use transit_core::{
    __private::DispatchTx,
    Dispatch, InternalSnafu, Route,
    frame::{MAX_FRAME_LEN, MessageId, MetaRequest, QFRAME_OVERHEAD},
    route::{FromInternal, RouteExt},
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

/// Why a request failed
#[core_error]
pub enum RouteError<E: AsErrorSource> {
    /// The connection failed while the request was in flight.
    #[snafu(display("{source}"), context(false))]
    Inner { source: ConnectionError },

    /// Connecting, or reconnecting, failed.
    #[snafu(display("connection failed"))]
    Connect { source: E },

    /// No response within [`ClientOptions::timeout`].
    #[snafu(display("timed out"))]
    Timeout,
}

/// Limits and timeouts for a [`TransitClient`].
#[derive(Clone)]
pub struct ClientOptions {
    /// How long a request waits for its response. Defaults to 60s.
    pub timeout: Duration,
    /// Max requests in flight at once. Also caps how many dispatches run at
    /// once. Defaults to 64.
    pub max_in_flight: usize,
    /// Max size of each frame from the server, in bytes. Defaults to 5 MiB.
    pub max_response_len: usize,
    /// Use compression for frames above 512B, true by default.
    pub compress: bool,
}

impl Default for ClientOptions {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(60),
            max_in_flight: 64,
            max_response_len: 5 * 1024 * 1024,
            compress: true,
        }
    }
}

trait CloseFn: Fn() + ArchSend + ArchSync {}
impl<T: Fn() + ArchSend + ArchSync> CloseFn for T {}

type CloseHandler = Arc<dyn CloseFn>;
type CloseHandlers = Arc<RwLock<Vec<CloseHandler>>>;

/// A connection to a transit server, which reconnects when it needs to.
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
                compress: client.compress,
                idle: None,
            },
        );

        Rt::spawn(async move {
            done.await;

            let handlers = on_close.read().await.clone();
            for handler in handlers {
                if std::panic::catch_unwind(AssertUnwindSafe(|| handler())).is_err() {
                    error!("On close handler panicked");
                }
            }
        });

        debug!("Connection established");
        Ok(conn)
    }

    /// Sends a request and waits for the response, reconnecting first if the
    /// connection has closed. Requests aren't retried.
    pub async fn route<R: Route>(
        &self,
        q: R::Request,
    ) -> Result<R::Response, RouteError<Tr::ConnectError>> {
        let conn = self.connection().await.context(ConnectSnafu)?;
        let id = MessageId::generate(MetaRequest::default(), self.client_opts.compress);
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

    /// Registers a handler for dispatches from the server, and returns a handle
    /// to send to the server.
    ///
    /// The handle stays valid across reconnects, but the server needs it again
    /// on each new connection. If the handler panics, the server gets an
    /// [`InternalError`](struct@transit_core::InternalError) back.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let tx = client
    ///     .dispatch::<Notify, _, _>(|event| async move { println!("{event:?}") })
    ///     .await;
    ///
    /// client.route::<Subscribe>(tx).await??;
    /// ```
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

    /// Unregisters a dispatch handler. Dispatches to it fail from then on.
    pub async fn dispatch_cancel(&self, tx: impl DispatchTx) {
        self.dispatch.remove(tx.id()).await
    }

    /// Runs a callback every time the connection closes. The client reconnects
    /// on the next request.
    pub async fn on_close(&self, f: impl Fn() + ArchSend + ArchSync + 'static) {
        self.on_close.write().await.push(Arc::new(f));
    }

    /// Connects to a server.
    ///
    /// # Errors
    ///
    /// Returns the transport's error if connecting fails.
    ///
    /// # Panics
    ///
    /// If `max_response_len` is below [`QFRAME_OVERHEAD`] or above
    /// [`MAX_FRAME_LEN`].
    ///
    /// # Example
    ///
    /// ```ignore
    /// let client = TransitClient::<RtTokio, TransitTcp>::connect(addr, opts).await?;
    ///
    /// let user = client.route::<GetUser>(42).await??;
    /// ```
    pub async fn connect(
        connect: Tr::ConnectOptions,
        client: ClientOptions,
    ) -> Result<Self, Tr::ConnectError> {
        assert!(
            client.max_response_len >= QFRAME_OVERHEAD,
            "Max response len is too short, must be at least {QFRAME_OVERHEAD}"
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

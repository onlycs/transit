//! The server half of [transit], a typed RPC framework.
//!
//! Add handlers to a [`Router`], then run it with [`serve`]. See the [server
//! guide].
//!
//! [transit]: https://codeberg.org/tendulkar/transit
//! [server guide]: https://codeberg.org/tendulkar/transit/src/branch/main/docs/server.md

use std::{sync::Arc, time::Duration};

use async_lock::Semaphore;
use tracing::debug;
use transit_core::frame::{MAX_FRAME_LEN, QFRAME_OVERHEAD};
use transit_rt::Runtime;
use transit_transport::ServerTransport;

use crate::router::Router;

mod connection;
/// What handlers get alongside their requests.
pub mod cx;
/// Routes and their handlers.
pub mod router;

/// Limits and timeouts for [`serve`].
#[derive(Clone, Debug)]
pub struct ServeOptions {
    /// Max size of each frame, in bytes. Defaults to 5 MiB.
    pub max_frame_len: usize,

    /// Max requests handled at once, per connection. Defaults to 64.
    pub max_in_flight: usize,

    /// Max open connections. New ones wait for a free slot. Defaults to 512.
    pub max_connections: usize,

    /// Close a connection after this long with nothing in flight. Defaults to
    /// 60s.
    pub idle_timeout: Duration,

    /// How long a closing connection keeps reading. Defaults to 5s.
    pub goaway_grace: Duration,

    /// Compress dispatches and responses above 512B. True by default
    pub compress: bool,
}

impl Default for ServeOptions {
    fn default() -> Self {
        Self {
            max_frame_len: 5 * 1024 * 1024,
            max_in_flight: 64,
            max_connections: 512,
            idle_timeout: Duration::from_secs(60),
            goaway_grace: Duration::from_secs(5),
            compress: true,
        }
    }
}

/// Listens with the transport and handles each request with the router. Each
/// connection runs on its own task.
///
/// # Errors
///
/// Returns the transport's error if listening fails.
///
/// # Panics
///
/// If `max_frame_len` is below [`QFRAME_OVERHEAD`] or above [`MAX_FRAME_LEN`].
///
/// # Example
///
/// ```ignore
/// let router = Router::new(Arc::new(state))
///     .route::<GetUser, _>(get_user)
///     .build();
///
/// serve::<RtTokio, TransitTcp, _>(addr, ServeOptions::default(), router).await?;
/// ```
pub async fn serve<Rt: Runtime, Tr: ServerTransport, S: Send + Sync>(
    listen_opts: Tr::ListenOptions,
    serve_opts: ServeOptions,
    router: Arc<Router<S>>,
) -> Result<(), Tr::Error> {
    #[cfg(panic = "abort")]
    tracing::warn!("panic = \"abort\": a panicking handler will take down the whole server");

    assert!(
        serve_opts.max_frame_len >= QFRAME_OVERHEAD,
        "Max frame len is too short, must be at least {QFRAME_OVERHEAD}"
    );

    assert!(
        serve_opts.max_frame_len <= MAX_FRAME_LEN,
        "Max frame len is too long, can be at most {MAX_FRAME_LEN}"
    );

    let mut listener = Tr::listen::<Rt>(listen_opts).await?;
    let connections = Arc::new(Semaphore::new(serve_opts.max_connections));

    loop {
        let connection = connections.acquire_arc().await;

        let pending: <Tr as ServerTransport>::Pending = match Tr::accept::<Rt>(&mut listener).await
        {
            Ok(it) => it,
            Err(err) => {
                debug!(
                    "Accept failed: {err}. Full report:\n{}",
                    snafu::Report::from_error(&err).to_string()
                );

                Rt::sleep(Duration::from_millis(250)).await;
                continue;
            }
        };

        let router = Arc::clone(&router);

        Rt::spawn(connection::handle::<Rt, Tr, S>(
            pending,
            connection,
            router,
            serve_opts.clone(),
        ));
    }
}

use std::{sync::Arc, time::Duration};

use async_lock::Semaphore;
use tracing::debug;
use transit_core::frame::{MAX_FRAME_LEN, QFRAME_OVERHEAD};
use transit_rt::Runtime;
use transit_transport::ServerTransport;

use crate::router::Router;

mod connection;
pub mod cx;
pub mod router;

#[derive(Clone, Debug)]
pub struct ServeOptions {
    /// The max size of each frame, in bytes. Defaults to 5MiB (5 * 1024 * 1024)
    pub max_frame_len: usize,

    /// Max requests handled at once, per connection. Requests and responses can
    /// each be up to `max_frame_len`, so worst-case memory per connection
    /// is a small multiple of `max_in_flight * max_frame_len`.
    pub max_in_flight: usize,

    /// Max open connections.
    pub max_connections: usize,

    /// Close a connection after this long with no new requests.
    pub idle_timeout: Duration,

    /// How long a connection keeps reading after a goaway.
    pub goaway_grace: Duration,
}

impl Default for ServeOptions {
    fn default() -> Self {
        Self {
            max_frame_len: 5 * 1024 * 1024,
            max_in_flight: 64,
            max_connections: 512,
            idle_timeout: Duration::from_secs(60),
            goaway_grace: Duration::from_secs(5),
        }
    }
}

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

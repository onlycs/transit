use std::sync::Arc;

use async_lock::SemaphoreGuardArc;
use tracing::debug;
use transit_peer::{Idle, Peer, PeerOptions};
use transit_rt::Runtime;
use transit_transport::ServerTransport;

use crate::{ServeOptions, router::Router};

pub(crate) async fn handle<Rt: Runtime, Tr: ServerTransport, S: Send + Sync + 'static>(
    pending: Tr::Pending,
    connection: SemaphoreGuardArc,
    router: Arc<Router<S>>,
    serve_opts: ServeOptions,
) {
    let io = match Tr::handshake::<Rt>(pending).await {
        Ok(it) => it,
        Err(err) => {
            debug!(
                "Handshake failed: {err}. Full report:\n{}",
                snafu::Report::from_error(&err).to_string()
            );

            return;
        }
    };

    let (peer, done) = Peer::start::<Rt, _>(
        io,
        router,
        PeerOptions {
            max_in_flight: serve_opts.max_in_flight,
            max_len: serve_opts.max_frame_len,
            dispatch: false,
            compress: serve_opts.compress,
            idle: Some(Idle {
                timeout: serve_opts.idle_timeout,
                goaway_grace: serve_opts.goaway_grace,
            }),
        },
    );

    debug!("Serving new connection");
    done.await;
    drop(connection);
    drop(peer);
}

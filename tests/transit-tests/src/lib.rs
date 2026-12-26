//! Test support for transit: an in-memory transport, and a server for the
//! protocol in `transit-test-proto`. The tests themselves are in `tests/`.

pub mod mem;
pub mod server;

use std::{sync::Arc, time::Duration};

use transit_client::{ClientOptions, TransitClient};
use transit_server::ServeOptions;
pub use transit_test_proto as proto;
use transit_tokio::RtTokio;

pub use crate::{mem::Mem, server::State};

pub type Client = TransitClient<RtTokio, Mem>;

/// A running test server.
pub struct Server {
    pub net: mem::MemNet,
    pub state: Arc<State>,
}

impl Server {
    /// Starts a server on its own in-memory network.
    pub fn start(opts: ServeOptions) -> Self {
        let (net, listener) = mem::network();
        let state = Arc::new(State::default());

        tokio::spawn(transit_server::serve::<RtTokio, Mem, _>(
            listener,
            opts,
            server::router(Arc::clone(&state)),
        ));

        Self { net, state }
    }

    /// Connects a client to this server.
    pub async fn connect(&self, opts: ClientOptions) -> Client {
        Client::connect(self.net.clone(), opts)
            .await
            .expect("in-memory connections can't fail")
    }
}

/// Server options with short timeouts, for tests about idle connections. Run
/// them with tokio's paused time, so they don't actually wait.
pub fn quick_idle() -> ServeOptions {
    ServeOptions {
        idle_timeout: Duration::from_secs(1),
        goaway_grace: Duration::from_millis(200),
        ..ServeOptions::default()
    }
}

/// Panics without printing anything, for handlers that are meant to.
pub fn panic_quietly() -> ! {
    std::panic::resume_unwind(Box::new("on purpose"))
}

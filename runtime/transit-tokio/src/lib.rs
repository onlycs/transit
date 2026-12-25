//! Tokio support for [transit].
//!
//! [transit]: https://codeberg.org/tendulkar/transit

use std::time::Duration;

use transit_rt::{Runtime, send::ArchSend};

/// The tokio runtime. Needs to be called from inside one.
pub struct RtTokio;

impl Runtime for RtTokio {
    fn sleep(dur: Duration) -> impl Future<Output = ()> + ArchSend {
        tokio::time::sleep(dur)
    }

    fn spawn(fut: impl Future<Output = ()> + ArchSend + 'static) {
        tokio::spawn(fut);
    }
}

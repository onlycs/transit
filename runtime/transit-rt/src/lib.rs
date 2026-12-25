//! [transit]'s async runtime abstraction. Implemented by `transit-tokio` and
//! `transit-async-io`.
//!
//! [transit]: https://codeberg.org/tendulkar/transit

/// A cancellation signal that futures can wait on.
pub mod cancel;
/// `Send` bounds that drop away on wasm.
pub mod send;

use std::{pin::pin, time::Duration};

use futures::future::{self, Either};

use crate::send::ArchSend;

/// An async runtime. According to transit, something that can spawn tasks and
/// sleep.
pub trait Runtime: 'static {
    /// Runs a future in the background.
    fn spawn(fut: impl Future<Output = ()> + ArchSend + 'static);
    /// Waits for a duration.
    fn sleep(dur: Duration) -> impl Future<Output = ()> + ArchSend;
}

/// Runs a future for at most a duration. Returns `None` if it ran out.
#[allow(clippy::manual_async_fn)]
pub fn timeout<C: Runtime, F: Future + ArchSend>(
    dur: Duration,
    fut: F,
) -> impl Future<Output = Option<F::Output>> + ArchSend
where
    F::Output: ArchSend,
{
    async move {
        let (fut, sleep) = (pin!(fut), pin!(C::sleep(dur)));
        match future::select(fut, sleep).await {
            Either::Left((out, _)) => Some(out),
            Either::Right(_) => None,
        }
    }
}

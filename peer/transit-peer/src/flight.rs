use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use event_listener::Event;

#[derive(Default)]
pub(crate) struct InFlightCounter(Arc<Inner>);

#[derive(Default)]
struct Inner {
    count: AtomicUsize,
    empty: Event,
}

/// Something in flight, until it's dropped.
pub(crate) struct InFlight(Arc<Inner>);

impl InFlightCounter {
    pub(crate) fn acq(&self) -> InFlight {
        self.0.count.fetch_add(1, Ordering::SeqCst);
        InFlight(Arc::clone(&self.0))
    }

    pub(crate) fn count(&self) -> usize {
        self.0.count.load(Ordering::SeqCst)
    }

    /// Waits until nothing is in flight.
    pub(crate) async fn empty(&self) {
        while self.count() > 0 {
            let empty = self.0.empty.listen();
            if self.count() > 0 {
                empty.await;
            }
        }
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        if self.0.count.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.0.empty.notify(usize::MAX);
        }
    }
}

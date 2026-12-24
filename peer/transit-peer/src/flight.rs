use std::sync::Arc;

#[derive(Default)]
pub(crate) struct InFlightCounter(Arc<()>);

impl InFlightCounter {
    pub(crate) fn acq(&self) -> InFlightCounter {
        InFlightCounter(Arc::clone(&self.0))
    }

    pub(crate) fn count(&self) -> usize {
        Arc::strong_count(&self.0)
    }
}

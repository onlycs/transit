use crate::{Dispatch, frame::StreamId};

pub trait DispatchRx {
    type Dispatch: Dispatch;

    fn id(&self) -> StreamId;
}

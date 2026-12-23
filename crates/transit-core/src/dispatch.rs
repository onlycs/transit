use crate::{Dispatch, frame::StreamId};

pub trait DispatchTx: Copy + Send + Sync + 'static {
    type Dispatch: Dispatch<Tx = Self>;

    fn new(id: StreamId) -> Self;
    fn id(&self) -> StreamId;
}

use crate::{Dispatch, frame::RequestId};

pub trait DispatchTx: Copy + Send + Sync + 'static {
    type Dispatch: Dispatch<Tx = Self>;

    fn new(id: RequestId) -> Self;
    fn id(&self) -> RequestId;
}

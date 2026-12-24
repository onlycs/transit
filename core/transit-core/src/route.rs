use bitcode::{DecodeOwned, Encode};
use transit_reflect::TypeHash;

use crate::{InternalError, frame::RequestId};

// replace with try_trait_v2 when stable
pub trait FromInternal {
    fn from_internal(error: InternalError) -> Self;
}

impl<T, E: From<InternalError>> FromInternal for Result<T, E> {
    fn from_internal(error: InternalError) -> Self {
        Err(error.into())
    }
}

pub trait Routable {
    const NAME: &'static str;

    type Request: Encode + DecodeOwned + TypeHash + Send + Sync + 'static;
    type Response: Encode + DecodeOwned + TypeHash + FromInternal + Send + Sync + 'static;
}

pub trait Route: Routable {}
pub trait Dispatch: Routable {
    type Tx: crate::__private::DispatchTx<Dispatch = Self>;
}

pub trait RoutableExt: Routable {
    const ID: RequestId;
}

impl<R: Routable> RoutableExt for R {
    const ID: RequestId = transit_reflect::route_id::<Self::Request, Self::Response>(Self::NAME);
}

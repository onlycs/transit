use bitcode::{DecodeOwned, Encode};
use transit_reflect::TypeHash;

use crate::{InternalError, frame::RequestId};

// replace with try_trait_v2 when stable
/// Builds a response out of an [`InternalError`](struct@InternalError).
pub trait FromInternal {
    fn from_internal(error: InternalError) -> Self;
}

impl<T, E: From<InternalError>> FromInternal for Result<T, E> {
    fn from_internal(error: InternalError) -> Self {
        Err(error.into())
    }
}

/// A common supertrait for [`Route`] and [`Dispatch`]
pub trait Routable {
    /// The name in the definition. Part of the route ID.
    const NAME: &'static str;

    type Request: Encode + DecodeOwned + TypeHash + Send + Sync + 'static;
    type Response: Encode + DecodeOwned + TypeHash + FromInternal + Send + Sync + 'static;
}

/// A call from the client to the server. Defined with
/// [`route!`](crate::route!).
pub trait Route: Routable {}

/// A call from the server to the client. Defined with
/// [`dispatch!`](crate::dispatch!).
pub trait Dispatch: Routable {
    /// The handle a client sends to the server
    type Tx: crate::__private::DispatchTx<Dispatch = Self>;
}

/// The route ID, for every [`Route`].
pub trait RouteExt: Route {
    /// Identifies the route on the wire. A hash of the name and the request and
    /// response types.
    const ID: RequestId;
}

impl<R: Route> RouteExt for R {
    const ID: RequestId = transit_reflect::route_id::<Self::Request, Self::Response>(Self::NAME);
}

use std::{collections::HashMap, panic::AssertUnwindSafe, sync::Arc};

use futures::FutureExt;
use snafu::prelude::*;
use tracing::{debug, error, info, trace};
use transit_core::{
    InternalError, InternalSnafu, Route,
    frame::RequestId,
    route::{FromInternal, RouteExt},
};
use transit_peer::{Peer, RequestHandler};
use transit_rt::send::{ArchBoxFuture, ArchSend};

use crate::cx::TransitCx;

type Runner<S> = Box<
    dyn for<'a> Fn(TransitCx<S>, &'a [u8]) -> ArchBoxFuture<'a, Result<Vec<u8>, InternalError>>
        + Send
        + Sync,
>;

struct RouteThunk<S: Send + Sync + 'static> {
    runner: Runner<S>,
    internal: fn(InternalError) -> Vec<u8>,
}

/// The routes a server answers, along with a shared state.
#[derive(Default)]
pub struct Router<S: Send + Sync + 'static> {
    pub(crate) state: Arc<S>,
    routes: HashMap<RequestId, RouteThunk<S>>,
}

impl<S: Send + Sync + 'static> Router<S> {
    /// A router whose handlers share this state.
    pub fn new(state: Arc<S>) -> Router<S> {
        Self {
            state,
            routes: HashMap::new(),
        }
    }

    /// A router with no state.
    pub fn stateless() -> Router<()> {
        Router::new(Arc::default())
    }

    /// Adds a handler for a route. If the handler panics, the client gets an
    /// [`InternalError`](struct@InternalError) back.
    pub fn route<R: Route, F: Future<Output = R::Response> + Send + 'static>(
        self,
        handler: fn(TransitCx<S>, R::Request) -> F,
    ) -> Self {
        self.insert::<R, _>(move |cx, dframe| {
            Box::pin(async move {
                let req = bitcode::decode(dframe).context(InternalSnafu)?;
                Ok(bitcode::encode(&handler(cx, req).await))
            })
        })
    }

    fn insert<R: Route, G>(mut self, runner: G) -> Self
    where
        G: for<'a> Fn(TransitCx<S>, &'a [u8]) -> ArchBoxFuture<'a, Result<Vec<u8>, InternalError>>
            + Send
            + Sync
            + 'static,
    {
        debug!(
            name = std::any::type_name::<R>(),
            route = hex::encode(R::ID.to_le_bytes()),
            "Registering route"
        );

        self.routes.insert(
            R::ID,
            RouteThunk {
                runner: Box::new(runner),
                internal: |e| bitcode::encode(&<R::Response as FromInternal>::from_internal(e)),
            },
        );

        self
    }

    /// Finishes the router. One router can serve on several transports at once.
    pub fn build(self) -> Arc<Self> {
        info!(routes = self.routes.len(), "Router built");
        Arc::new(self)
    }

    /// No data if and only if the route is not found.
    pub(crate) async fn run(
        self: &Arc<Self>,
        route_id: RequestId,
        dframe: &[u8],
        peer: &Arc<Peer<Self>>,
    ) -> Option<Vec<u8>> {
        let route_hex = hex::encode(route_id.to_le_bytes());
        let Some(RouteThunk { internal, runner }) = &self.routes.get(&route_id) else {
            debug!(route = route_hex, "Client requested unknown route");
            return None;
        };

        trace!(route = route_hex, len = dframe.len(), "Running route");

        let res = AssertUnwindSafe(runner(TransitCx::new(peer), dframe))
            .catch_unwind()
            .await;

        let dframe = match res {
            Ok(Ok(dframe)) => dframe,
            Ok(Err(error)) => internal(error),
            Err(_) => {
                error!(route = route_hex, "Handler panicked");
                internal(InternalError {
                    message: "server panicked while responding".to_string(),
                })
            }
        };

        trace!(route = route_hex, len = dframe.len(), "Route responded");

        Some(dframe)
    }
}

impl<S: Send + Sync + 'static> RequestHandler for Router<S> {
    fn handle<'a>(
        self: &'a Arc<Self>,
        id: RequestId,
        dframe: &'a [u8],
        peer: &'a Arc<Peer<Self>>,
    ) -> impl Future<Output = Option<Vec<u8>>> + ArchSend + 'a {
        self.run(id, dframe, peer)
    }

    async fn internal(self: &Arc<Self>, id: RequestId, error: InternalError) -> Option<Vec<u8>> {
        let RouteThunk { internal, .. } = self.routes.get(&id)?;
        Some(internal(error))
    }
}

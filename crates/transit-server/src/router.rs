use std::{collections::HashMap, panic::AssertUnwindSafe, sync::Arc};

use futures::FutureExt;
use snafu::prelude::*;
use tracing::{debug, error, info, trace, warn};
use transit_core::{
    InternalError, InternalSnafu, Route,
    frame::{PFRAME_OVERHEAD, QFRAME_OVERHEAD, RouteId},
    route::{FromInternal, RoutableExt},
};
use transit_rt::send::ArchBoxFuture;

type Runner<S> = Box<
    dyn for<'a> Fn(&'a [u8], Arc<S>) -> ArchBoxFuture<'a, Result<Vec<u8>, InternalError>>
        + Send
        + Sync,
>;

struct RouteThunk<S> {
    runner: Runner<S>,
    internal: fn(InternalError) -> Vec<u8>,
}

#[derive(Default)]
pub struct Router<S: Send + Sync + 'static> {
    pub state: Arc<S>,
    routes: HashMap<RouteId, RouteThunk<S>>,
}

impl<S: Send + Sync + 'static> Router<S> {
    pub fn new(state: Arc<S>) -> Router<S> {
        Self {
            state,
            routes: HashMap::new(),
        }
    }

    pub fn stateless() -> Router<()> {
        Router::new(Arc::default())
    }

    pub fn route<R: Route, F: Future<Output = R::Response> + Send + 'static>(
        self,
        handler: fn(R::Request, Arc<S>) -> F,
    ) -> Self {
        self.insert::<R, _>(move |dframe, state| {
            Box::pin(async move {
                let req: R::Request = bitcode::decode(dframe).context(InternalSnafu)?;
                Ok(bitcode::encode(&handler(req, state).await))
            })
        })
    }

    pub fn route_stateless<R: Route, F: Future<Output = R::Response> + Send + 'static>(
        self,
        handler: fn(R::Request) -> F,
    ) -> Self {
        self.insert::<R, _>(move |dframe, _| {
            Box::pin(async move {
                let req: R::Request = bitcode::decode(dframe).context(InternalSnafu)?;
                Ok(bitcode::encode(&handler(req).await))
            })
        })
    }

    // The `for<'a>` bound here is what makes closure inference work.
    fn insert<R: Route, G>(mut self, runner: G) -> Self
    where
        G: for<'a> Fn(&'a [u8], Arc<S>) -> ArchBoxFuture<'a, Result<Vec<u8>, InternalError>>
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

    pub fn build(self) -> Arc<Self> {
        info!(routes = self.routes.len(), "Router built");
        Arc::new(self)
    }

    /// No data if and only if the route is not found.
    pub(crate) async fn run<'a>(
        &'a self,
        route_id: RouteId,
        dframe: &'a [u8],
        max_frame_len: usize,
    ) -> Option<Vec<u8>> {
        let route_hex = hex::encode(route_id.to_le_bytes());
        let Some(RouteThunk {
            internal: internal_ser,
            runner,
        }) = &self.routes.get(&route_id)
        else {
            debug!(route = route_hex, "Client requested unknown route");
            return None;
        };

        trace!(route = route_hex, len = dframe.len(), "Running route");

        if QFRAME_OVERHEAD + dframe.len() > max_frame_len {
            return Some(internal_ser(InternalError {
                message: "request too large".to_string(),
            }));
        }

        let res = AssertUnwindSafe(runner(dframe, Arc::clone(&self.state)))
            .catch_unwind()
            .await;

        let dframe = match res {
            Ok(Ok(dframe)) if PFRAME_OVERHEAD + dframe.len() <= max_frame_len => dframe,
            Ok(Ok(dframe)) => {
                warn!(
                    route = route_hex,
                    len = dframe.len(),
                    "Response too large, returning internal error"
                );
                internal_ser(InternalError {
                    message: "response too large".to_string(),
                })
            }
            Ok(Err(internal)) => internal_ser(internal),
            Err(_) => {
                error!(route = route_hex, "Handler panicked");
                internal_ser(InternalError {
                    message: "server panicked while responding".to_string(),
                })
            }
        };

        trace!(route = route_hex, len = dframe.len(), "Route responded");

        Some(dframe)
    }
}

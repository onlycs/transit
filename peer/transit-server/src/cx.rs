use std::sync::Arc;

use transit_core::{
    __private::DispatchTx,
    Dispatch,
    frame::{MessageId, MetaRequest},
};
use transit_peer::{ConnectionError, Peer};

use crate::router::Router;

pub struct TransitCx<S: Send + Sync + 'static> {
    peer: Arc<Peer<Router<S>>>,
}

impl<S: Send + Sync + 'static> TransitCx<S> {
    pub(crate) fn new(conn: &Arc<Peer<Router<S>>>) -> Self {
        Self {
            peer: Arc::clone(conn),
        }
    }

    pub fn state(&self) -> &Arc<S> {
        &self.peer.requests().state
    }

    pub async fn dispatch<D: Dispatch>(
        &self,
        tx: D::Tx,
        q: D::Request,
    ) -> Result<D::Response, ConnectionError> {
        let id = MessageId::generate(MetaRequest::new(true));
        self.peer.call::<D>(q, id, tx.id()).await
    }

    pub async fn run_until_closed<F: Future>(&self, fut: F) -> Option<F::Output> {
        self.peer.run_until_closed(fut).await
    }
}

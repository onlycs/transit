use std::sync::Arc;

use transit_core::{
    __private::DispatchTx,
    Dispatch,
    frame::{MessageId, MetaRequest},
};
use transit_peer::{ConnectionError, Peer};

use crate::router::Router;

/// What a handler gets alongside its request
pub struct TransitCx<S: Send + Sync + 'static> {
    peer: Arc<Peer<Router<S>>>,
}

impl<S: Send + Sync + 'static> TransitCx<S> {
    pub(crate) fn new(conn: &Arc<Peer<Router<S>>>) -> Self {
        Self {
            peer: Arc::clone(conn),
        }
    }

    /// The state the router was built with.
    pub fn state(&self) -> &Arc<S> {
        &self.peer.requests().state
    }

    /// A handle to the client that sent this request, for dispatching to it
    /// later
    pub fn client(&self) -> TransitClientHandle<S> {
        TransitClientHandle {
            peer: Arc::clone(&self.peer),
        }
    }
}

/// A handle to a connected client. Cloning is cheap, [`Arc`] is not needed
pub struct TransitClientHandle<S: Send + Sync + 'static> {
    peer: Arc<Peer<Router<S>>>,
}

impl<S: Send + Sync + 'static> TransitClientHandle<S> {
    /// Dispatches a request to a handler the client registered, and waits for
    /// the client's response.
    ///
    /// # Errors
    ///
    /// Returns a [`ConnectionError`] if the connection closes first, if the
    /// client no longer has that handler, or if the response can't be decoded.
    ///
    /// # Example
    ///
    /// ```ignore
    /// async fn subscribe(cx: TransitCx<State>, tx: NotifyTx) {
    ///     let client = cx.client();
    ///
    ///     tokio::spawn(async move {
    ///         client.dispatch::<Notify>(tx, Event::Subscribed).await
    ///     });
    /// }
    /// ```
    pub async fn dispatch<D: Dispatch>(
        &self,
        tx: D::Tx,
        q: D::Request,
    ) -> Result<D::Response, ConnectionError> {
        let id = MessageId::generate(MetaRequest::new(true), self.peer.options().compress);
        self.peer.call::<D>(q, id, tx.id()).await
    }

    /// Runs a future until it finishes or the connection closes. Returns `None`
    /// if the connection closed first.
    pub async fn run_until_closed<F: Future>(&self, fut: F) -> Option<F::Output> {
        self.peer.run_until_closed(fut).await
    }
}

impl<S: Send + Sync + 'static> Clone for TransitClientHandle<S> {
    fn clone(&self) -> Self {
        Self {
            peer: Arc::clone(&self.peer),
        }
    }
}

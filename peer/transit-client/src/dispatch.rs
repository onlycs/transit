use std::{collections::HashMap, sync::Arc};

use async_lock::RwLock;
use transit_core::{InternalError, frame::RequestId};
use transit_peer::{Peer, RequestHandler};
use transit_rt::send::{ArchBoxFuture, ArchSend, ArchSync};

pub(crate) trait ArchCallback:
    Fn(&[u8]) -> ArchBoxFuture<'static, Vec<u8>> + ArchSend + ArchSync
{
}
impl<T: Fn(&[u8]) -> ArchBoxFuture<'static, Vec<u8>> + ArchSend + ArchSync> ArchCallback for T {}

type ArcCallback = Arc<dyn ArchCallback>;

struct StreamThunk {
    callback: ArcCallback,
    internal: fn(InternalError) -> Vec<u8>,
}

#[derive(Default)]
pub(crate) struct DispatchRegistry {
    inner: RwLock<HashMap<RequestId, StreamThunk>>,
}

impl DispatchRegistry {
    pub(crate) async fn add(
        &self,
        callback: ArcCallback,
        internal: fn(InternalError) -> Vec<u8>,
    ) -> RequestId {
        let mut wl = self.inner.write().await;
        let mut id;

        while {
            id = rand::random();
            wl.contains_key(&id)
        } {}

        wl.insert(id, StreamThunk { callback, internal });
        drop(wl);

        id
    }

    pub(crate) async fn run(&self, id: RequestId, bytes: &[u8]) -> Option<Vec<u8>> {
        let rl = self.inner.read().await;
        let h = Arc::clone(&rl.get(&id)?.callback);
        drop(rl);

        let res = h(bytes).await;

        Some(res)
    }

    pub(crate) async fn remove(&self, id: RequestId) {
        let mut wl = self.inner.write().await;
        wl.remove(&id);
    }
}

impl RequestHandler for DispatchRegistry {
    fn handle<'a>(
        self: &'a Arc<Self>,
        id: RequestId,
        dframe: &'a [u8],
        _peer: &'a Arc<Peer<Self>>,
    ) -> impl Future<Output = Option<Vec<u8>>> + ArchSend + 'a {
        self.run(id, dframe)
    }

    async fn internal(self: &Arc<Self>, id: RequestId, error: InternalError) -> Option<Vec<u8>> {
        let internal = self.inner.read().await.get(&id)?.internal;
        Some(internal(error))
    }
}

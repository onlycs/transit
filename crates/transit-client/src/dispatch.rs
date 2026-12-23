use std::{collections::HashMap, sync::Arc};

use async_lock::RwLock;
use transit_core::frame::StreamId;
use transit_rt::send::ArchBoxFuture;

type ArcCallback = Arc<dyn Fn(&[u8]) -> ArchBoxFuture<'static, Vec<u8>> + Send + Sync>;

#[derive(Default)]
pub(crate) struct DispatchRegistry {
    inner: RwLock<HashMap<StreamId, ArcCallback>>,
}

impl DispatchRegistry {
    pub(crate) async fn add(&self, id: StreamId, data: ArcCallback) {
        let mut wl = self.inner.write().await;
        wl.insert(id, data);
    }

    pub(crate) async fn run(&self, id: StreamId, bytes: &[u8]) -> Option<Vec<u8>> {
        let rl = self.inner.read().await;
        let h = rl.get(&id)?;
        Some(h(bytes).await)
    }
}

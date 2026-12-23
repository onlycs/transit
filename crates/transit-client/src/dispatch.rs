use std::{collections::HashMap, sync::Arc};

use async_lock::RwLock;
use transit_core::frame::StreamId;
use transit_rt::send::{ArchBoxFuture, ArchSend, ArchSync};

pub(crate) trait ArchCallback:
    Fn(&[u8]) -> ArchBoxFuture<'static, Vec<u8>> + ArchSend + ArchSync
{
}
impl<T: Fn(&[u8]) -> ArchBoxFuture<'static, Vec<u8>> + ArchSend + ArchSync> ArchCallback for T {}

type ArcCallback = Arc<dyn ArchCallback>;

#[derive(Default)]
pub(crate) struct DispatchRegistry {
    inner: RwLock<HashMap<StreamId, ArcCallback>>,
}

impl DispatchRegistry {
    pub(crate) async fn add(&self, data: ArcCallback) -> StreamId {
        let mut wl = self.inner.write().await;
        let mut id;

        while {
            id = rand::random();
            wl.contains_key(&id)
        } {}

        wl.insert(id, data);

        id
    }

    pub(crate) async fn run(&self, id: StreamId, bytes: &[u8]) -> Option<Vec<u8>> {
        let rl = self.inner.read().await;
        let h = rl.get(&id)?;
        Some(h(bytes).await)
    }
}

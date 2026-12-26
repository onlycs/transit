use std::{collections::HashMap, sync::Arc};

use async_lock::RwLock;
use futures::channel::oneshot;
use lz4_flex::block::DecompressError;
use snafu::{ResultExt, ensure};
use tracing::{debug, trace, warn};
use transit_core::frame::{Direction, MessageId, MessageIdTail};
use transit_macros::core_error;
use transit_rt::{cancel::CancellationToken, send::ArchBoxFuture};

#[core_error]
pub enum MessageError {
    #[snafu(display("unknown route"))]
    UnknownRoute,

    #[snafu(display("stability mismatch"))]
    StabilityMismatch,

    #[snafu(display("service unavailable (goaway)"))]
    Goaway,

    #[snafu(display("decompression failed"))]
    Decompress { source: DecompressError },

    #[snafu(display("decompressed body too long ({len} bytes)"))]
    TooLong { len: usize },
}

/// Decompresses a body, unless it says it's longer than `max_len`.
pub(crate) fn decompress(body: &[u8], max_len: usize) -> Response {
    let (len, _) = lz4_flex::block::uncompressed_size(body).context(DecompressSnafu)?;
    ensure!(len <= max_len, TooLongSnafu { len });

    lz4_flex::block::decompress_size_prepended(body).context(DecompressSnafu)
}

type Response = Result<Vec<u8>, MessageError>;
pub struct Registry {
    pub(crate) txs: RwLock<HashMap<MessageIdTail, oneshot::Sender<Response>>>,
    notify: CancellationToken,
    max_len: usize,
}

impl Registry {
    pub fn new(notify: CancellationToken, max_len: usize) -> Arc<Self> {
        Arc::new(Self {
            txs: RwLock::default(),
            notify,
            max_len,
        })
    }
}

impl Registry {
    pub(crate) fn handle<'a>(
        self: &'a Arc<Self>,
        msgid: MessageId,
        cdframe: &'a [u8],
    ) -> ArchBoxFuture<'a, ()> {
        Box::pin(async move {
            let Direction::Response(meta) = msgid.direction() else {
                return;
            };

            let mut txs = self.txs.write().await;
            let tx = txs.remove(&msgid.tail());
            let empty = txs.is_empty();
            drop(txs);

            if meta.goaway() && empty {
                debug!("Peer sent goaway, closing connection");
                self.notify.cancel();
            }

            let Some(tx) = tx else {
                if !meta.goaway() {
                    debug!(
                        msgid = hex::encode(msgid.to_bytes()),
                        "Unknown message id, ignoring"
                    );
                }
                return;
            };

            let res = if meta.goaway() {
                Err(GoawaySnafu.build())
            } else if meta.unknown() {
                Err(UnknownRouteSnafu.build())
            } else if !msgid.has_equivalent_stability() {
                Err(StabilityMismatchSnafu.build())
            } else if msgid.compressed() {
                decompress(cdframe, self.max_len)
            } else {
                Ok(cdframe.to_vec())
            };

            trace!(msgid = hex::encode(msgid.to_bytes()), "Received response");
            let Ok(_) = tx.send(res) else {
                warn!(
                    msgid = hex::encode(msgid.to_bytes()),
                    "rx dropped, ignoring"
                );
                return;
            };
        })
    }
}

use std::{collections::HashMap, sync::Arc};

use async_lock::Semaphore;
use futures::{
    SinkExt,
    channel::{
        mpsc::{SendError, UnboundedSender},
        oneshot::{self, Canceled},
    },
    lock::Mutex,
};
use snafu::prelude::*;
use tracing::trace;
use transit_core::{
    Route,
    frame::{self, FrameTooLong, MessageId, MessageIdTail},
    route::RoutableExt,
};
use transit_macros::core_error;
use transit_rt::cancel::CancellationToken;

use crate::threads::MessageError;

#[core_error]
pub enum RequestError {
    #[snafu(display("tx was dropped"))]
    Tx { source: Canceled },

    #[snafu(display("send failed"))]
    Send { source: SendError },
}

#[core_error]
pub enum ConnectionError {
    #[snafu(display("{source}"), context(false))]
    FrameTooLong { source: FrameTooLong },

    #[snafu(display("failed to decode"))]
    Decode { source: bitcode::Error },

    #[snafu(display("connection closed"))]
    Closed,

    #[snafu(display("error sending request"))]
    Request { source: RequestError },

    #[snafu(display("{source}"))]
    Protocol { source: MessageError },
}

pub type Registry = HashMap<MessageIdTail, oneshot::Sender<Result<Vec<u8>, MessageError>>>;

pub(crate) struct Connection {
    pub(crate) write_tx: UnboundedSender<Vec<u8>>,
    pub(crate) registry: Arc<Mutex<Registry>>,
    pub(crate) closed: CancellationToken,
    pub(crate) permits: Semaphore,
}

impl Connection {
    pub(crate) async fn route<R: Route>(
        &self,
        q: R::Request,
        id: MessageId,
    ) -> Result<R::Response, ConnectionError> {
        let dframe = bitcode::encode(&q);
        let wframe = frame::qwframe_encode(id, R::ID, dframe)?;
        let (tx, rx) = oneshot::channel();

        trace!(
            msgid = hex::encode(id.to_bytes()),
            route = hex::encode(R::ID.to_le_bytes()),
            "Sending request"
        );

        let dframe = self
            .closed
            .run_until_cancelled(async move {
                let _permit = self.permits.acquire().await;

                self.registry.lock().await.insert(id.tail(), tx);
                self.write_tx.clone().send(wframe).await.context(SendSnafu)?;
                rx.await.context(TxSnafu)
            })
            .await
            .context(ClosedSnafu)?
            .context(RequestSnafu)?
            .context(ProtocolSnafu)?;

        let res = bitcode::decode(&dframe).context(DecodeSnafu)?;

        Ok(res)
    }

    pub(crate) async fn drop_tx(&self, id: MessageId) {
        self.registry.lock().await.remove(&id.tail());
    }
}

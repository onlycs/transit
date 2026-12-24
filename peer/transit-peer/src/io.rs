use std::{io, time::Duration};

use futures::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, Stream, StreamExt};
use snafu::{Location, prelude::*};
use tracing::{debug, trace, warn};
use transit_core::frame::{FrameLen, FrameTooLong, FrameTooLongSnafu, PWFRAME_OVERHEAD};
use transit_rt::{Runtime, cancel::CancellationToken, send::ArchSend};

#[derive(Snafu, Debug)]
pub enum FrameIOError {
    #[snafu(display("{source}"), context(false))]
    TooLong { source: FrameTooLong },

    #[snafu(display("failed to read"))]
    Read {
        source: io::Error,
        #[snafu(implicit)]
        #[cfg_attr(feature = "nightly", snafu(provide))]
        location: Location,
    },

    #[snafu(display("timeout while waiting for frame"))]
    Timeout {
        #[snafu(implicit)]
        #[cfg_attr(feature = "nightly", snafu(provide))]
        location: Location,
    },
}

pub(crate) async fn next<Rt: Runtime, R: AsyncRead + Unpin + ArchSend>(
    reader: &mut R,
    max_len: usize,
) -> Result<Vec<u8>, FrameIOError> {
    const INITIAL_BODY_CAP: usize = 64 * 1024;
    const FRAME_TIMEOUT: Duration = Duration::from_secs(30);

    let mut len_buf = [0u8; size_of::<FrameLen>()];
    reader.read_exact(&mut len_buf).await.context(ReadSnafu)?;

    let len = FrameLen::from_le_bytes(len_buf) as usize;
    snafu::ensure!(len <= max_len, FrameTooLongSnafu { bytes: len });

    trace!(len, "Reading frame");
    let mut frame = Vec::with_capacity(len.min(INITIAL_BODY_CAP));
    transit_rt::timeout::<Rt, _>(
        FRAME_TIMEOUT,
        reader.take(len as u64).read_to_end(&mut frame),
    )
    .await
    .context(TimeoutSnafu)?
    .context(ReadSnafu)?;

    Ok(frame)
}

pub(crate) async fn encode_thread<
    Rt: Runtime,
    W: AsyncWrite + Unpin + ArchSend + 'static,
    S: Stream<Item = Vec<u8>> + Unpin,
>(
    mut writer: W,
    mut rx: S,
    notify: CancellationToken,
) {
    debug!("Frame encode thread started");

    let job = async {
        loop {
            let wframe = match rx.next().await {
                Some(wframe) => wframe,
                None => {
                    trace!("rx dropped, closing connection");
                    notify.cancel();
                    return;
                }
            };

            if wframe.len() < PWFRAME_OVERHEAD {
                warn!("Wframe less than minimum size, ignoring");
                continue;
            }

            match transit_rt::timeout::<Rt, _>(Duration::from_secs(30), writer.write_all(&wframe))
                .await
            {
                Some(Ok(_)) => trace!(len = wframe.len(), "Wrote wframe"),
                Some(Err(err)) => {
                    warn!(%err, "Error writing frame, closing connection");
                    notify.cancel();
                    return;
                }
                None => {
                    warn!("Timed out writing frame, closing connection");
                    notify.cancel();
                    return;
                }
            }

            if let Err(err) = writer.flush().await {
                warn!(%err, "Error flushing writer, closing connection");
                notify.cancel();
                return;
            }
        }
    };

    if notify.run_until_cancelled(job).await.is_none() {
        warn!("Frame encode thread cancelled");
    }
}

use std::{io, mem, time::Duration};

use bilge::prelude::*;
use futures::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, Stream, StreamExt};
use snafu::{Location, prelude::*};
use tracing::{debug, trace, warn};
use transit_rt::{Runtime, cancel::CancellationToken, send::ArchSend};

const _SZ_FRAMELEN: usize = mem::size_of::<FrameLen>();
const _SZ_MESSAGEID: usize = mem::size_of::<MessageId>();
const _SZ_ROUTEID: usize = mem::size_of::<RouteId>();

pub const QWFRAME_OVERHEAD: usize = _SZ_FRAMELEN + _SZ_MESSAGEID + _SZ_ROUTEID;
pub const PWFRAME_OVERHEAD: usize = _SZ_FRAMELEN + _SZ_MESSAGEID;

pub const QFRAME_OVERHEAD: usize = _SZ_MESSAGEID + _SZ_ROUTEID;
pub const PFRAME_OVERHEAD: usize = _SZ_MESSAGEID;

pub const MIN_FRAME_LEN: usize = _SZ_MESSAGEID;
pub const MAX_FRAME_LEN: usize = FrameLen::MAX as usize;

pub type FrameLen = u32;
pub type StreamId = u64;
pub type RouteId = u64;

// wframe: {frame len}{frame}
// frame (res): {message id}{dframe}
// frame (req): {message id}{route id}{dframe}

#[derive(Snafu, Debug)]
#[snafu(display("frame too long (refusing to deal with {:.2}MiB)", *bytes as f64 / 1024.0 / 1024.0))]
pub struct FrameTooLong {
    bytes: usize,
    #[snafu(implicit)]
    #[cfg_attr(feature = "nightly", snafu(provide))]
    location: Location,
}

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

pub trait Buffer {
    fn consume(&mut self, n: usize) -> &[u8];
    fn consume_array<const N: usize>(&mut self) -> [u8; N];
}

impl Buffer for &[u8] {
    fn consume(&mut self, n: usize) -> &[u8] {
        let (pre, post) = self.split_at(n);
        *self = post;
        pre
    }

    fn consume_array<const N: usize>(&mut self) -> [u8; N] {
        let (pre, post) = self.split_at(N);
        *self = post;
        pre.try_into().unwrap()
    }
}

pub async fn next<Rt: Runtime, R: AsyncRead + Unpin + ArchSend>(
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

pub fn qwframe_encode(
    msgid: MessageId,
    route: RouteId,
    dframe: impl AsRef<[u8]>,
) -> Result<Vec<u8>, FrameTooLong> {
    let dframe = dframe.as_ref();
    let len = QFRAME_OVERHEAD + dframe.len();

    trace!(
        len,
        msgid = hex::encode(msgid.to_bytes()),
        "Encoding request frame"
    );
    let len_bytes = FrameLen::try_from(len)
        .map_err(|_| FrameTooLongSnafu { bytes: len }.build())?
        .to_le_bytes();
    let mut wframe = Vec::with_capacity(len + len_bytes.len());

    wframe.extend(len_bytes);
    wframe.extend(msgid.to_bytes());
    wframe.extend(route.to_le_bytes());
    wframe.extend(dframe);

    Ok(wframe)
}

pub fn pwframe_encode(msgid: &MessageId, dframe: &[u8]) -> Result<Vec<u8>, FrameTooLong> {
    let len = PFRAME_OVERHEAD + dframe.len();

    trace!(
        len,
        msgid = hex::encode(msgid.to_bytes()),
        "Encoding response frame"
    );
    let len_bytes = FrameLen::try_from(len)
        .map_err(|_| FrameTooLongSnafu { bytes: len }.build())?
        .to_le_bytes();

    let mut wframe = Vec::with_capacity(len + len_bytes.len());
    wframe.extend(len_bytes);
    wframe.extend(msgid.to_bytes());
    wframe.extend(dframe);

    Ok(wframe)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct MessageIdTail(u56);

#[bilge::bitsize(1, new = pub)]
#[derive(Clone, Copy, PartialEq, Eq, bilge::FromBits, bilge::DebugBits, bilge::DefaultBits)]
pub struct MetaRequest {
    pub dispatch: bool,
}

#[bilge::bitsize(2, new = pub)]
#[derive(Clone, Copy, PartialEq, Eq, bilge::FromBits, bilge::DebugBits, bilge::DefaultBits)]
pub struct MetaResponse {
    pub goaway: bool,
    pub unknown: bool,
}

const SIZE: usize = const {
    let a = MetaRequest::BITS;
    let b = MetaResponse::BITS;
    1 + if a > b { a } else { b }
};
type DirectionRepr = UInt<u8, SIZE>;

#[bilge::bitsize(3)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Direction {
    Request(MetaRequest),
    Response(MetaResponse),
}

impl From<MetaRequest> for Direction {
    fn from(value: MetaRequest) -> Self {
        Self::Request(value)
    }
}

impl From<MetaResponse> for Direction {
    fn from(value: MetaResponse) -> Self {
        Self::Response(value)
    }
}

impl From<DirectionRepr> for Direction {
    fn from(raw: DirectionRepr) -> Self {
        match raw & DirectionRepr::from_u8(1) == DirectionRepr::from_u8(0u8) {
            true => Direction::Request(MetaRequest::from(raw.as_::<UInt<_, _>>())),
            false => Direction::Response(MetaResponse::from(raw.as_::<UInt<_, _>>())),
        }
    }
}

impl From<Direction> for DirectionRepr {
    fn from(value: Direction) -> Self {
        let end: DirectionRepr = match value {
            Direction::Request(q) => q.value.as_(),
            Direction::Response(p) => p.value.as_(),
        };

        end & DirectionRepr::from_u8(1 << (SIZE - 1))
    }
}

#[bilge::bitsize(64)]
#[derive(Clone, Copy, bilge::FromBits)]
pub struct MessageId {
    unstable_hashes: bool,
    pub direction: Direction,
    reserved: u4,
    rest: u56,
}

impl MessageId {
    pub fn generate(d: impl Into<Direction>) -> Result<MessageId, getrandom::Error> {
        let mut bytes = [0u8; _];
        getrandom::fill(&mut bytes[1..])?;

        Ok(Self::new(
            cfg!(feature = "unstable"),
            d.into(),
            u56::extract_u64(u64::from_le_bytes(bytes), 0),
        ))
    }

    pub fn empty(d: impl Into<Direction>) -> MessageId {
        Self::new(cfg!(feature = "unstable"), d.into(), u56::from(0u64))
    }

    pub const fn to_bytes(self) -> [u8; mem::size_of::<MessageId>()] {
        self.value.to_le_bytes()
    }

    pub fn has_equivalent_stability(&self) -> bool {
        self.unstable_hashes() == cfg!(feature = "unstable")
    }

    pub fn set_stability(&mut self) {
        self.set_unstable_hashes(cfg!(feature = "unstable"));
    }

    pub fn with_stability(self) -> Self {
        let mut this = self;
        this.set_stability();
        this
    }

    pub fn set_meta(&mut self, meta: impl Into<Direction>) {
        self.set_direction(meta.into());
    }

    pub fn is_stable(&self) -> bool {
        !self.unstable_hashes()
    }

    #[allow(clippy::len_without_is_empty)]
    pub const fn len(self) -> usize {
        mem::size_of::<Self>()
    }

    pub fn tail(&self) -> MessageIdTail {
        MessageIdTail(self.rest())
    }
}

impl<'a> TryFrom<&'a [u8]> for MessageId {
    type Error = <[u8; mem::size_of::<MessageId>()] as TryFrom<&'a [u8]>>::Error;

    fn try_from(value: &[u8]) -> Result<Self, Self::Error> {
        let bytes = <[u8; mem::size_of::<MessageId>()] as TryFrom<&[u8]>>::try_from(value)?;
        Ok(MessageId::from(u64::from_le_bytes(bytes)))
    }
}

pub async fn encode_thread<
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

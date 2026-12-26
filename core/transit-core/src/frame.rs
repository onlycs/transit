use std::{borrow::Cow, mem};

use bilge::prelude::*;
use snafu::{Location, prelude::*};
use tracing::trace;

const _SZ_FRAMELEN: usize = mem::size_of::<FrameLen>();
const _SZ_MESSAGEID: usize = mem::size_of::<MessageId>();
const _SZ_QID: usize = mem::size_of::<RequestId>();

/// Bytes a request adds on the wire, length prefix included.
pub const QWFRAME_OVERHEAD: usize = _SZ_FRAMELEN + _SZ_MESSAGEID + _SZ_QID;
/// Bytes a response adds on the wire, length prefix included.
pub const PWFRAME_OVERHEAD: usize = _SZ_FRAMELEN + _SZ_MESSAGEID;

/// Bytes a request frame adds, not counting the length prefix.
pub const QFRAME_OVERHEAD: usize = _SZ_MESSAGEID + _SZ_QID;
/// Bytes a response frame adds, not counting the length prefix.
pub const PFRAME_OVERHEAD: usize = _SZ_MESSAGEID;

pub const MIN_FRAME_LEN: usize = _SZ_MESSAGEID;
/// The largest frame the length prefix can describe.
pub const MAX_FRAME_LEN: usize = FrameLen::MAX as usize;

pub type FrameLen = u32;
pub type RequestId = u64;

// wframe: {frame len}{frame}
// frame (res): {message id}{dframe}
// frame (req): {message id}{route id}{dframe}

#[derive(Snafu, Debug)]
#[snafu(display("frame too long (refusing to deal with {:.2}MiB)", *bytes as f64 / 1024.0 / 1024.0))]
#[snafu(visibility(pub))]
pub struct FrameTooLong {
    bytes: usize,
    #[snafu(implicit)]
    #[cfg_attr(feature = "nightly", snafu(provide))]
    location: Location,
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

/// The body to send, compressed if the id says so.
fn body<'a>(msgid: &MessageId, dframe: &'a [u8]) -> Cow<'a, [u8]> {
    match msgid.compressed() {
        true => Cow::Owned(lz4_flex::block::compress_prepend_size(dframe)),
        false => Cow::Borrowed(dframe),
    }
}

pub fn qwframe_encode(
    mut msgid: MessageId,
    route: RequestId,
    dframe: impl AsRef<[u8]>,
) -> Result<Vec<u8>, FrameTooLong> {
    let dframe = dframe.as_ref();
    let dlen = dframe.len();

    msgid.set_compressed(dlen >= 512 && msgid.compressed());
    let dframe = body(&msgid, dframe);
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
    wframe.extend_from_slice(&dframe);

    Ok(wframe)
}

pub fn pwframe_encode(mut msgid: MessageId, dframe: &[u8]) -> Result<Vec<u8>, FrameTooLong> {
    let dlen = dframe.len();

    msgid.set_compressed(dlen >= 512 && msgid.compressed());
    let dframe = body(&msgid, dframe);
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
    wframe.extend_from_slice(&dframe);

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
        let meta = raw >> 1;

        match raw & DirectionRepr::from_u8(1) == DirectionRepr::from_u8(0u8) {
            true => Direction::Request(MetaRequest::from(meta.as_::<UInt<_, _>>())),
            false => Direction::Response(MetaResponse::from(meta.as_::<UInt<_, _>>())),
        }
    }
}

impl From<Direction> for DirectionRepr {
    fn from(value: Direction) -> Self {
        let (meta, tag): (DirectionRepr, u8) = match value {
            Direction::Request(q) => (q.value.as_(), 0),
            Direction::Response(p) => (p.value.as_(), 1),
        };

        (meta << 1) | DirectionRepr::from_u8(tag)
    }
}

#[bilge::bitsize(64)]
#[derive(Clone, Copy, bilge::FromBits)]
pub struct MessageId {
    unstable_hashes: bool,
    pub direction: Direction,
    pub compressed: bool,
    reserved: u3,
    rest: u56,
}

impl MessageId {
    pub fn generate(d: impl Into<Direction>, compress: bool) -> MessageId {
        Self::new(
            cfg!(feature = "unstable"),
            d.into(),
            compress,
            u56::extract_u64(rand::random(), 0),
        )
    }

    pub fn empty(d: impl Into<Direction>) -> MessageId {
        Self::new(cfg!(feature = "unstable"), d.into(), false, u56::new(0))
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

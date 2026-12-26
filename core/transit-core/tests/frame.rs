//! The wire format: how frames are laid out, and how message ids pack their
//! bits. See the wiki's wire page.

use lz4_flex::block::decompress_size_prepended;
use proptest::{prelude::*, test_runner::TestCaseResult};
use rstest::rstest;
use transit_core::frame::{
    Direction, FrameLen, MessageId, MetaRequest, MetaResponse, PWFRAME_OVERHEAD, QWFRAME_OVERHEAD,
    pwframe_encode, qwframe_encode,
};

/// Splits a frame into its length prefix and the rest.
fn split_len(wframe: &[u8]) -> (usize, &[u8]) {
    let (len, frame) = wframe.split_at(size_of::<FrameLen>());
    (
        FrameLen::from_le_bytes(len.try_into().unwrap()) as usize,
        frame,
    )
}

/// Bodies shorter than this are never compressed.
const COMPRESS_FROM: usize = 512;

/// Random bytes that a failure doesn't print all of.
struct Payload(Vec<u8>);

impl std::fmt::Debug for Payload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} bytes", self.0.len())
    }
}

fn payload() -> impl Strategy<Value = Payload> {
    prop::collection::vec(any::<u8>(), 0..4096).prop_map(Payload)
}

/// Checks a frame's id and body against what went in. `asked` is whether the id
/// asked for compression.
fn check_body(
    sent: MessageId,
    asked: bool,
    id: &[u8],
    body: &[u8],
    payload: &[u8],
) -> TestCaseResult {
    let id = MessageId::try_from(id).unwrap();
    prop_assert!(id.tail() == sent.tail());
    prop_assert_eq!(id.direction(), sent.direction());
    prop_assert_eq!(id.compressed(), asked && payload.len() >= COMPRESS_FROM);

    if id.compressed() {
        prop_assert!(
            decompress_size_prepended(body).unwrap() == payload,
            "a different body"
        );
    } else {
        prop_assert!(body == payload, "a different body");
    }

    Ok(())
}

fn request_frame(dispatch: bool, compress: bool, route: u64, payload: &[u8]) -> TestCaseResult {
    let msgid = MessageId::generate(MetaRequest::new(dispatch), compress);
    let wframe = qwframe_encode(msgid, route, payload).unwrap();

    let (len, frame) = split_len(&wframe);
    prop_assert_eq!(len, frame.len(), "the prefix is the length of the rest");

    let (id, rest) = frame.split_at(8);
    let (route_bytes, body) = rest.split_at(8);
    prop_assert_eq!(route_bytes, route.to_le_bytes());
    prop_assert_eq!(wframe.len(), QWFRAME_OVERHEAD + body.len());
    check_body(msgid, compress, id, body, payload)
}

fn response_frame(compress: bool, payload: &[u8]) -> TestCaseResult {
    let msgid = MessageId::generate(MetaResponse::new(false, false), compress);
    let wframe = pwframe_encode(msgid, payload).unwrap();

    let (len, frame) = split_len(&wframe);
    prop_assert_eq!(len, frame.len(), "the prefix is the length of the rest");

    let (id, body) = frame.split_at(8);
    prop_assert_eq!(wframe.len(), PWFRAME_OVERHEAD + body.len());
    check_body(msgid, compress, id, body, payload)
}

#[rstest]
fn request_frame_layout(
    #[values(0, 1, 511, 512, 64 * 1024)] size: usize,
    #[values(false, true)] dispatch: bool,
    #[values(false, true)] compress: bool,
) {
    request_frame(dispatch, compress, 0x0123_4567_89ab_cdef, &vec![0xab; size]).unwrap();
}

#[rstest]
fn response_frame_layout(
    #[values(0, 1, 511, 512, 64 * 1024)] size: usize,
    #[values(false, true)] compress: bool,
) {
    response_frame(compress, &vec![0xab; size]).unwrap();
}

fn direction() -> impl Strategy<Value = Direction> {
    prop_oneof![
        any::<bool>().prop_map(|dispatch| MetaRequest::new(dispatch).into()),
        (any::<bool>(), any::<bool>())
            .prop_map(|(goaway, unknown)| MetaResponse::new(goaway, unknown).into()),
    ]
}

proptest! {
    #[test]
    fn any_request_frame_is_laid_out_right(
        route: u64,
        payload in payload(),
        dispatch: bool,
        compress: bool,
    ) {
        request_frame(dispatch, compress, route, &payload.0)?;
    }

    #[test]
    fn any_response_frame_is_laid_out_right(
        payload in payload(),
        compress: bool,
    ) {
        response_frame(compress, &payload.0)?;
    }

    #[test]
    fn a_message_id_survives_its_bytes(raw: u64) {
        let id = MessageId::from(raw);
        prop_assert_eq!(id.to_bytes(), raw.to_le_bytes());

        let back = MessageId::try_from(id.to_bytes().as_slice()).unwrap();
        prop_assert_eq!(back.to_bytes(), id.to_bytes());
    }

    #[test]
    fn setting_the_direction_keeps_the_rest_of_the_id(
        start in direction(),
        next in direction(),
        compress: bool,
    ) {
        let mut id = MessageId::generate(start, compress);
        let before = id.to_bytes();

        id.set_meta(next);

        prop_assert_eq!(id.direction(), next);
        prop_assert_eq!(id.compressed(), compress);
        prop_assert!(id.tail() == MessageId::from(u64::from_le_bytes(before)).tail());
    }
}

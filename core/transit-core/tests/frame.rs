//! The wire format: how frames are laid out, and how message ids pack their
//! bits. See `docs/wire.md`.

use proptest::prelude::*;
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

fn request_frame(msgid: MessageId, route: u64, payload: &[u8]) {
    let wframe = qwframe_encode(msgid, route, payload).unwrap();
    assert_eq!(wframe.len(), QWFRAME_OVERHEAD + payload.len());

    let (len, frame) = split_len(&wframe);
    assert_eq!(len, frame.len(), "the prefix is the length of the rest");

    let (id, rest) = frame.split_at(8);
    let (route_bytes, body) = rest.split_at(8);
    assert_eq!(id, msgid.to_bytes());
    assert_eq!(route_bytes, route.to_le_bytes());
    assert_eq!(body, payload);
}

fn response_frame(msgid: MessageId, payload: &[u8]) {
    let wframe = pwframe_encode(&msgid, payload).unwrap();
    assert_eq!(wframe.len(), PWFRAME_OVERHEAD + payload.len());

    let (len, frame) = split_len(&wframe);
    assert_eq!(len, frame.len(), "the prefix is the length of the rest");

    let (id, body) = frame.split_at(8);
    assert_eq!(id, msgid.to_bytes());
    assert_eq!(body, payload);
}

#[rstest]
fn request_frame_layout(
    #[values(0, 1, 511, 512, 64 * 1024)] size: usize,
    #[values(false, true)] dispatch: bool,
) {
    let payload = vec![0xab; size];
    request_frame(
        MessageId::generate(MetaRequest::new(dispatch)),
        0x0123_4567_89ab_cdef,
        &payload,
    );
}

#[rstest]
fn response_frame_layout(#[values(0, 1, 511, 512, 64 * 1024)] size: usize) {
    let payload = vec![0xab; size];
    response_frame(
        MessageId::generate(MetaResponse::new(false, false)),
        &payload,
    );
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
        payload in prop::collection::vec(any::<u8>(), 0..4096),
        dispatch: bool,
    ) {
        request_frame(MessageId::generate(MetaRequest::new(dispatch)), route, &payload);
    }

    #[test]
    fn any_response_frame_is_laid_out_right(
        payload in prop::collection::vec(any::<u8>(), 0..4096),
    ) {
        response_frame(MessageId::generate(MetaResponse::new(false, false)), &payload);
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
    ) {
        let mut id = MessageId::generate(start);
        let before = id.to_bytes();

        id.set_meta(next);

        prop_assert_eq!(id.direction(), next);
        prop_assert!(id.tail() == MessageId::from(u64::from_le_bytes(before)).tail());
    }
}

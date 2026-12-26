//! What a server does with bytes no transit client would send.

use futures::{AsyncReadExt, AsyncWriteExt};
use proptest::prelude::*;
use transit_client::ClientOptions;
use transit_core::{
    frame::{Direction, FrameLen, MessageId, MetaRequest, MetaResponse, qwframe_encode},
    route::RouteExt,
};
use transit_server::ServeOptions;
use transit_tests::{
    Mem, Server,
    mem::{MemNet, MemStream},
    proto::*,
};
use transit_tokio::RtTokio;
use transit_transport::ClientTransport;

async fn raw(net: &MemNet) -> MemStream {
    Mem::connect::<RtTokio>(net.clone()).await.unwrap()
}

fn request() -> MessageId {
    MessageId::generate(MetaRequest::new(false), false)
}

/// Reads one response: its message id, and its body.
async fn response(io: &mut MemStream) -> (MessageId, Vec<u8>) {
    let mut len = [0; size_of::<FrameLen>()];
    io.read_exact(&mut len).await.unwrap();

    let mut frame = vec![0; FrameLen::from_le_bytes(len) as usize];
    io.read_exact(&mut frame).await.unwrap();

    let body = frame.split_off(8);
    (MessageId::try_from(frame.as_slice()).unwrap(), body)
}

/// Sets the compressed bit of a frame whose body isn't.
fn mark_compressed(mut wframe: Vec<u8>) -> Vec<u8> {
    let id = size_of::<FrameLen>()..size_of::<FrameLen>() + size_of::<MessageId>();
    let mut msgid = MessageId::try_from(&wframe[id.clone()]).unwrap();
    msgid.set_compressed(true);
    wframe[id].copy_from_slice(&msgid.to_bytes());
    wframe
}

/// Whether the server hangs up without answering.
async fn hangs_up(io: &mut MemStream) -> bool {
    let mut rest = Vec::new();
    io.read_to_end(&mut rest).await.unwrap();
    rest.is_empty()
}

async fn still_serves(server: &Server) {
    let client = server.connect(ClientOptions::default()).await;
    let reply = client.route::<Echo>("hi".to_string()).await.unwrap();
    assert_eq!(reply.unwrap(), "hi");
}

#[tokio::test]
async fn a_request_that_doesnt_decode_gets_an_internal_error() {
    let server = Server::start(ServeOptions::default());
    let mut io = raw(&server.net).await;

    // Echo takes a string, and this isn't one.
    let id = request();
    let frame = qwframe_encode(id, Echo::ID, [0xff; 32]).unwrap();
    io.write_all(&frame).await.unwrap();

    let (answered, body) = response(&mut io).await;
    assert!(answered.tail() == id.tail());
    let reply: Result<String, TestError> = transit_core::__private::bitcode::decode(&body).unwrap();
    assert!(
        matches!(reply, Err(TestError::InternalError { .. })),
        "{reply:?}"
    );
}

#[tokio::test]
async fn an_unknown_route_is_answered_as_unknown() {
    let server = Server::start(ServeOptions::default());
    let mut io = raw(&server.net).await;

    let frame = qwframe_encode(request(), 0xdead_beef, []).unwrap();
    io.write_all(&frame).await.unwrap();

    let (id, body) = response(&mut io).await;
    assert_eq!(
        id.direction(),
        Direction::from(MetaResponse::new(false, true))
    );
    assert!(body.is_empty());
}

#[tokio::test]
async fn a_client_with_other_type_hashes_is_told_so() {
    let server = Server::start(ServeOptions::default());
    let mut io = raw(&server.net).await;

    // The lowest bit says which hashing the sender uses.
    let id = MessageId::from(u64::from_le_bytes(request().to_bytes()) ^ 1);
    let frame = qwframe_encode(id, Echo::ID, []).unwrap();
    io.write_all(&frame).await.unwrap();

    let (answered, body) = response(&mut io).await;
    assert!(
        answered.has_equivalent_stability(),
        "it answers with its own"
    );
    assert!(body.is_empty());
}

#[tokio::test]
async fn a_request_going_the_wrong_way_is_ignored() {
    let server = Server::start(ServeOptions::default());
    let mut io = raw(&server.net).await;

    let wrong_way = MessageId::generate(MetaRequest::new(true), false);
    io.write_all(&qwframe_encode(wrong_way, Echo::ID, []).unwrap())
        .await
        .unwrap();
    let id = request();
    io.write_all(&qwframe_encode(id, 0xdead_beef, []).unwrap())
        .await
        .unwrap();

    // The first answer is to the second request.
    assert!(response(&mut io).await.0.tail() == id.tail());
}

#[tokio::test]
async fn a_frame_longer_than_max_frame_len_hangs_up() {
    let server = Server::start(ServeOptions::default());
    let mut io = raw(&server.net).await;

    // Only the length: the server shouldn't wait for the rest, or make room.
    io.write_all(&FrameLen::MAX.to_le_bytes()).await.unwrap();

    assert!(hangs_up(&mut io).await);
    still_serves(&server).await;
}

#[tokio::test]
async fn a_frame_too_short_to_be_one_hangs_up() {
    let server = Server::start(ServeOptions::default());

    // Shorter than a message id, then a message id with no route.
    let mut no_route = 8u32.to_le_bytes().to_vec();
    no_route.extend(request().to_bytes());

    for bytes in [vec![1, 0, 0, 0, 0], no_route] {
        let mut io = raw(&server.net).await;
        io.write_all(&bytes).await.unwrap();
        assert!(hangs_up(&mut io).await, "{bytes:?}");
    }

    still_serves(&server).await;
}

#[tokio::test(start_paused = true)]
async fn a_frame_that_never_finishes_times_out() {
    let server = Server::start(ServeOptions::default());
    let mut io = raw(&server.net).await;

    let frame = qwframe_encode(request(), Echo::ID, [0; 64]).unwrap();
    io.write_all(&frame[..frame.len() / 2]).await.unwrap();

    assert!(hangs_up(&mut io).await);
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 64,
        // Each step that still fails prints its panic.
        max_shrink_iters: 16,
        ..ProptestConfig::default()
    })]

    #[test]
    fn random_bytes_never_take_the_server_down(
        bytes in prop::collection::vec(any::<u8>(), 0..512),
        body in prop::collection::vec(any::<u8>(), 0..512),
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap();

        runtime.block_on(async {
            let server = Server::start(ServeOptions::default());

            // Noise from the first byte, and noise in a well-formed frame.
            let frame = qwframe_encode(request(), Echo::ID, body).unwrap();
            for bytes in [bytes, mark_compressed(frame.clone()), frame] {
                let mut io = raw(&server.net).await;
                io.write_all(&bytes).await.unwrap();
                io.close().await.unwrap();
                let _ = io.read_to_end(&mut Vec::new()).await;
            }

            still_serves(&server).await;
        });
    }
}

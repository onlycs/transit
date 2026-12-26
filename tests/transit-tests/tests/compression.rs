//! Compressed frames: when they're used, and what happens with bad ones.

use futures::{AsyncReadExt, AsyncWriteExt};
use rstest::rstest;
use transit_client::{ClientOptions, RouteError};
use transit_core::{
    __private::bitcode,
    frame::{FrameLen, MessageId, MetaRequest, MetaResponse, QFRAME_OVERHEAD, qwframe_encode},
    route::RouteExt,
};
use transit_server::ServeOptions;
use transit_tests::{
    Client, Mem, Server,
    mem::{self, MemStream},
    proto::*,
};
use transit_tokio::RtTokio;
use transit_transport::{ClientTransport, ServerTransport};

/// Compresses to a few hundred bytes.
const BIG: usize = 64 * 1024;

fn client_options(compress: bool) -> ClientOptions {
    ClientOptions {
        compress,
        ..ClientOptions::default()
    }
}

fn serve_options(compress: bool) -> ServeOptions {
    ServeOptions {
        compress,
        ..ServeOptions::default()
    }
}

/// Reads one frame: its message id, and the rest.
async fn read_frame(io: &mut MemStream) -> (MessageId, Vec<u8>) {
    let mut len = [0; size_of::<FrameLen>()];
    io.read_exact(&mut len).await.unwrap();

    let mut frame = vec![0; FrameLen::from_le_bytes(len) as usize];
    io.read_exact(&mut frame).await.unwrap();

    let rest = frame.split_off(size_of::<MessageId>());
    (MessageId::try_from(frame.as_slice()).unwrap(), rest)
}

/// A frame with this exact body, and an id that says it's compressed. The
/// normal functions would compress it.
fn compressed_frame(mut id: MessageId, route: Option<u64>, body: &[u8]) -> Vec<u8> {
    id.set_compressed(true);

    let mut frame = id.to_bytes().to_vec();
    frame.extend(route.iter().flat_map(|route| route.to_le_bytes()));
    frame.extend(body);

    let mut wframe = FrameLen::try_from(frame.len())
        .unwrap()
        .to_le_bytes()
        .to_vec();
    wframe.extend(frame);
    wframe
}

/// The two ends don't have to agree: each frame says whether it's compressed.
#[rstest]
#[tokio::test]
async fn either_side_can_turn_it_off(
    #[values(false, true)] client: bool,
    #[values(false, true)] server: bool,
) {
    let server = Server::start(serve_options(server));
    let client = server.connect(client_options(client)).await;

    let text = "x".repeat(BIG);
    let reply = client.route::<Echo>(text.clone()).await.unwrap();

    assert!(reply.unwrap() == text, "came back different");
}

#[rstest]
#[tokio::test]
async fn a_dispatch_can_be_compressed_too(
    #[values(false, true)] client: bool,
    #[values(false, true)] server: bool,
) {
    let server = Server::start(serve_options(server));
    let client = server.connect(client_options(client)).await;
    let tx = client
        .dispatch::<Say, _, _>(|text| async move { Ok(text) })
        .await;

    let text = "x".repeat(BIG);
    let call = SayCall {
        tx,
        text: text.clone(),
    };
    let reply = client.route::<SayOnce>(call).await.unwrap();

    assert!(reply.unwrap() == text, "came back different");
}

#[rstest]
#[tokio::test]
async fn a_server_compresses_big_responses_unless_told_not_to(
    #[values(false, true)] compress: bool,
) {
    let server = Server::start(serve_options(compress));
    let mut io = Mem::connect::<RtTokio>(server.net.clone()).await.unwrap();

    let id = MessageId::generate(MetaRequest::new(false), false);
    let request = qwframe_encode(id, Big::ID, bitcode::encode(&(BIG as u32))).unwrap();
    io.write_all(&request).await.unwrap();
    let (id, body) = read_frame(&mut io).await;

    assert_eq!(id.compressed(), compress);
    assert_eq!(body.len() < BIG / 10, compress, "{} bytes", body.len());
}

#[rstest]
#[tokio::test]
async fn a_client_compresses_big_requests_unless_told_not_to(
    #[values(false, true)] compress: bool,
) {
    let (net, mut listener) = mem::network();
    let client = Client::connect(net, client_options(compress))
        .await
        .unwrap();
    tokio::spawn(async move { client.route::<Echo>("x".repeat(BIG)).await });

    let mut io = Mem::accept::<RtTokio>(&mut listener).await.unwrap();
    let (id, rest) = read_frame(&mut io).await;

    assert_eq!(id.compressed(), compress);
    let body = size_of::<MessageId>() + rest.len() - QFRAME_OVERHEAD;
    assert_eq!(body < BIG / 10, compress, "{body} bytes");
}

/// The limits are there to bound memory, so they have to hold for what a frame
/// turns into. Otherwise a few kilobytes can ask for gigabytes.
#[tokio::test]
async fn a_request_cant_decompress_past_max_frame_len() {
    let server = Server::start(ServeOptions {
        max_frame_len: 1024,
        ..ServeOptions::default()
    });
    let client = server.connect(ClientOptions::default()).await;

    let reply = client.route::<Length>("x".repeat(BIG)).await;
    assert!(!matches!(reply, Ok(Ok(_))), "it was accepted: {reply:?}");

    let reply = client.route::<Length>("small".to_string()).await.unwrap();
    assert_eq!(reply.unwrap(), 5);
}

#[tokio::test]
async fn a_response_cant_decompress_past_max_response_len() {
    let server = Server::start(ServeOptions::default());
    let client = server
        .connect(ClientOptions {
            max_response_len: 1024,
            ..ClientOptions::default()
        })
        .await;

    let reply = client.route::<Big>(BIG as u32).await;
    assert!(
        matches!(reply, Err(RouteError::Inner { .. })),
        "it was accepted"
    );

    let reply = client.route::<Big>(16).await.unwrap();
    assert_eq!(reply.unwrap().len(), 16);
}

/// Bodies that say they're compressed, and don't decompress.
#[rstest]
#[case::empty(&[])]
#[case::no_room_for_the_size(&[1, 0])]
#[case::only_a_size(&[16, 0, 0, 0])]
#[case::noise(&[0xab; 64])]
#[case::the_biggest_size(&[0xff, 0xff, 0xff, 0xff, 0x10, b'x'])]
#[tokio::test]
async fn a_body_that_doesnt_decompress_is_an_error(#[case] body: &[u8]) {
    // As a request: the server says so, and keeps the connection.
    let server = Server::start(ServeOptions::default());
    let mut io = Mem::connect::<RtTokio>(server.net.clone()).await.unwrap();
    for _ in 0..2 {
        let id = MessageId::generate(MetaRequest::new(false), false);
        io.write_all(&compressed_frame(id, Some(Echo::ID), body))
            .await
            .unwrap();

        let (answered, reply) = read_frame(&mut io).await;
        assert!(answered.tail() == id.tail());
        let reply: Result<String, TestError> = bitcode::decode(&reply).unwrap();
        assert!(
            matches!(reply, Err(TestError::InternalError { .. })),
            "{reply:?}"
        );
    }

    // As a response: the client's request fails.
    let (net, mut listener) = mem::network();
    let client = Client::connect(net, ClientOptions::default())
        .await
        .unwrap();
    let mut io = Mem::accept::<RtTokio>(&mut listener).await.unwrap();
    let answer = async {
        let (mut id, _) = read_frame(&mut io).await;
        id.set_meta(MetaResponse::new(false, false));
        io.write_all(&compressed_frame(id, None, body))
            .await
            .unwrap();
    };
    let (reply, ()) = futures::join!(client.route::<Echo>(String::new()), answer);
    assert!(matches!(reply, Err(RouteError::Inner { .. })), "{reply:?}");
}

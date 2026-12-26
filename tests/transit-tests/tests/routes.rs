//! Client → server calls.

use std::time::Duration;

use rstest::rstest;
use transit_client::{ClientOptions, RouteError};
use transit_tests::{Server, proto::*};

#[tokio::test]
async fn a_request_gets_its_response() {
    let server = Server::start(Default::default());
    let client = server.connect(ClientOptions::default()).await;

    let reply = client.route::<Echo>("hello".to_string()).await.unwrap();

    assert_eq!(reply.unwrap(), "hello");
}

#[tokio::test]
async fn a_route_error_comes_back_inside_ok() {
    let server = Server::start(Default::default());
    let client = server.connect(ClientOptions::default()).await;

    let reply = client.route::<Fail>(()).await.unwrap();

    assert!(matches!(reply, Err(TestError::Nope { .. })));
}

#[tokio::test]
async fn a_panicking_handler_answers_with_an_internal_error() {
    let server = Server::start(Default::default());
    let client = server.connect(ClientOptions::default()).await;

    let reply = client.route::<Panic>(()).await.unwrap();
    assert!(matches!(reply, Err(TestError::InternalError { .. })));

    // The connection is still fine afterwards.
    let reply = client
        .route::<Echo>("still here".to_string())
        .await
        .unwrap();
    assert_eq!(reply.unwrap(), "still here");
}

#[tokio::test]
async fn a_route_the_server_doesnt_have_fails() {
    let server = Server::start(Default::default());
    let client = server.connect(ClientOptions::default()).await;

    let reply = client.route::<Missing>(()).await;

    assert!(matches!(reply, Err(RouteError::Inner { .. })), "{reply:?}");
}

#[tokio::test(start_paused = true)]
async fn a_slow_response_times_out() {
    let server = Server::start(Default::default());
    let client = server
        .connect(ClientOptions {
            timeout: Duration::from_secs(1),
            ..ClientOptions::default()
        })
        .await;

    let reply = client.route::<Sleep>(5_000).await;

    assert!(
        matches!(reply, Err(RouteError::Timeout { .. })),
        "{reply:?}"
    );
}

#[tokio::test]
async fn requests_on_one_connection_run_at_once() {
    let server = Server::start(Default::default());
    let client = server.connect(ClientOptions::default()).await;

    let replies =
        futures::future::join_all((0..32).map(|n| client.route::<Echo>(n.to_string()))).await;

    for (n, reply) in replies.into_iter().enumerate() {
        assert_eq!(reply.unwrap().unwrap(), n.to_string());
    }
}

/// Sizes around 512 bytes, where compression starts, with text that compresses
/// well and text that doesn't.
#[rstest]
#[tokio::test]
async fn a_payload_of_any_size_comes_back_unchanged(
    #[values(0, 1, 400, 511, 512, 513, 64 * 1024, 1024 * 1024)] size: usize,
    #[values(false, true)] compressible: bool,
) {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let text = (0..size)
        .map(|_| {
            // xorshift, so a failure is reproducible
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            if compressible {
                'x'
            } else {
                char::from(b' ' + (state % 95) as u8)
            }
        })
        .collect::<String>();

    let server = Server::start(Default::default());
    let client = server.connect(ClientOptions::default()).await;

    // Twice, so a frame with the wrong length breaks the second one.
    for _ in 0..2 {
        let reply = client.route::<Echo>(text.clone()).await.unwrap();
        assert!(reply.unwrap() == text, "came back different");
    }
}

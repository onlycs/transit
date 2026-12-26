//! The size and concurrency limits in `ServeOptions` and `ClientOptions`.

use std::time::Duration;

use transit_client::{ClientOptions, RouteError};
use transit_server::ServeOptions;
use transit_tests::{Server, proto::*};

#[tokio::test]
async fn a_request_over_max_frame_len_closes_the_connection() {
    let server = Server::start(ServeOptions {
        max_frame_len: 1024,
        ..ServeOptions::default()
    });
    let client = server
        .connect(ClientOptions {
            compress: false,
            ..ClientOptions::default()
        })
        .await;

    let reply = client.route::<Echo>("x".repeat(2048)).await;
    assert!(matches!(reply, Err(RouteError::Inner { .. })), "{reply:?}");

    // The next request reconnects.
    let reply = client.route::<Echo>("small".to_string()).await.unwrap();
    assert_eq!(reply.unwrap(), "small");
}

#[tokio::test]
async fn a_response_over_max_frame_len_becomes_an_internal_error() {
    let server = Server::start(ServeOptions {
        max_frame_len: 1024,
        ..ServeOptions::default()
    });
    let client = server.connect(ClientOptions::default()).await;

    let reply = client.route::<Big>(2048).await.unwrap();

    assert!(
        matches!(reply, Err(TestError::InternalError { .. })),
        "{reply:?}"
    );
}

#[tokio::test]
async fn a_response_over_max_response_len_closes_the_connection() {
    let server = Server::start(ServeOptions {
        compress: false,
        ..ServeOptions::default()
    });
    let client = server
        .connect(ClientOptions {
            max_response_len: 1024,
            ..ClientOptions::default()
        })
        .await;

    let reply = client.route::<Big>(2048).await;
    assert!(matches!(reply, Err(RouteError::Inner { .. })), "{reply:?}");

    let reply = client.route::<Big>(16).await.unwrap();
    assert_eq!(reply.unwrap().len(), 16);
}

#[tokio::test(start_paused = true)]
async fn requests_past_the_servers_max_in_flight_get_an_internal_error() {
    let server = Server::start(ServeOptions {
        max_in_flight: 2,
        ..ServeOptions::default()
    });
    let client = server.connect(ClientOptions::default()).await;

    let replies = futures::future::join_all((0..4).map(|_| client.route::<Sleep>(1_000))).await;

    let internal = replies
        .iter()
        .filter(|reply| matches!(reply, Ok(Err(TestError::InternalError { .. }))))
        .count();
    let ok = replies
        .iter()
        .filter(|reply| matches!(reply, Ok(Ok(()))))
        .count();
    assert_eq!((ok, internal), (2, 2), "{replies:?}");
}

#[tokio::test(start_paused = true)]
async fn requests_past_the_clients_max_in_flight_wait_their_turn() {
    let server = Server::start(ServeOptions::default());
    let client = server
        .connect(ClientOptions {
            max_in_flight: 2,
            ..ClientOptions::default()
        })
        .await;

    let start = tokio::time::Instant::now();
    let replies = futures::future::join_all((0..4).map(|_| client.route::<Sleep>(1_000))).await;

    assert!(
        replies.iter().all(|reply| matches!(reply, Ok(Ok(())))),
        "{replies:?}"
    );
    assert!(start.elapsed() >= Duration::from_secs(2), "two at a time");
}

#[tokio::test(start_paused = true)]
async fn dispatches_past_the_clients_max_in_flight_get_an_internal_error() {
    let server = Server::start(ServeOptions::default());
    let client = server
        .connect(ClientOptions {
            max_in_flight: 1,
            ..ClientOptions::default()
        })
        .await;
    let tx = client
        .dispatch::<Slow, _, _>(|millis| async move {
            tokio::time::sleep(Duration::from_millis(millis)).await;
            Ok(())
        })
        .await;

    let mut outcomes = client
        .route::<SlowPair>(SlowCall { tx, millis: 1_000 })
        .await
        .unwrap()
        .unwrap();
    outcomes.sort_by_key(|outcome| matches!(outcome, Outcome::Internal));

    assert_eq!(outcomes, [Outcome::Answered, Outcome::Internal]);
}

#[tokio::test(start_paused = true)]
async fn a_connection_past_max_connections_waits_for_a_slot() {
    let server = Server::start(ServeOptions {
        max_connections: 1,
        ..ServeOptions::default()
    });
    let quick = ClientOptions {
        timeout: Duration::from_secs(1),
        ..ClientOptions::default()
    };

    let first = server.connect(quick.clone()).await;
    first
        .route::<Echo>("first".to_string())
        .await
        .unwrap()
        .unwrap();

    let second = server.connect(quick).await;
    let reply = second.route::<Echo>("second".to_string()).await;
    assert!(
        matches!(reply, Err(RouteError::Timeout { .. })),
        "{reply:?}"
    );

    drop(first);

    let reply = second.route::<Echo>("second".to_string()).await.unwrap();
    assert_eq!(reply.unwrap(), "second");
}

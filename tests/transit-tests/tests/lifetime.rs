//! How long connections, and the tasks that depend on them, live.

use std::{sync::Arc, time::Duration};

use tokio::sync::watch;
use transit_client::ClientOptions;
use transit_tests::{Server, proto::*, quick_idle};

#[tokio::test]
async fn run_until_closed_returns_when_the_client_goes_away() {
    let server = Server::start(Default::default());
    let client = server.connect(ClientOptions::default()).await;
    let tx = client
        .dispatch::<Ping, _, _>(|n| async move { Ok(n) })
        .await;

    client.route::<Subscribe>(tx).await.unwrap().unwrap();
    let mut ended = server.state.subscriptions_ended.subscribe();
    assert_eq!(*ended.borrow(), 0);

    drop(client);

    ended.wait_for(|ended| *ended == 1).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn an_idle_connection_closes_and_on_close_runs() {
    let server = Server::start(quick_idle());
    let client = server.connect(ClientOptions::default()).await;

    let closes = Arc::new(watch::Sender::new(0));
    let counter = Arc::clone(&closes);
    client
        .on_close(move || counter.send_modify(|closes| *closes += 1))
        .await;

    closes
        .subscribe()
        .wait_for(|closes| *closes == 1)
        .await
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_panicking_on_close_handler_doesnt_stop_the_others() {
    let server = Server::start(quick_idle());
    let client = server.connect(ClientOptions::default()).await;

    let closes = Arc::new(watch::Sender::new(0));
    let counter = Arc::clone(&closes);
    client
        .on_close(|| panic!("the handler panicked on purpose"))
        .await;
    client
        .on_close(move || counter.send_modify(|closes| *closes += 1))
        .await;

    // Nothing would ever wake this up, so give up after a while.
    let mut closes = closes.subscribe();
    let called = tokio::time::timeout(
        Duration::from_secs(60),
        closes.wait_for(|closes| *closes == 1),
    );
    assert!(called.await.is_ok(), "the second handler never ran");
}

#[tokio::test(start_paused = true)]
async fn the_next_request_after_a_close_reconnects() {
    let server = Server::start(quick_idle());
    let client = server.connect(ClientOptions::default()).await;
    client
        .route::<Echo>("first".to_string())
        .await
        .unwrap()
        .unwrap();

    // Long enough for the server to close the idle connection.
    tokio::time::sleep(Duration::from_secs(5)).await;

    let reply = client.route::<Echo>("second".to_string()).await.unwrap();
    assert_eq!(reply.unwrap(), "second");
}

#[tokio::test(start_paused = true)]
async fn a_request_in_flight_keeps_the_connection_open() {
    let server = Server::start(quick_idle());
    let client = server.connect(ClientOptions::default()).await;

    // A request that takes three idle timeouts. If the server closed the
    // connection while it ran, this would fail with "connection closed".
    let reply = client.route::<Sleep>(3_000).await.unwrap();

    assert!(reply.is_ok());
}

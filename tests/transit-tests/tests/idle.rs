//! When the server closes a connection for being idle. `quick_idle` waits 1s,
//! then gives the client 200ms after the goaway.

use std::time::Duration;

use tokio::{sync::watch, time::sleep};
use transit_client::ClientOptions;
use transit_tests::{Client, Server, proto::*, quick_idle};

/// Counts how many times the client's connection has closed.
async fn closes(client: &Client) -> watch::Receiver<usize> {
    let (tx, rx) = watch::channel(0);
    client
        .on_close(move || tx.send_modify(|closes| *closes += 1))
        .await;
    rx
}

#[tokio::test(start_paused = true)]
async fn a_connection_closes_after_idle_timeout_and_not_before() {
    let server = Server::start(quick_idle());
    let client = server.connect(ClientOptions::default()).await;
    let closes = closes(&client).await;

    sleep(Duration::from_millis(900)).await;
    assert_eq!(*closes.borrow(), 0);

    sleep(Duration::from_millis(600)).await;
    assert_eq!(*closes.borrow(), 1);
}

#[tokio::test(start_paused = true)]
async fn each_request_restarts_the_idle_timeout() {
    let server = Server::start(quick_idle());
    let client = server.connect(ClientOptions::default()).await;
    let closes = closes(&client).await;

    for _ in 0..5 {
        sleep(Duration::from_millis(700)).await;
        client.route::<Echo>(String::new()).await.unwrap().unwrap();
    }

    assert_eq!(*closes.borrow(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_long_request_is_followed_by_a_whole_idle_timeout() {
    let server = Server::start(quick_idle());
    let client = server.connect(ClientOptions::default()).await;
    let closes = closes(&client).await;

    client.route::<Sleep>(2_500).await.unwrap().unwrap();

    // Idle for 600ms of the 1s it's allowed.
    sleep(Duration::from_millis(600)).await;
    assert_eq!(*closes.borrow(), 0, "closed before a whole idle_timeout");
}

#[tokio::test(start_paused = true)]
async fn an_idle_close_doesnt_drop_a_subscription_silently() {
    let server = Server::start(quick_idle());
    let client = server.connect(ClientOptions::default()).await;
    let mut closes = closes(&client).await;
    let tx = client
        .dispatch::<Ping, _, _>(|n| async move { Ok(n) })
        .await;
    client.route::<Subscribe>(tx).await.unwrap().unwrap();

    // Both sides find out: the client's callback runs, and so does whatever
    // comes after the server's `run_until_closed`.
    let mut ended = server.state.subscriptions_ended.subscribe();
    closes.wait_for(|closes| *closes == 1).await.unwrap();
    ended.wait_for(|ended| *ended == 1).await.unwrap();
}

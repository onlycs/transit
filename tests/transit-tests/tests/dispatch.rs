//! Server → client calls.

use std::time::Duration;

use transit_client::ClientOptions;
use transit_tests::{Client, Server, proto::*, quick_idle};

async fn ping_handler(client: &Client) -> PingTx {
    client
        .dispatch::<Ping, _, _>(|n| async move { Ok(n) })
        .await
}

#[tokio::test]
async fn a_dispatch_reaches_the_clients_handler() {
    let server = Server::start(Default::default());
    let client = server.connect(ClientOptions::default()).await;
    let tx = ping_handler(&client).await;

    let outcome = client.route::<PingOnce>(tx).await.unwrap().unwrap();

    assert_eq!(outcome, Outcome::Answered);
}

#[tokio::test]
async fn a_cancelled_handler_cant_be_reached() {
    let server = Server::start(Default::default());
    let client = server.connect(ClientOptions::default()).await;
    let tx = ping_handler(&client).await;

    client.dispatch_cancel(tx).await;
    let outcome = client.route::<PingOnce>(tx).await.unwrap().unwrap();

    assert_eq!(outcome, Outcome::Unreachable);
}

#[tokio::test]
async fn a_panicking_handler_answers_with_an_internal_error() {
    let server = Server::start(Default::default());
    let client = server.connect(ClientOptions::default()).await;
    let tx = client
        .dispatch::<Boom, _, _>(|()| async move { panic!("the handler panicked on purpose") })
        .await;

    let outcome = client.route::<BoomOnce>(tx).await.unwrap().unwrap();

    assert_eq!(outcome, Outcome::Internal);
}

#[tokio::test(start_paused = true)]
async fn a_dispatch_waiting_on_its_answer_keeps_the_connection_open() {
    let server = Server::start(quick_idle());
    let client = server.connect(ClientOptions::default()).await;
    let tx = client
        .dispatch::<Slow, _, _>(|millis| async move {
            tokio::time::sleep(Duration::from_millis(millis)).await;
            Ok(())
        })
        .await;

    // The handler takes three idle timeouts to answer.
    let call = SlowCall { tx, millis: 3_000 };
    let outcome = client.route::<SlowOnce>(call).await.unwrap().unwrap();

    assert_eq!(outcome, Outcome::Answered);
}

#[tokio::test(start_paused = true)]
async fn a_dispatch_from_a_background_task_keeps_the_connection_open() {
    let server = Server::start(quick_idle());
    let client = server.connect(ClientOptions::default()).await;
    let tx = client
        .dispatch::<Slow, _, _>(|millis| async move {
            tokio::time::sleep(Duration::from_millis(millis)).await;
            Ok(())
        })
        .await;

    // The request is answered straight away, so only the dispatch keeps the
    // connection busy, for three idle timeouts.
    client
        .route::<SlowLater>(SlowCall { tx, millis: 3_000 })
        .await
        .unwrap()
        .unwrap();

    let mut later = server.state.later.subscribe();
    let outcome = later.wait_for(Option::is_some).await.unwrap().clone();
    assert_eq!(outcome, Some(Outcome::Answered));
}

#[tokio::test(start_paused = true)]
async fn a_handle_works_again_after_a_reconnect() {
    let server = Server::start(quick_idle());
    let client = server.connect(ClientOptions::default()).await;
    let tx = ping_handler(&client).await;

    // Long enough for the server to close the idle connection.
    tokio::time::sleep(Duration::from_secs(5)).await;

    let outcome = client.route::<PingOnce>(tx).await.unwrap().unwrap();
    assert_eq!(outcome, Outcome::Answered);
}

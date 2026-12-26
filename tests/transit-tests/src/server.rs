//! The server side of the test protocol.

use std::{sync::Arc, time::Duration};

use tokio::sync::watch;
use transit_core::InternalError;
use transit_server::{cx::TransitCx, router::Router};

use crate::{panic_quietly, proto::*};

/// What the server's handlers have seen.
pub struct State {
    /// How many subscriptions' `run_until_closed` has returned.
    pub subscriptions_ended: watch::Sender<usize>,
    /// What happened to the dispatch `SlowLater` sent.
    pub later: watch::Sender<Option<Outcome>>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            subscriptions_ended: watch::Sender::new(0),
            later: watch::Sender::new(None),
        }
    }
}

pub fn router(state: Arc<State>) -> Arc<Router<State>> {
    Router::new(state)
        .route::<Echo, _>(echo)
        .route::<EchoEverything, _>(echo_everything)
        .route::<Lookup, _>(lookup)
        .route::<Fail, _>(fail)
        .route::<Panic, _>(panic)
        .route::<Sleep, _>(sleep)
        .route::<Subscribe, _>(subscribe)
        .route::<PingOnce, _>(ping_once)
        .route::<BoomOnce, _>(boom_once)
        .route::<SlowOnce, _>(slow_once)
        .route::<SlowLater, _>(slow_later)
        .route::<SlowPair, _>(slow_pair)
        .route::<SayOnce, _>(say_once)
        .route::<Length, _>(length)
        .route::<Big, _>(big)
        .build()
}

async fn echo(_: TransitCx<State>, text: String) -> Result<String, TestError> {
    Ok(text)
}

async fn echo_everything(_: TransitCx<State>, it: Everything) -> Result<Everything, TestError> {
    Ok(it)
}

async fn lookup(_: TransitCx<State>, id: u64) -> Result<(), LookupError> {
    Err(NotFound { id }.into())
}

async fn fail(_: TransitCx<State>, (): ()) -> Result<(), TestError> {
    Err(Nope.into())
}

async fn panic(_: TransitCx<State>, (): ()) -> Result<(), TestError> {
    panic_quietly()
}

async fn sleep(_: TransitCx<State>, millis: u64) -> Result<(), TestError> {
    tokio::time::sleep(Duration::from_millis(millis)).await;
    Ok(())
}

/// Holds the subscription open until the connection closes.
async fn subscribe(cx: TransitCx<State>, _tx: PingTx) -> Result<(), TestError> {
    let client = cx.client();
    let state = Arc::clone(cx.state());

    tokio::spawn(async move {
        let finished = client.run_until_closed(std::future::pending::<()>()).await;
        assert!(finished.is_none(), "a pending future can't finish");
        state.subscriptions_ended.send_modify(|ended| *ended += 1);
    });

    Ok(())
}

fn outcome<T, E>(result: Result<Result<T, TestError>, E>) -> Outcome {
    match result {
        Ok(Ok(_)) => Outcome::Answered,
        Ok(Err(TestError::InternalError { .. })) => Outcome::Internal,
        Ok(Err(_)) => Outcome::HandlerError,
        Err(_) => Outcome::Unreachable,
    }
}

async fn ping_once(cx: TransitCx<State>, tx: PingTx) -> Result<Outcome, TestError> {
    match cx.client().dispatch::<Ping>(tx, 7).await {
        Ok(Ok(7)) => Ok(Outcome::Answered),
        Ok(Ok(_)) => Ok(Outcome::HandlerError),
        other => Ok(outcome(other)),
    }
}

async fn boom_once(cx: TransitCx<State>, tx: BoomTx) -> Result<Outcome, TestError> {
    Ok(outcome(cx.client().dispatch::<Boom>(tx, ()).await))
}

async fn slow_once(cx: TransitCx<State>, call: SlowCall) -> Result<Outcome, TestError> {
    Ok(outcome(
        cx.client().dispatch::<Slow>(call.tx, call.millis).await,
    ))
}

async fn slow_later(cx: TransitCx<State>, call: SlowCall) -> Result<(), TestError> {
    let client = cx.client();
    let state = Arc::clone(cx.state());

    tokio::spawn(async move {
        let result = client.dispatch::<Slow>(call.tx, call.millis).await;
        state.later.send_replace(Some(outcome(result)));
    });

    Ok(())
}

async fn slow_pair(cx: TransitCx<State>, call: SlowCall) -> Result<Vec<Outcome>, TestError> {
    let client = cx.client();
    let (a, b) = futures::join!(
        client.dispatch::<Slow>(call.tx, call.millis),
        client.dispatch::<Slow>(call.tx, call.millis),
    );

    Ok(vec![outcome(a), outcome(b)])
}

async fn say_once(cx: TransitCx<State>, call: SayCall) -> Result<String, TestError> {
    match cx.client().dispatch::<Say>(call.tx, call.text).await {
        Ok(reply) => reply,
        Err(error) => Err(InternalError {
            message: error.to_string(),
        }
        .into()),
    }
}

async fn length(_: TransitCx<State>, text: String) -> Result<u64, TestError> {
    Ok(text.len() as u64)
}

async fn big(_: TransitCx<State>, len: u32) -> Result<String, TestError> {
    Ok("x".repeat(len as usize))
}

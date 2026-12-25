# Dispatch: the server calling the client

Routes go client → server. Dispatches go the other way: the client registers a handler, and the server calls it over the connection the client already opened. No second connection, no polling.

## How it fits together

1. In your protocol crate, declare it:

   ```rust
   dispatch! {
       Notify(Message) -> Result<(), NotifyError>;
   }

   #[record]
   pub struct Subscribe {
       pub topic: String,
       pub notify: NotifyTx,
   }

   route! {
       Sub(Subscribe) -> Result<(), SubError>;
   }
   ```

2. The client registers a handler and gets a `NotifyTx` back. A `NotifyTx` is the address of that one handler.
3. The client sends the `NotifyTx` to the server, inside a normal request (`Sub` here).
4. The server calls `cx.client().dispatch::<Notify>(tx, message)` and gets the handler's answer back.

The server can't call a client that hasn't given it a `NotifyTx`. Nothing else is exposed.

## Client side

Rust:

```rust
let tx = client
    .dispatch::<Notify, _, _>(|message: Message| async move {
        println!("got {message:?}");
        Ok(())
    })
    .await;

client.route::<Sub>(Subscribe { topic: "news".into(), notify: tx }).await??;
```

The handler is a `Fn`, so it can be called many times, and several calls can run at once. Capture whatever state you need in the closure.

`client.dispatch_cancel(tx)` unregisters it. Dispatches to that `NotifyTx` get "unknown route" from then on.

When the connection closes, the server forgets every `NotifyTx` it was given. `client.on_close(callback)` runs a callback every time that happens, so that's where to send them again. Sending one reconnects.

Other languages have their own versions of this: [uniffi](client-uniffi.md#being-called-back) and [browsers](client-browser.md#being-called-back).

## Server side

```rust
async fn sub(cx: TransitCx<MyState>, req: Subscribe) -> Result<(), SubError> {
    let reply = cx.client().dispatch::<Notify>(req.notify, Message::hello()).await;

    match reply {
        Ok(Ok(())) => {}                            // the client handled it
        Ok(Err(e)) => warn!("client said no: {e}"), // the client's handler returned an error
        Err(e) => warn!("couldn't reach it: {e}"),  // connection closed, unknown handler, ...
    }

    Ok(())
}
```

Same two layers as a client calling a route: the outer `Result` is transit, the inner one is the dispatch's error.

To keep calling the client after the request is done (subscriptions, say), take a handle to it with `cx.client()` and move that into a task:

```rust
async fn sub(cx: TransitCx<MyState>, req: Subscribe) -> Result<(), SubError> {
    let client = cx.client();

    tokio::spawn(async move {
        client
            .run_until_closed(async {
                while let Some(message) = next_message(&req.topic).await {
                    if client.dispatch::<Notify>(req.notify, message).await.is_err() {
                        break; // the client dropped the handler
                    }
                }
            })
            .await;
    });

    Ok(())
}
```

`run_until_closed` stops the loop as soon as the connection closes, even while it's waiting on `next_message`. Without it, the task would only notice on its next dispatch.

## Things to know

- **A `NotifyTx` is tied to the connection it came over.** `cx.client()` is the connection that request came in on. When the client reconnects, the server needs a new request with the `NotifyTx` in it. The `NotifyTx` itself stays valid on the client, so send the same one again.
- **Dispatches count as activity, quiet stretches don't.** The server's `idle_timeout` isn't counted while a dispatch is waiting for its answer, and starts over once the answer arrives. A subscription that sends nothing for `idle_timeout` (60s by default) gets a goaway like any idle connection. The client's `on_close` is where it subscribes again, and that request reconnects.
- **There's no timeout on a dispatch.** It waits until the client answers or the connection closes. Wrap it in your runtime's timeout if that matters.
- **Handlers stay until you remove them.** Each `dispatch`/`on_<name>` call adds one, and `dispatch_cancel`/`off_<name>` removes it. Register once and reuse the `NotifyTx`, rather than registering one per subscription.
- **A client handler that panics answers with an `InternalError`.** That's in Rust, unless panics abort (as they do on wasm). A JS or uniffi handler that throws does the same.
- **A `NotifyTx` the client doesn't know** (a made-up one, or one from another client) gets "unknown route" back.
- **The client's `max_in_flight` limits incoming dispatches too.** The client runs at most that many at once and answers the rest with an internal error, the same as the server does for routes.

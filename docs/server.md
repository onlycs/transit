# Servers

```toml
[dependencies]
my-proto = { path = "../my-proto" }
transit-server = { git = "https://codeberg.org/tendulkar/transit" }
transit-tcp = { git = "https://codeberg.org/tendulkar/transit" }
transit-tokio = { git = "https://codeberg.org/tendulkar/transit" }
tokio = { version = "1", features = ["rt-multi-thread", "macros"] }
```

## Handlers

A handler is an `async fn` that takes a `TransitCx` and the route's request, and returns the route's response:

```rust
use std::sync::Arc;

use my_proto::{GetUser, GetUserError, NotFound, User};
use transit_server::cx::TransitCx;

struct MyState {
    db: Database,
}

async fn get_user(cx: TransitCx<MyState>, id: u64) -> Result<User, GetUserError> {
    let user = cx.state().db.find(id).await.ok_or(NotFound { id })?;
    Ok(user)
}
```

- `cx.state()` is your state, as an `&Arc<S>`.
- Routes with no request (`Ping()`) take `()`.
- Handlers have to be `Send`, since they get spawned onto your runtime.
- `cx.client()` is how you call the client back. See [dispatch](dispatch.md).

## Routers

```rust
use transit_server::router::Router;

let router = Router::new(Arc::new(MyState { db }))
    .route::<GetUser, _>(get_user)
    .route::<Ping, _>(ping)
    .build();
```

`build()` puts it in an `Arc`, so one router can serve on several transports at once.

No state? `Router::stateless()` gives you a `Router<()>`, and your handlers take `TransitCx<()>`.

A request for a route the router doesn't have gets "unknown route" back. So does a request from a client whose route id doesn't match, because its types are different from yours. See [stability](stability.md).

## Serving

```rust
use transit_server::ServeOptions;
use transit_tcp::TransitTcp;
use transit_tokio::RtTokio;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();

    let router = /* ... */;

    transit_server::serve::<RtTokio, TransitTcp, _>(
        "0.0.0.0:8080".parse().unwrap(),
        ServeOptions::default(),
        router,
    )
    .await
    .unwrap();
}
```

`serve::<Runtime, Transport, _>(listen_options, serve_options, router)` only returns if it can't listen. Accept and handshake errors are logged and skipped.

Several transports at once? Spawn several `serve`s with the same router:

```rust
tokio::spawn(transit_server::serve::<RtTokio, TransitTcp, _>(tcp_addr, opts.clone(), Arc::clone(&router)));
transit_server::serve::<RtTokio, TransitWs<TransitTcp>, _>((ws_addr, ws_opts), opts, router).await?;
```

[Transports](transports.md) has TLS, mTLS and websockets.

## `ServeOptions`

| Field | Default | What it does |
| --- | --- | --- |
| `max_frame_len` | 5 MiB | The biggest request or response, in bytes. A bigger request closes the connection. A bigger response is replaced by an internal error. |
| `max_in_flight` | 64 | Requests handled at once, per connection. Past that, new requests get an internal error straight away. |
| `max_connections` | 512 | Open connections. New ones wait until one closes. |
| `idle_timeout` | 60s | Close a connection after this long with no requests running. |
| `goaway_grace` | 5s | After telling an idle client goodbye, how long to keep listening before hanging up. |

Worst case, each connection holds a small multiple of `max_in_flight * max_frame_len` in memory. Size those two together.

What all of these mean for a running connection is in [connections](connections.md).

## Logging

Transit logs with [`tracing`](https://docs.rs/tracing). Set up a subscriber (`tracing_subscriber::fmt::init()` is fine) or you won't see anything. Handshake failures and internal errors are `debug!` and `warn!`. Turn on `trace` if you want to see every frame.

## Panics

With `panic = "unwind"` (the default), a panicking handler gets caught, and the client gets an `InternalError` ("server panicked while responding"). The connection and every other request on it keep going.

With `panic = "abort"`, a panic takes the whole process down. `serve` logs a warning about this when it starts.

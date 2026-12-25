# Rust clients

```toml
[dependencies]
my-proto = { path = "../my-proto" }
transit-client = { git = "https://codeberg.org/tendulkar/transit" }
transit-tcp = { git = "https://codeberg.org/tendulkar/transit" }
transit-tokio = { git = "https://codeberg.org/tendulkar/transit" }
```

## Connecting and calling

```rust
use my_proto::GetUser;
use transit_client::{ClientOptions, TransitClient};
use transit_tcp::TransitTcp;
use transit_tokio::RtTokio;

let client = TransitClient::<RtTokio, TransitTcp>::connect(
    "127.0.0.1:8080".to_string(),
    ClientOptions::default(),
)
.await?;

let user = client.route::<GetUser>(4).await??;
```

Yes, that's two `?`s:

- The outer one is transit stuff, a `RouteError`:
  - `Connect`: couldn't (re)connect.
  - `Timeout`: no response in time.
  - `Inner`: the connection died, the server didn't know the route, and so on.
- The inner one is your route's error, the one you wrote in `error!`.

`connect` connects right away, so a bad address fails there and not on your first request.

## TLS

```rust
use transit_tls::{TransitTls, client::{RootCa, TlsOptions}};

let client = TransitClient::<RtTokio, TransitTls<TransitTcp>>::connect(
    TlsOptions {
        inner: "example.com:8443".to_string(),
        server_name: "example.com".to_string(),
        ca: RootCa::Internal, // the platform's certs. RootCa::Pem(pem) for your own CA
        client: None,         // Some(ClientAuth { cert_chain, key }) for mTLS
    }
    .build()?,
    ClientOptions::default(),
)
.await?;
```

Everything is PEM. Or skip `TlsOptions` and pass your own rustls config. See [transports](transports.md#tls).

## `ClientOptions`

| Field              | Default | What it does                                                                                                    |
| ------------------ | ------- | --------------------------------------------------------------------------------------------------------------- |
| `timeout`          | 60s     | How long one `route` call waits for its response.                                                               |
| `max_in_flight`    | 64      | Requests at once. More than that wait. Keep it at or under the server's `max_in_flight`.                        |
| `max_response_len` | 5 MiB   | The biggest accepted frame, closing the connection otherwise. Keep it at or above the server's `max_frame_len`. |

## Things to know

- Make one client and share it (`Arc` it). `route` takes `&self`, and requests share one connection. Don't make a client per request, that's silly.
- Reconnecting is lazy. If the connection died, the _next_ request reconnects. Requests that were in flight when it died fail with "connection closed" and don't get retried.
- Dropping the client closes its connection.
- Client and server need the same `unstable` setting, or every request fails. See [stability](stability.md).
- Logging is `tracing`, same as the server.

## Being called back

`client.dispatch::<Notify, _, _>(handler).await` registers a handler for a `dispatch!` and gives you a `NotifyTx` to send to the server. `client.dispatch_cancel(tx)` removes it, and `client.on_close(callback)` runs a callback every time the connection closes, so you can send your `NotifyTx`s again. See [dispatch](dispatch.md).

# Transports and runtimes

Transit needs a reliable, ordered byte stream and a way to spawn tasks and sleep. It doesn't care where either comes from. Both are traits, and you pick them with type parameters:

```rust
transit_server::serve::<RtTokio, TransitTls<TransitTcp>, _>(...)
TransitClient::<RtTokio, TransitTcp>::connect(...)
```

## Transports

| Transport          | Client                         | Server | Options                                                    |
| ------------------ | ------------------------------ | ------ | ---------------------------------------------------------- |
| `TransitTcp`       | yes                            | yes    | client: `"host:port"` (a `String`), server: a `SocketAddr` |
| `TransitTls<I>`    | yes                            | yes    | `<I's options>` plus a rustls config                       |
| `TransitWs<I>`     | no                             | yes    | `(<I's options>, WsListenOptions { path, config })`        |
| browser websockets | yes, built into `transit-wasm` | no     | a `ws://` / `wss://` URL                                   |

They stack: `TransitTls<TransitTcp>`, `TransitWs<TransitTcp>`, `TransitWs<TransitTls<TransitTcp>>`.

`TransitTcp` uses [async-net](https://docs.rs/async-net), which runs its own reactor, so it works with any runtime, tokio included.

### TCP

```rust
// server
transit_server::serve::<RtTokio, TransitTcp, _>("0.0.0.0:8080".parse()?, opts, router).await?;

// client
TransitClient::<RtTokio, TransitTcp>::connect("example.com:8080".into(), ClientOptions::default()).await?;
```

### TLS

[rustls](https://github.com/rustls/rustls), barely wrapped. `TransitTls<I>` takes the inner transport's options plus a rustls config:

- server: `TlsConfig { inner, config: Arc<rustls::ServerConfig> }`
- client: `TlsConfig { inner, server_name, config: Arc<rustls::ClientConfig> }`

So anything rustls can do (cert rotation, ACME, pinning, ALPN, custom verifiers), you can do: build the config yourself and pass it in.

For the common case, `TlsOptions` builds those for you, from PEM.

Server:

```rust
use transit_tls::{TransitTls, server::TlsOptions};

let tls = TlsOptions {
    inner: "0.0.0.0:8443".parse()?,
    cert_chain: std::fs::read("cert.pem")?, // leaf first
    private_key: std::fs::read("key.pem")?,
    client_ca: None, // Some(ca_pem) to require client certificates (mTLS)
}
.build()?;

transit_server::serve::<RtTokio, TransitTls<TransitTcp>, _>(tls, opts, router).await?;
```

Client:

```rust
use transit_tls::{TransitTls, client::{ClientAuth, RootCa, TlsOptions}};

let tls = TlsOptions {
    inner: "example.com:8443".to_string(),
    server_name: "example.com".to_string(), // a hostname or an IP address
    ca: RootCa::Internal, // the platform's verifier. RootCa::Bytes(ca_pem) to trust only your CA
    client: Some(ClientAuth {
        cert_chain: std::fs::read("client.pem")?,
        key: std::fs::read("client-key.pem")?,
    }),                   // or None, without mTLS
}
.build()?;

TransitClient::<RtTokio, TransitTls<TransitTcp>>::connect(tls, ClientOptions::default()).await?;
```

Your own config:

```rust
let config: rustls::ClientConfig = /* ... */;
TransitClient::<RtTokio, TransitTls<TransitTcp>>::connect(
    TlsConfig {
        inner: "example.com:8443".to_string(),
        server_name: "example.com".try_into()?,
        config: Arc::new(config),
    },
    ClientOptions::default(),
)
.await?;
```

Things to know:

- **Crypto providers:** `aws-lc` (the default) or `ring`. ring is easier to cross-compile, so pick it for Android and iOS: `default-features = false, features = ["ring"]`, on `transit-tls`, or on `transit-ffi` for uniffi builds. `TlsOptions::build` uses the process-wide default provider if you've installed one.
- **mTLS rejections:** with TLS 1.3, a client without a good certificate finishes its handshake before the server says no. Its first request fails with "connection closed", not `connect`.
- **Handshake time:** the server gives each TLS handshake 10 seconds.
- **Android:** the platform verifier (`RootCa::Internal`) needs JNI setup first, see [rustls-platform-verifier](https://github.com/rustls/rustls-platform-verifier#android). `RootCa::Bytes` skips it.

### Websockets

Server only, for browsers.

```rust
use transit_ws::{TransitWs, WsListenOptions};
use tungstenite::protocol::WebSocketConfig; // tungstenite = "0.30"

let ws = WsListenOptions {
    path: "rpc".into(), // only ws://host/rpc is accepted, everything else is a 404
    config: WebSocketConfig::default(),
};

transit_server::serve::<RtTokio, TransitWs<TransitTcp>, _>((addr, ws), opts, router).await?;
```

Binary messages only. The handshake gets 10 seconds too.

For `wss://`, put TLS _under_ the websocket: `TransitWs<TransitTls<TransitTcp>>`, with options `(tls_options, ws_options)`. Or put a reverse proxy in front and stay on `TransitWs<TransitTcp>`.

## Runtimes

| Runtime     | Crate              | Notes                                                   |
| ----------- | ------------------ | ------------------------------------------------------- |
| `RtTokio`   | `transit-tokio`    | Needs a tokio runtime running.                          |
| `RtAsyncIo` | `transit-async-io` | What the uniffi bindings use. Brings its own executor.  |
| `RtWasm`    | `transit-wasm`     | Browsers. You don't pick this one, `transit-wasm` does. |

## Writing your own

### A runtime

```rust
use transit_rt::{Runtime, send::ArchSend};

pub struct MyRt;

impl Runtime for MyRt {
    fn spawn(fut: impl Future<Output = ()> + ArchSend + 'static) {
        my_executor::spawn(fut);
    }

    fn sleep(dur: Duration) -> impl Future<Output = ()> + ArchSend {
        my_executor::sleep(dur)
    }
}
```

`ArchSend` is `Send`, except on wasm (with the `futures-not-send` feature), where it's nothing at all, because nothing there is `Send`.

### A transport

Implement `ClientTransport`, `ServerTransport`, or both, from `transit-transport`:

```rust
pub trait ClientTransport: 'static {
    type IO: AsyncWrite + AsyncRead + Unpin + ArchSend + 'static;
    type ConnectOptions: Clone;
    type ConnectError: snafu::AsErrorSource + Debug;

    fn connect<Rt: Runtime>(opts: Self::ConnectOptions)
        -> impl Future<Output = Result<Self::IO, Self::ConnectError>> + ArchSend;
}

pub trait ServerTransport: 'static {
    type IO: AsyncRead + AsyncWrite + Unpin + ArchSend + 'static;
    type Error: snafu::AsErrorSource + std::error::Error + Debug + 'static;
    type Pending: ArchSend;
    type Listener;
    type ListenOptions;

    fn listen<Rt: Runtime>(opts: Self::ListenOptions) -> impl Future<Output = Result<Self::Listener, Self::Error>> + ArchSend;
    fn accept<Rt: Runtime>(listener: &mut Self::Listener) -> impl Future<Output = Result<Self::Pending, Self::Error>> + ArchSend;
    fn handshake<Rt: Runtime>(pending: Self::Pending) -> impl Future<Output = Result<Self::IO, Self::Error>> + ArchSend;
}
```

- `IO` is a `futures` byte stream. Transit does its own framing, so any reliable, ordered stream of bytes works: QUIC streams, unix sockets, a pipe, whatever.
- The server's work is split in two. `accept` should be quick, because the accept loop waits on it. `handshake` runs in the connection's own task, so slow stuff (TLS, websocket upgrades) goes there.
- A wrapper transport like `TransitTls<I>` is generic over the transport inside it, and its options hold the inner one's (`TlsConfig { inner, .. }`). Copy that pattern if you want yours to stack.

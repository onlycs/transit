# transit docs

## So what does transit do, actually?

It's RPC. You send a thing, you get a thing back. You write a route like this, once, in a crate both sides depend on:

```rust
route! {
    GetUser(u64) -> Result<User, GetUserError>;
}
```

The server registers a handler for it:

```rust
async fn get_user(cx: TransitCx<MyState>, id: u64) -> Result<User, GetUserError> { ... }

let router = Router::new(Arc::new(MyState::default()))
    .route::<GetUser, _>(get_user)
    .build();
```

And the client calls `client.route::<GetUser>(id).await` and gets a `Result` back. From Go, Swift, Kotlin, Python or the browser, it's `route_get_user(transit, id)`, generated for you.

No protobuf, no schema files, no build step. Your Rust is the schema; done.

## ok but why not use (insert thing here)

- **Route IDs are hashes of the types.** The id is `xxh3(name + request type + response type)`. Change a struct on the server and forget to update a client, and you get "unknown route" instead of cursed garbage you spend half a year debugging. This is honestly the main reason transit exists. See [stability](stability.md).
- **It's small on the wire.** 20 bytes of overhead per request, 12 per response. Everything else is your data, [bitcode](https://github.com/SoftbearStudios/bitcode)-encoded. See [the wire format](wire.md).
- **Doesn't care about your runtime.** The runtime trait is two functions. Write your own if you want.
- **Doesn't care about your transport, either.** TCP, TLS on top of whatever (mTLS too, if you're into that), websockets. Also a trait. See [transports and runtimes](transports.md).
- **Other languages just work.** The macros spit out [uniffi](https://mozilla.github.io/uniffi-rs/) bindings (Go, Swift, Kotlin, Python) and TypeScript-typed wasm bindings for the browser.
- **The server can call the client back.** `dispatch!` routes go server → client. See [dispatch](dispatch.md).

## Stuff it does that you don't have to think about

- A bunch of requests share one connection.
- The client reconnects if the connection died.
- Connections stay open as long as you're using them. The server closes idle ones politely (with a goaway, so nothing in flight gets cut off).
- Requests time out (60s default, change it).
- If your handler panics, the client gets an `InternalError`.[^1] Every route's error type has `InternalError` in it automatically. You're welcome.

## What does transit _not_ do?

- Compression (yet).
- Schema files for non-Rust people. Your protocol crate is the schema; other languages get generated bindings.
- Connection striping/inverse multiplexing/splitting a request across `TcpStream`s to make it go faster. If I do this, it will not be anytime soon.
- Graceful server shutdown. `serve` runs until your process stops.
- Talking between a client and a server that disagree on `unstable`. More on this in [stability](stability.md).

## The docs

Start here:

1. [Your protocol crate](protocol.md): the shared crate with your types and routes.
2. [Errors](errors.md): `error!`, and getting from your errors to protocol errors.
3. [Servers](server.md): routers, handlers, state, serving.

Then pick your client:

- [Rust](client-rust.md)
- [Go, Swift, Kotlin, Python (uniffi)](client-uniffi.md)
- [Browsers (wasm)](client-browser.md)

And the rest:

- [Dispatch](dispatch.md): the server calling the client.
- [Transports and runtimes](transports.md): TCP, TLS, websockets, tokio, async-io, writing your own.
- [Connections](connections.md): limits, timeouts, idle goaways, reconnects, what happens when stuff breaks.
- [Stability](stability.md): how route ids are made, what breaks compatibility, and the `unstable` feature.
- [The wire format](wire.md): every byte.

## The crates

| Crate                                               | What it is                                                                                             |
| --------------------------------------------------- | ------------------------------------------------------------------------------------------------------ |
| `transit-core`                                      | The macros, plus the traits and types they generate code against. Your protocol crate depends on this. |
| `transit-server`                                    | `Router` and `serve`.                                                                                  |
| `transit-client`                                    | `TransitClient`, the Rust client.                                                                      |
| `transit-ffi`                                       | The uniffi client: `connect`, `Transit`, logging.                                                      |
| `transit-wasm`                                      | The browser client.                                                                                    |
| `transit-tcp`, `transit-tls`, `transit-ws`          | Transports.                                                                                            |
| `transit-tokio`, `transit-async-io`                 | Runtimes.                                                                                              |
| `transit-transport`, `transit-rt`                   | The transport and runtime traits, if you're writing your own.                                          |
| `transit-peer`, `transit-macros`, `transit-reflect` | Internals. You shouldn't need to depend on these directly.                                             |

[^1]: This assumes you're using `panic = "unwind"`. With `panic = "abort"`, a panicking handler takes the whole server down, and `serve` warns you about it on startup.

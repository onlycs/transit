# Browsers

Browsers only speak websockets, so the server has to serve with `TransitWs` (see [transports](transports.md)):

```rust
use transit_ws::{TransitWs, WsListenOptions};
use tungstenite::protocol::WebSocketConfig; // tungstenite = "0.30"

transit_server::serve::<RtTokio, TransitWs<TransitTcp>, _>(
    (addr, WsListenOptions { path: "rpc".into(), config: WebSocketConfig::default() }),
    ServeOptions::default(),
    router,
)
.await?;
```

## Building

Build your protocol crate for wasm, without the `uniffi` feature (it'll yell at you otherwise):

```sh
wasm-pack build --target web
```

You get `pkg/my_proto.js` and its types in `pkg/my_proto.d.ts`. Go look, they're right there.

## Connecting and calling

```ts
import init, { Transit, route_get_user } from "./pkg/my_proto.js";

await init();
const transit = await Transit.connect("wss://example.com/rpc");

const res = await route_get_user(transit, 4n);
if ("Ok" in res) {
  console.log(res.Ok);
} else {
  console.error(res.Err.display());
}
```

- `Transit.connect` throws if it can't connect.
- Routes are `route_<name>(transit, request)`, or `route_<name>(transit)` with no request.
- Routes don't throw for errors. The promise resolves to `{ Ok: value }` or `{ Err: error }`. It only rejects if your request doesn't fit the route's request type.

`Err` is a `GetUserFfiError`, a class with:

- `display()`: the one-liner.
- `report()`: the whole chain of causes.
- `inner`, which says which kind of error it is:
  - `{ tag: "protocol", source: GetUserError }`: your error. It's tagged too: `{ tag: "not_found", source: { id: 4n } }`, or `{ tag: "internal_error", source: { message } }`.
  - `{ tag: "transit", source: { display, report } }`: everything else (connection closed, timed out, unknown route, ...).

```ts
const err = res.Err.inner;
if (err.tag === "protocol" && err.source.tag === "not_found") {
  console.log("no user", err.source.source.id);
}
```

## Types

- Records are plain objects. `Option` fields are optional.
- Enums (`#[oneof]`) are tagged objects. See [your protocol crate](protocol.md#enums-oneof).
- **64-bit integers are `bigint`s**: `u64`, `i64`, `usize`, `isize`, and bigger ones. Pass `4n`, not `4`. You get every bit, but you also can't `JSON.stringify` them without a replacer.
- Constants from `#[constvar]` are functions: `protocol_version()`.

## Being called back

For `dispatch! { Notify(Message) -> Result<(), NotifyError>; }`, you get `on_notify(transit, handler)`:

```ts
import { on_notify, route_subscribe } from "./pkg/my_proto.js";

const tx = await on_notify(transit, async (message) => {
  console.log("got", message);
  return { Ok: undefined };
});

await route_subscribe(transit, { topic: "news", notify: tx });
```

- The handler returns (or resolves to) `{ Ok: value }` or `{ Err: error }`.
- If it throws, rejects, or returns something of the wrong shape, the server gets an `InternalError`.
- `on_notify` resolves to the `NotifyTx`, which is `{ id: bigint }`. Send it to the server inside a request.
- `off_notify(transit, tx)` removes the handler.

When the connection closes, the server forgets every `NotifyTx` it was given. `transit.on_close(callback)` runs a callback every time that happens, so that's where to send them again. Sending one reconnects.

```ts
await transit.on_close(() => {
  route_subscribe(transit, { topic: "news", notify: tx });
});
```

More in [dispatch](dispatch.md).

## `wss://`

For `wss://`, put a reverse proxy in front, or serve with `TransitWs<TransitTls<TransitTcp>>` (TLS first, then the websocket on top of it).

`TransitTls<TransitWs<TransitTcp>>` compiles too, but it does TLS _inside_ the websocket, and no browser will talk to that. Actually, I _guess_ you could make that work if you tried hard enough.

## Things to know

- One connection per `Transit`, with the default [client options](client-rust.md#clientoptions) (60s timeout and so on).
- It reconnects lazily, the same as the Rust client.

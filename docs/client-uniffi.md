# Go, Swift, Kotlin and Python

These all go through [uniffi](https://mozilla.github.io/uniffi-rs/). Your protocol crate builds into a shared library, and uniffi generates a module for each language from it.

## Building the bindings

Add a `uniffi-bindgen` binary to your protocol crate:

```rust
// src/bin/uniffi-bindgen.rs
fn main() {
    uniffi::uniffi_bindgen_main()
}
```

```toml
# Cargo.toml
[[bin]]
name = "uniffi-bindgen"
required-features = ["uniffi"]
```

Then build with the `uniffi` feature and generate:

```sh
cargo build --release --features uniffi

# Kotlin, Swift, Python
cargo run --features uniffi --bin uniffi-bindgen -- generate \
    --library target/release/libmy_proto.so --language kotlin --out-dir bindings/kotlin

# Go, with uniffi-bindgen-go (its version has to match uniffi 0.31.0)
uniffi-bindgen-go --library target/release/libmy_proto.so --out-dir bindings/go
```

(`.dylib` on macOS, `.dll` on Windows.)

You get three modules:

- yours, with your types, routes and dispatches
- `transit`: `connect`, `Transit`, `TransitError`, `CloseHandler`, `begin_logging`
- `transit_core`: `InternalError`

## Connecting

```python
from my_proto import transit

t = await transit.connect(transit.ConnectOptions(address="127.0.0.1", port=8080, tls=None))
```

For TLS, pass `tls=transit.TlsOptions(server_name="example.com", ca=transit.RootCa.INTERNAL(), client=None)`.

- `RootCa.PEM(pem)` trusts only your own CA.
- `client=transit.ClientAuth(cert_chain=pem, key=pem)` turns on mTLS.

Everything is PEM. Building for Android or iOS? Use the `ring` crypto provider, it cross-compiles more easily. See [transports](transports.md#tls).

Bindings only do TCP and TCP+TLS. There's no websocket client here, and the client options are the defaults (60s timeout and so on). You want other stuff, make it yourself, it's not hard: see `ffi/transit-ffi`.

## Calling routes

For `route! { GetUser(u64) -> Result<User, GetUserError>; }` you get `route_get_user(client, request)`. It's `async` in Python and Swift, `suspend` in Kotlin, and a blocking call in Go.

It fails with `GetUserFfiError` (`GetUserFfiException` in Kotlin), which has two cases:

- `Protocol`: your error. Its `source` is a `GetUserError`.
- `Transit`: everything else (couldn't connect, timed out, unknown route, ...). Its `source` is a `TransitError`.

Every error has `display()` (the one-liner) and `report()` (the whole chain of causes).

```python
try:
    user = await my_proto.route_get_user(t, 4)
except my_proto.GetUserFfiError.Protocol as e:
    print("nope:", e.display())
except my_proto.GetUserFfiError.Transit as e:
    print("transit broke:", e.report())
```

```kotlin
try {
    val user = routeGetUser(t, 4u)
} catch (e: GetUserFfiException) {
    println(e.display())
}
```

```swift
do {
    let user = try await routeGetUser(client: t, request: 4)
} catch let e as GetUserFfiError {
    print(e.display())
}
```

```go
user, err := my_proto.RouteGetUser(t, 4)
if err != nil {
    fmt.Println(err)
}
```

## Being called back

For `dispatch! { Notify(Message) -> Result<(), NotifyError>; }`, implement `NotifyHandler`, and register it with `on_notify`. You get back a `NotifyTx` to send to the server.

```python
class OnNotify(my_proto.NotifyHandler):
    async def handle(self, request):
        print("got", request)

my_proto.uniffi_set_event_loop(asyncio.get_running_loop())  # once, before registering any
tx = await my_proto.on_notify(t, OnNotify())
await my_proto.route_subscribe(t, my_proto.Subscribe(topic="news", notify=tx))
```

```kotlin
class OnNotify : NotifyHandler {
    override suspend fun handle(request: Message) { /* ... */ }
}

val tx = onNotify(t, OnNotify())
```

```swift
final class OnNotify: NotifyHandler {
    func handle(request: Message) async throws { /* ... */ }
}

let tx = await onNotify(client: t, handler: OnNotify())
```

```go
type OnNotify struct{}

func (OnNotify) Handle(request my_proto.Message) error { return nil }

tx := my_proto.OnNotify(t, OnNotify{})
```

If your handler throws something that isn't the dispatch's error type, the server gets an `InternalError`.

`off_notify(t, tx)` removes the handler.

When the connection closes, the server forgets every `NotifyTx` it was given. `t.on_close(handler)` calls a `transit.CloseHandler` every time that happens, so that's where to send them again. Sending one reconnects. It's called from transit's executor thread, so hand the work to your own loop:

```python
class OnClose(transit.CloseHandler):
    def closed(self):
        asyncio.run_coroutine_threadsafe(resubscribe(), loop)

await t.on_close(OnClose())
```

The whole flow, server side included, is in [dispatch](dispatch.md).

## Things to know

- **No runtime needed.** You don't need a Rust runtime on your side. The bindings bring their own executor thread.
- **Python's event loop:**
  - Dispatch handlers run on your asyncio loop, and they're called from that executor thread, so the bindings have to be told which loop. That's `uniffi_set_event_loop`. Without it, every call fails with "no running event loop".
  - The generated Python modules import each other relatively, so put them (and the `.so`) in one package.
- **Logs:**
  - Call `transit.begin_logging(transit.LogLevel.DEBUG)` (or whichever level) to see transit's logs. They go to stdout.
  - You want them somewhere else? Bring your own `tracing_subscriber` in a Rust wrapper crate.

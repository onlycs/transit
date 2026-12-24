# Your protocol crate

Everything both sides need to agree on lives in one Rust library: your types, your errors, your routes. The server depends on it, the Rust client depends on it, and the bindings for every other language get generated from it.

## 1. Make a new rust library

```sh
cargo new --lib my-proto
```

## 2. Dependencies and features

```toml
[package]
name = "my-proto"
version = "0.1.0"
edition = "2024"

[lib]
# rlib for Rust, cdylib for uniffi and wasm, staticlib for iOS
crate-type = ["rlib", "cdylib", "staticlib"]

[features]
default = []
uniffi = ["dep:uniffi", "dep:transit-ffi", "dep:async-trait", "transit-core/uniffi"]
nightly = ["transit-core/nightly"]
unstable = ["transit-core/unstable"]

[dependencies]
transit-core = { git = "https://codeberg.org/tendulkar/transit" }

[target.'cfg(not(target_family = "wasm"))'.dependencies]
transit-ffi = { git = "https://codeberg.org/tendulkar/transit", optional = true }
uniffi = { version = "=0.31.0", optional = true, features = ["cli"] }
async-trait = { version = "0.1", optional = true }

[target.'cfg(target_family = "wasm")'.dependencies]
transit-core = { git = "https://codeberg.org/tendulkar/transit", features = ["wasm"] }
transit-wasm = { git = "https://codeberg.org/tendulkar/transit" }
tsify = { version = "0.5.8", default-features = false, features = ["js"] }
wasm-bindgen = "0.2"
```

`uniffi`, `async-trait`, `tsify` and `wasm-bindgen` are the only crates the macros can't hide from you, because their own generated code names them directly. Everything else (`bitcode`, `serde`, `snafu`, ...) the macros reach through `transit-core`. You don't need them, unless you use them yourself.

`tsify` needs `features = ["js"]`, not its default `json`: 64-bit integers go to the browser as `bigint`s, and that's a `js` thing.

The features:

- `uniffi`: generate bindings for Go, Swift, Kotlin and Python. See [the uniffi client](client-uniffi.md).
- `nightly`: nicer error backtraces (`error_generic_member_access`). Nobody else can tell whether you turned it on.
- `unstable`: hash types with the compiler's own reflection instead of a derive. Client and server **both** have to agree on this one. See [stability](stability.md).

## 3. A little bit of this in your `lib.rs`

```rust
use transit_core::{constvar, dispatch, error, oneof, record, route};

#[cfg(all(target_family = "wasm", feature = "uniffi"))]
compile_error!("`wasm32` is not compatible with `uniffi`");

#[cfg(feature = "uniffi")]
uniffi::setup_scaffolding!();
```

## 4. It's schemas time

### Structs: `#[record]`

```rust
#[record]
pub struct User {
    pub id: u64,
    pub name: String,
    pub email: Option<String>,
}
```

Named fields only. `Option` fields become optional (`email?: string`) in TypeScript, and both a missing field and `undefined` mean `None`.

`#[record(no_debug)]` skips the `Debug` derive, for when you want to write your own (passwords, say).

### Enums: `#[oneof]`

```rust
#[oneof]
pub enum Shape {
    Dot,
    Label(String),
    Circle { radius: f64 },
}
```

Unit, tuple and struct variants all work. In JS these are tagged objects with `snake_case` tags:

- If any variant is a tuple, everything is `{ tag, value }`: `{ tag: "dot" }`, `{ tag: "label", value: "hi" }`, `{ tag: "circle", value: { radius: 1 } }`.
- Otherwise the fields sit next to the tag: `{ tag: "circle", radius: 1 }`.

`#[oneof(no_debug)]` works here too.

### What can go in them

Primitives, `String`, `Vec<T>`, `Option<T>`, other `#[record]`s and `#[oneof]`s, errors from `error!`, and the `NameTx` types `dispatch!` makes. Each type needs to:

- go over the wire (bitcode),
- get hashed into the route id (see [stability](stability.md)),
- exist in uniffi and TypeScript.

The macros set all of that up for their own types. A type from another crate (a `Uuid`, a `DateTime`) doesn't have it, so wrap it in your own `#[record]`, or send it as a string or bytes.

64-bit integers (`u64`, `i64`, `usize`, `isize`) and bigger are `bigint`s in the browser, so you don't lose any bits.

### Errors: `error!`

```rust
error! {
    NotFound("no user {id}") { id: u64 };
    Denied("denied");

    GetUserError = NotFound | Denied;
}
```

Small errors (shards) and errors made out of them. A route's error has to be one of the composed ones, because those get an `InternalError` variant for free. [Errors](errors.md) has the whole story.

### Routes: `route!`

Client → server calls.

```rust
route! {
    GetUser(u64) -> Result<User, GetUserError>;
    Ping() -> Result<(), PingError>;
}
```

`Name(Request) -> Result<T, E>`, or `Name()` when there's nothing to send. The response is always a `Result`, and `E` is an error from `error!`.

Each one makes a marker type, `GetUser`, that you name everywhere:

- the server: `.route::<GetUser, _>(handler)`
- the Rust client: `client.route::<GetUser>(req)`
- the bindings: `route_get_user(transit, req)`

### Dispatches: `dispatch!`

Server → client calls. Same syntax, plus a way to make a route work both ways:

```rust
dispatch! {
    Notify(Message) -> Result<(), NotifyError>;     // a new one
    use Ping;                                        // a route! earlier in this module (or a parent)
    use GetUser(u64) -> Result<User, GetUserError>; // a route! anywhere else: restate it
}
```

`use Name;` only works when the `route!` comes before it in the same module or a parent module. That's `macro_rules!` scoping, sorry. Anywhere else, restate the types. A route can only be made dispatchable once.

Each dispatch also gets a `NotifyTx`: a small `Copy` handle the client hands to the server, so the server can call it back later. You can put `NotifyTx` in your records:

```rust
#[record]
pub struct Subscribe {
    pub topic: String,
    pub notify: NotifyTx,
}
```

How the two ends use it is in [dispatch](dispatch.md).

### Constants: `#[constvar]`

```rust
#[constvar]
pub const PROTOCOL_VERSION: u32 = 3;

#[constvar]
pub const SERVER_NAME: &str = "transit";
```

Your Rust code uses the `const` like normal. The bindings get a function with the same name in snake case: `protocol_version()`, `server_name()`. A `&str` comes out as a `String`.

`#[constvar(f as T)]` exports `f(CONST)` as a `T` instead, for constants whose type the bindings can't handle:

```rust
fn secs(d: Duration) -> u64 {
    d.as_secs()
}

#[constvar(secs as u64)]
pub const TIMEOUT: Duration = Duration::from_secs(30); // bindings get `timeout() -> u64`
```

## 5. Ship it

- Rust: the server and the Rust client add your crate as a dependency. That's it.
- Everything else: see [uniffi](client-uniffi.md) and [browsers](client-browser.md) for building bindings.

Pin a `Cargo.lock` in your protocol crate. Route ids are hashes of your types, so you want every build to see exactly the same types. More on this in [stability](stability.md).

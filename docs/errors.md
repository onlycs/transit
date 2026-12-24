# Errors

Errors are a little overengineered. Here's the whole thing.

## Shards and composed errors

```rust
error! {
    NotFound("no user {id}") { id: u64 };
    Denied("denied");
    RateLimited("slow down, try again in {secs}s") { secs: u32 };

    GetUserError = NotFound | Denied;
    UpdateUserError = NotFound | Denied | RateLimited;
}
```

A **shard** is one thing that went wrong: `Name("display format") { fields }`. The fields are optional, and the format string can use them. Shards are plain structs, so you can define them in one place and use them in as many composed errors as you want, across modules.

A **composed error** is an enum of shards: `Name = A | B | C`. Each one also gets an `InternalError` variant you don't have to write. That's where panics, decode failures, and anything you don't want to tell the client about end up.

A route's error type has to be a composed error. A bare shard won't do, because transit needs somewhere to put an `InternalError`.

Both kinds implement `std::error::Error` and `Display`, so they work anywhere a normal error does.

## You'll want `snafu`

Most of the helpers below are `snafu` context selectors, so add it to whatever crate writes handlers:

```toml
snafu = "0.9"
```

and `use snafu::prelude::*;` for `.context()`, `ensure!` and friends.

## 0. Bailing

```rust
return Err(Denied.into());
return Err(NotFound { id }.into());
```

Shards work as their own `snafu` context selectors, so `ensure!` works too:

```rust
ensure!(user.is_admin, Denied);
```

## 1. Converting between protocol errors

Every composed error gets a `NameCast` selector. It converts into any other composed error that has all of its shards:

```rust
fn update(...) -> Result<T, UpdateUserError> {
    let res: Result<T, GetUserError> = get(...);
    let res: T = res.context(GetUserErrorCast::<UpdateUserError>)?;
}
```

`GetUserError` is `NotFound | Denied`, and `UpdateUserError` has both of those, so this compiles. If it were missing one, it wouldn't.

There's also `.cast()` if you have the error itself:

```rust
let err: UpdateUserError = get_user_error.cast();
```

## 2. Converting a non-protocol error into a protocol error

`TransitErrorContext!()`:

```rust
fn my_func(...) -> Result<T, GetUserError> {
    let res: Result<T, sqlx::Error> = ...;
    let res: T = res.context(TransitErrorContext!(NotFound { id }))?;
}
```

The client sees `NotFound`. Your logs get a `warn!()` with the full report of the original error, and where it happened.

If the error isn't a `std::error::Error`, use `via(display)`:

```rust
res.context(TransitErrorContext!(via(display), NotFound { id }))?;
```

## 3. Converting a non-protocol error into an internal error

### 3.1. `InternalSnafu`

```rust
fn my_func(...) -> Result<T, GetUserError> {
    let res: Result<T, sqlx::Error> = ...;
    let res: T = res.context(InternalSnafu)?;
}
```

The error's `Display` becomes the message the client sees. That can leak things you'd rather it didn't. Don't do this unless you're lazier than me.

### 3.2. `InternalErrorContext!()`

```rust
let res: T = res.context(InternalErrorContext!("couldn't load user {}", id))?;
```

You pick the message. Like `TransitErrorContext!`, it logs a `warn!()` with the whole original error, and takes `via(display)` for errors that aren't `std::error::Error`.

### 3.3. But I don't have a `Result`

Use `InternalError!()`, the macro:

```rust
InternalError!(ctx(none), "my message with formatting {}", 6);               // no source error
InternalError!(ctx(display my_source), "my message, more formatting {}", 7); // logs the source's Display
InternalError!(ctx(my_source_error), "even more formatting {}", 9);           // logs the full std::error::Error report
```

These name `tracing` and `snafu` directly, so the crate using them needs both as dependencies.

### 3.4. `snafu::whatever!()`

For the lazy among you, composed errors work with `whatever!`, which turns into an `InternalError` (yay!):

```rust
fn my_func(x: u32) -> Result<T, GetUserError> {
    if x < 5 {
        snafu::whatever!("oh no something bad!!");
    }

    snafu::ensure_whatever!(x > 3, "something very bad!!");
}
```

## What the other side sees

- **Rust clients** get the error type itself, inside the route's `Result`. That's the inner `?` in `client.route::<R>(req).await??`.
- **uniffi** turns composed errors into exceptions (`GetUserException` in Kotlin, `GetUserError` everywhere else), with one case per shard plus `InternalError`. Every error has `display()` and `report()`. See [uniffi](client-uniffi.md).
- **The browser** gets tagged objects, `{ tag: "not_found", source: { id: 4 } }`, or `{ tag: "internal_error", source: { message } }`. See [browsers](client-browser.md).

## Where internal errors come from

You don't only get `InternalError`s when you return one. Transit makes them when:

- your handler panics (with `panic = "unwind"`): `"server panicked while responding"`
- the request didn't decode into the route's request type
- your response was bigger than the server's `max_frame_len`: `"response too large"`
- the server already had `max_in_flight` requests running on that connection: `"too many requests in flight"`
- a dispatch handler in uniffi or the browser threw something that isn't the dispatch's error type

Transport problems (couldn't connect, timed out, connection closed, unknown route) aren't protocol errors at all. They come back separately: the outer `?` in Rust, `Transit` errors everywhere else. See [connections](connections.md).

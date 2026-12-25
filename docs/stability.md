# Stability

## Route ids

Every route has a 64-bit id, worked out at compile time:

```text
xxh3(route name, hash(request type), hash(response type))
```

The response type is the whole `Result<T, E>`, so the error is in there too. Type hashes go all the way down: a struct's hash covers its fields, their types, and their fields, and so on.

A request carries its route id, and the server looks it up. If the client's types are different from the server's in any way, the ids don't match, and the client gets "unknown route". Not a decode error, not garbage: you find out right away which route is out of date.

Dispatches don't get this. The server reaches a handler by the id inside its `NotifyTx`, which the client picks, so nothing checks that their types match. A client handler that can't decode a dispatch answers with an `InternalError`. If you change a dispatch's types, give it a new name, the same as a route.

### What changes an id

- Renaming the route.
- Adding, removing, renaming or reordering a field or variant, anywhere in the request or response.
- Changing a field's type.
- Adding or removing a shard in a route's error.
- Renaming a type (with the default `stable` hashing; `unstable` ignores type names).

Basically: if the bytes would mean something different, the id changes. There's no "compatible change". Every change is a new route, as far as an old client can tell.

### Changing a route without breaking old clients

Keep the **old** route's name and types exactly as they were, and give the new one a new name. Serve both until the old clients are gone:

```rust
route! {
    GetUser(u64) -> Result<User, GetUserError>;      // what old clients call. Don't touch it.
    GetUserV2(u64) -> Result<UserV2, GetUserError>;  // the new one
}
```

### Pin your `Cargo.lock`

The hash of a type from another crate is whatever that crate's version of it looks like. A dependency update that changes a type you send changes your route ids. Pin a `Cargo.lock` in your protocol crate. As long as the types stay the same, the ids stay the same across machines and compiler versions.

## The `unstable` feature

There are two ways transit can hash a type:

- **`stable`** (the default): a derive, from [type-signature](https://docs.rs/type-signature). Works on stable Rust. The macros add it to every type they make, so you never write it. But it can only hash types that implement it, which is why foreign types need wrapping.
- **`unstable`**: the compiler's own compile-time reflection (`type_info`), which can hash any type. Needs nightly.

The two give different hashes for the same type, so a client and a server have to pick the same one. Every message says which one its sender used, so a mismatch fails as "stability mismatch" instead of looking like an unknown route. Still: build both ends the same way.

`unstable` is not the same as `nightly`. `nightly` only turns on `error_generic_member_access` for nicer error backtraces, and the other end can't tell either way. `unstable` changes route ids.

And when I say unstable, I mean it's _really_ unstable. Just look at this:

```rust
#![cfg_attr(
    feature = "unstable",
    feature(
        type_info,
        const_cmp,
        const_trait_impl,
        const_index,
        rustc_attrs,
        f16,
        f128
    ),
    allow(internal_features)
)]
```

Now _that's_ a lot of feature flags. _And_ `rustc_attrs` is in there too. Whenever the Rust language developers (finally) finish this new fantastic const system,[^1] we're switching over.

[^1]: const/consteval is my single favorite feature of Rust, and it's beyond cool that we're getting something as good as, if not better than, Zig's `comptime` in the coming years.

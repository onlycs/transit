# transit

RPC for Rust, where your types are the schema.

In a shared schema crate:

```rust
use transit_core::{error, record, route};

#[record]
pub struct User {
    pub id: u64,
    pub name: String,
}

error! {
    NotFound("no user {id}") { id: u64 };
    GetUserError = NotFound;
}

route! {
    GetUser(u64) -> Result<User, GetUserError>;
}
```

For the server:

```rust
async fn get_user(_cx: TransitCx<()>, id: u64) -> Result<User, GetUserError> {
    match id {
        4 => Ok(User { id, name: "me".into() }),
        _ => Err(NotFound { id }.into()),
    }
}

let router = Router::new(Arc::new(())).route::<GetUser, _>(get_user).build();

transit_server::serve::<RtTokio, TransitTcp, _>(
    "127.0.0.1:23849".parse()?,
    ServeOptions::default(),
    router,
)
.await?;
```

For the client:

```rust
let client = TransitClient::<RtTokio, TransitTcp>::connect(
    "127.0.0.1:23849".into(),
    ClientOptions::default(),
)
.await?;

let user = client.route::<GetUser>(4).await??;
```

## Why

- **Out-of-date clients fail.** A route's id is a hash of its name and request/response types. If you change something on one side and forget the other, the client gets an "unknown route."
- **Low overhead.** There are an additional 20 bytes per request and 12 bytes per response. Larger messages get compressed by default.
- **The server can call the client back** over the same connection
- **Other languages and the web** work as well, through `uniffi` and `wasm_bindgen` respectively.
- **Transport and async runtime agnostic.** TCP, TLS/mTLS, and websockets are included along with `tokio` and `async-io`/`async-executor` on the async runtime front, but you can very easily implement your own.
- You can expect a non-zero amount of maintenance, especially since [I'm using this in production](https://codeberg.org/tendulkar/angad-idp) and I'm unlikely to ever write a REST API for any of my future projects now that this exists.

## Why not

- **There is no schema evolution.** Any change to a route makes it a new route, which is by design.
- The standard "it's pre-1.0," "I'm just one dude in college," etc.

## Documentation

See [the wiki](https://codeberg.org/tendulkar/transit/wiki)

## AI Usage

I am using Claude to write the proc-macros, the documentation, and the tests. I read through the documentation to make sure they are clear enough. Everything else is either hand-written by a real human (me!) or such a tiny QoL improvement that the OG GitHub Copilot probably could have done it.

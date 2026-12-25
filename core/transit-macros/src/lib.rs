//! Macros for defining transit protocols. Use them through `transit-core`.
//!
//! Each one emits the Rust types plus, behind `cfg`s evaluated in the protocol
//! crate, uniffi bindings (`feature = "uniffi"`) and browser bindings
//! (`target_family = "wasm"`).

mod constvar;
mod derives;
mod dispatch;
mod errors;
mod paths;
mod routable;
mod route;
mod types;
mod uniffi;
mod wasm;

use proc_macro::TokenStream;

fn expand(result: syn::Result<proc_macro2::TokenStream>) -> TokenStream {
    result.unwrap_or_else(syn::Error::into_compile_error).into()
}

/// A struct that can go over the wire.
///
/// Fields have to be named. In TypeScript, `Option` fields are optional, and a
/// missing field and `undefined` both mean `None`. `#[record(no_debug)]` skips
/// deriving `Debug`.
///
/// # Example
///
/// ```ignore
/// #[record]
/// pub struct User {
///     pub id: u64,
///     pub name: String,
///     pub email: Option<String>,
/// }
/// ```
#[proc_macro_attribute]
pub fn record(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand(types::record(attr.into(), item.into()))
}

/// An enum that can go over the wire.
///
/// In JavaScript, each variant is an object with a `snake_case` `tag`. If any
/// variant is a tuple, the data goes under `value`; otherwise the fields sit
/// next to the tag. `#[oneof(no_debug)]` skips deriving `Debug`.
///
/// # Example
///
/// ```ignore
/// #[oneof]
/// pub enum Shape {
///     Dot,                    // { tag: "dot" }
///     Circle { radius: f64 }, // { tag: "circle", radius: 1 }
/// }
/// ```
#[proc_macro_attribute]
pub fn oneof(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand(types::oneof(attr.into(), item.into()))
}

/// One error case, with the message it displays:
/// `#[error_shard("no user {id}")] struct NotFound { id: u64 }`. Usually
/// written through [`error!`] instead.
#[proc_macro_attribute]
pub fn error_shard(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand(errors::error_shard(attr.into(), item.into()))
}

/// Defines error cases (shards), and the errors routes return, made out of
/// them.
///
/// Each composed error gets an `InternalError` variant, and `From` impls for
/// its shards and for `InternalError`. A route's error has to be a composed
/// one.
///
/// # Example
///
/// ```ignore
/// error! {
///     NotFound("no user {id}") { id: u64 };
///     Denied("denied");
///
///     GetUserError = NotFound | Denied;
/// }
/// ```
#[proc_macro]
pub fn error(input: TokenStream) -> TokenStream {
    expand(errors::error(input.into()))
}

/// Defines calls from the client to the server.
///
/// Each one makes a type named after it, which the server, the client and the
/// bindings all use to refer to it. The response is a `Result` whose error
/// comes from [`error!`]. A route with nothing to send is written `Name()`.
///
/// # Example
///
/// ```ignore
/// route! {
///     GetUser(u64) -> Result<User, GetUserError>;
///     Ping() -> Result<(), PingError>;
/// }
/// ```
#[proc_macro]
pub fn route(input: TokenStream) -> TokenStream {
    expand(route::route(input.into()))
}

/// Defines calls from the server to the client.
///
/// Written like [`route!`]. Each dispatch also gets a `NameTx`, the handle a
/// client sends to the server so the server can reach its handler.
///
/// `use Name;` makes a route defined earlier in this module, or a parent,
/// dispatchable too. For a route anywhere else, restate its types:
/// `use Name(Request) -> Result<T, E>;`.
///
/// # Example
///
/// ```ignore
/// dispatch! {
///     Notify(Event) -> Result<(), NotifyError>;
///     use Ping;
/// }
/// ```
#[proc_macro]
pub fn dispatch(input: TokenStream) -> TokenStream {
    expand(dispatch::dispatch(input.into()))
}

/// A constant the bindings can read, through a function named after it in
/// snake case. A `&str` comes out as a `String`.
///
/// `#[constvar(secs as u64)]` exports `secs(CONST)` as a `u64` instead, for
/// constants the bindings can't represent.
#[proc_macro_attribute]
pub fn constvar(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand(constvar::constvar(attr.into(), item.into()))
}

/// Internal to transit: an error enum whose variants all get an implicit
/// `location` field.
#[proc_macro_attribute]
pub fn core_error(_attr: TokenStream, item: TokenStream) -> TokenStream {
    expand(errors::core_error(item.into()))
}

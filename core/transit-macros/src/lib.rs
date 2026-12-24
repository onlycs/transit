//! Macros for defining transit protocols. Each one emits the Rust types plus,
//! behind `cfg`s evaluated in the protocol crate, uniffi bindings
//! (`feature = "uniffi"`) and browser bindings (`target_family = "wasm"`).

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

/// A struct with named fields that can go over the wire.
/// `#[record(no_debug)]` skips `Debug`.
#[proc_macro_attribute]
pub fn record(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand(types::record(attr.into(), item.into()))
}

/// An enum that can go over the wire. `#[oneof(no_debug)]` skips `Debug`.
#[proc_macro_attribute]
pub fn oneof(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand(types::oneof(attr.into(), item.into()))
}

/// One error case: `#[error_shard("format {field}")] struct Name { field: T }`.
/// Usually written through `error!`.
#[proc_macro_attribute]
pub fn error_shard(attr: TokenStream, item: TokenStream) -> TokenStream {
    expand(errors::error_shard(attr.into(), item.into()))
}

/// Error shards and the errors made of them:
///
/// ```ignore
/// error! {
///     NotFound("no user {id}") { id: u64 };
///     Denied("denied");
///     GetUserError = NotFound | Denied;
/// }
/// ```
#[proc_macro]
pub fn error(input: TokenStream) -> TokenStream {
    expand(errors::error(input.into()))
}

/// Client → server calls: `route! { GetUser(UserId) -> Result<User, GetUserError>; }`.
#[proc_macro]
pub fn route(input: TokenStream) -> TokenStream {
    expand(route::route(input.into()))
}

/// Server → client calls. Same syntax as `route!`, plus `use Name;` (or
/// `use Name(Req) -> Result<T, E>;` from another module) to make an existing
/// route dispatchable too.
#[proc_macro]
pub fn dispatch(input: TokenStream) -> TokenStream {
    expand(dispatch::dispatch(input.into()))
}

/// A `const` that bindings can read through a function of the same name in
/// snake case. `#[constvar(f as T)]` exports `f(CONST)` instead.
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

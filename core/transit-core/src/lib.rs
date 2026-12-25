#![cfg_attr(feature = "nightly", feature(error_generic_member_access))]

//! A collection of core types, traits, and macros for [transit], a typed RPC
//! framework. See the [protocol guide] for more information.
//!
//! [transit]: https://codeberg.org/tendulkar/transit
//! [protocol guide]: https://codeberg.org/tendulkar/transit/src/branch/main/docs/protocol.md

extern crate self as transit_core;

mod dispatch;
/// Plumbing for the error macros.
pub mod error;
/// The wire format. See [the spec](https://codeberg.org/tendulkar/transit/src/branch/main/docs/wire.md).
pub mod frame;
/// The traits routes and dispatches implement.
pub mod route;

pub use error::private::{InternalError, InternalErrorCtx::InternalSnafu};
pub use route::{Dispatch, Routable, Route};
pub use transit_macros::{constvar, dispatch, error, error_shard, oneof, record, route};

#[doc(hidden)]
pub mod __private {
    pub use bitcode;
    #[cfg(feature = "wasm")]
    pub use serde;
    pub use snafu;
    #[cfg(feature = "stable")]
    pub use type_signature;

    pub use crate::dispatch::DispatchTx;
}

#[cfg(all(
    target_family = "wasm",
    not(feature = "wasm"),
    not(feature = "futures-not-send")
))]
compile_error!("on wasm, enable `wasm` (JS host) and/or `futures-not-send`");

// Nothing here calls transit-rt: it's a dependency so `futures-not-send` can
// turn on transit-rt/futures-not-send, which is what the client and peer use.
use transit_rt as _;

#[cfg(feature = "uniffi")]
uniffi::setup_scaffolding!("transit_core");

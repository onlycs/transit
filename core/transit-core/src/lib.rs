#![cfg_attr(feature = "nightly", feature(error_generic_member_access))]

extern crate self as transit_core;

mod dispatch;
pub mod error;
pub mod frame;
pub mod route;

pub use error::private::{InternalError, InternalErrorCtx::InternalSnafu};
pub use route::{Dispatch, Routable, Route};
pub use transit_macros::{constvar, dispatch, error, error_shard, oneof, record, route};

#[doc(hidden)]
pub mod __private {
    pub use crate::dispatch::DispatchTx;
    pub use bitcode;
    #[cfg(feature = "wasm")]
    pub use serde;
    pub use snafu;
    #[cfg(feature = "stable")]
    pub use type_signature;
}

#[cfg(all(
    target_family = "wasm",
    not(feature = "wasm"),
    not(feature = "futures-not-send")
))]
compile_error!("on wasm, enable `wasm` (JS host) and/or `futures-not-send`");

#[cfg(feature = "uniffi")]
uniffi::setup_scaffolding!("transit_core");

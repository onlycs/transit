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

//! Type hashing for [transit]'s route IDs, so a client and server only agree
//! on a route when their types match. See [stability].
//!
//! [transit]: https://codeberg.org/tendulkar/transit
//! [stability]: https://codeberg.org/tendulkar/transit/src/branch/main/docs/stability.md

#[cfg(not(any(feature = "stable", feature = "unstable")))]
compile_error!("Must enable either (default) `stable` or `unstable`");

use crate::common::Hasher;

/// A type with a stable hash of its shape.
pub trait TypeHash {
    /// The hash.
    const HASH: u64;
}

mod common;
#[cfg_attr(feature = "unstable", path = "unstable.rs")]
#[cfg_attr(all(feature = "stable", not(feature = "unstable")), path = "stable.rs")]
mod imp;

/// The route ID for a name and its request and response types.
pub const fn route_id<Q: TypeHash, P: TypeHash>(name: &str) -> u64 {
    let mut h = Hasher::new(0);
    h.next(name.as_bytes());
    h.next(&Q::HASH.to_le_bytes());
    h.next(&P::HASH.to_le_bytes());

    h.finish()
}

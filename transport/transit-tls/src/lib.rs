#![cfg_attr(feature = "nightly", feature(error_generic_member_access))]

//! TLS for [transit], on top of another transport, using rustls.
//!
//! It uses the process-wide rustls crypto provider if one is installed,
//! otherwise aws-lc (the default feature) or ring.
//!
//! [transit]: https://codeberg.org/tendulkar/transit

use std::sync::Arc;

use rustls::crypto::CryptoProvider;

/// Connecting over TLS.
pub mod client;
/// Accepting TLS connections.
pub mod server;

/// TLS on top of another transport, like `TransitTls<TransitTcp>`.
pub struct TransitTls<I>(std::marker::PhantomData<fn(I)>);

#[cfg(not(any(feature = "aws-lc", feature = "ring")))]
compile_error!("transit-tls needs a crypto provider: enable `aws-lc` (default) or `ring`");

/// The process-wide default if one is installed, otherwise whichever provider
/// feature is on (aws-lc if both).
fn provider() -> Arc<CryptoProvider> {
    if let Some(provider) = CryptoProvider::get_default() {
        return Arc::clone(provider);
    }

    #[cfg(feature = "aws-lc")]
    return Arc::new(rustls::crypto::aws_lc_rs::default_provider());

    #[cfg(all(feature = "ring", not(feature = "aws-lc")))]
    return Arc::new(rustls::crypto::ring::default_provider());
}

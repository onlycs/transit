#![cfg_attr(feature = "nightly", feature(error_generic_member_access))]

pub struct TransitTls<I>(std::marker::PhantomData<fn(I)>);

pub mod client;
pub mod server;

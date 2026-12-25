//! TCP transport for [transit].
//!
//! [transit]: https://codeberg.org/tendulkar/transit

/// Plain TCP. Clients connect to a `host:port` string, and servers listen on a
/// [`SocketAddr`](std::net::SocketAddr).
pub struct TransitTcp;

/// The client side.
pub mod client;
/// The server side.
pub mod server;

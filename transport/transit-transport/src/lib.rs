//! The traits a transport implements to carry [transit].
//!
//! Implemented by `transit-tcp`, `transit-tls`, and `transit-ws` plus
//! `transit-wasm`'s browser websocket client.
//!
//! [transit]: https://codeberg.org/tendulkar/transit

use std::fmt::Debug;

use futures::{AsyncRead, AsyncWrite};
use transit_rt::{Runtime, send::ArchSend};

/// A way for a client to connect to a server.
pub trait ClientTransport: 'static {
    /// The connection, as a byte stream.
    type IO: AsyncWrite + AsyncRead + Unpin + ArchSend + 'static;

    /// Where and how to connect. Cloned for every reconnect.
    type ConnectOptions: Clone;
    /// Why connecting failed.
    type ConnectError: snafu::AsErrorSource + Debug;

    /// Opens a connection.
    fn connect<Rt: Runtime>(
        opts: Self::ConnectOptions,
    ) -> impl Future<Output = Result<Self::IO, Self::ConnectError>> + ArchSend;
}

/// A way for a server to accept connections.
pub trait ServerTransport: 'static {
    /// An accepted connection, as a byte stream.
    type IO: AsyncRead + AsyncWrite + Unpin + ArchSend + 'static;
    /// Why listening, accepting or a handshake failed.
    type Error: snafu::AsErrorSource + std::error::Error + Debug + 'static;

    /// An accepted connection that hasn't been through
    /// [`handshake`](Self::handshake) yet.
    type Pending: ArchSend;
    /// What [`listen`](Self::listen) returns, for [`accept`](Self::accept) to
    /// accept from.
    type Listener;
    /// Where and how to listen.
    type ListenOptions;

    /// Starts listening.
    fn listen<Rt: Runtime>(
        opts: Self::ListenOptions,
    ) -> impl Future<Output = Result<Self::Listener, Self::Error>> + ArchSend;

    /// Waits for the next connection.
    ///
    /// The server accepts one connection at a time, so keep this quick and do
    /// anything slow in [`handshake`](Self::handshake).
    fn accept<Rt: Runtime>(
        listener: &mut Self::Listener,
    ) -> impl Future<Output = Result<Self::Pending, Self::Error>> + ArchSend;

    /// Finishes setting up an accepted connection. Runs on the connection's own
    /// task.
    fn handshake<Rt: Runtime>(
        pending: Self::Pending,
    ) -> impl Future<Output = Result<Self::IO, Self::Error>> + ArchSend;
}

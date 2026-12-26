//! An in-memory transport. Each connection is a pair of pipes, and connecting
//! hands the server's end to the listener over a channel.

use std::{
    io,
    pin::Pin,
    task::{Context, Poll},
};

use futures::{AsyncRead, AsyncWrite};
use transit_rt::{Runtime, send::ArchSend};
use transit_transport::{ClientTransport, ServerTransport};

/// Bytes a pipe holds before writes wait for the other side to read.
const PIPE_CAPACITY: usize = 64 * 1024;

/// The in-memory transport.
pub struct Mem;

/// Where clients connect: the sending half of a [`network`].
#[derive(Clone)]
pub struct MemNet(async_channel::Sender<MemStream>);

/// Where the server accepts: the receiving half of a [`network`].
pub struct MemListener(async_channel::Receiver<MemStream>);

/// A new network, with no connections yet.
pub fn network() -> (MemNet, MemListener) {
    let (tx, rx) = async_channel::unbounded();
    (MemNet(tx), MemListener(rx))
}

/// One end of a connection.
pub struct MemStream {
    read: piper::Reader,
    write: piper::Writer,
}

fn connection() -> (MemStream, MemStream) {
    let (client_read, server_write) = piper::pipe(PIPE_CAPACITY);
    let (server_read, client_write) = piper::pipe(PIPE_CAPACITY);

    (
        MemStream {
            read: client_read,
            write: client_write,
        },
        MemStream {
            read: server_read,
            write: server_write,
        },
    )
}

impl AsyncRead for MemStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.read).poll_read(cx, buf)
    }
}

impl AsyncWrite for MemStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.write).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.write).poll_flush(cx)
    }

    fn poll_close(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.write).poll_close(cx)
    }
}

impl ClientTransport for Mem {
    type ConnectError = io::Error;
    type ConnectOptions = MemNet;
    type IO = MemStream;

    #[allow(clippy::manual_async_fn)]
    fn connect<Rt: Runtime>(
        net: Self::ConnectOptions,
    ) -> impl Future<Output = Result<Self::IO, Self::ConnectError>> + ArchSend {
        async move {
            let (client, server) = connection();

            net.0
                .send(server)
                .await
                .map_err(|_| io::Error::from(io::ErrorKind::ConnectionRefused))?;

            Ok(client)
        }
    }
}

impl ServerTransport for Mem {
    type Error = io::Error;
    type IO = MemStream;
    type ListenOptions = MemListener;
    type Listener = MemListener;
    type Pending = MemStream;

    #[allow(clippy::manual_async_fn)]
    fn listen<Rt: Runtime>(
        listener: Self::ListenOptions,
    ) -> impl Future<Output = Result<Self::Listener, Self::Error>> + ArchSend {
        async move { Ok(listener) }
    }

    #[allow(clippy::manual_async_fn)]
    fn accept<Rt: Runtime>(
        listener: &mut Self::Listener,
    ) -> impl Future<Output = Result<Self::Pending, Self::Error>> + ArchSend {
        async move {
            listener
                .0
                .recv()
                .await
                .map_err(|_| io::Error::from(io::ErrorKind::ConnectionAborted))
        }
    }

    #[allow(clippy::manual_async_fn)]
    fn handshake<Rt: Runtime>(
        pending: Self::Pending,
    ) -> impl Future<Output = Result<Self::IO, Self::Error>> + ArchSend {
        async move { Ok(pending) }
    }
}

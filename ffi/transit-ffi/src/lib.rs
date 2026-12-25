#![cfg_attr(feature = "nightly", feature(error_generic_member_access))]

//! uniffi bindings for [transit] clients.
//!
//! A protocol crate with its `uniffi` feature should depend on this crate and
//! export [`connect`] along with a function for each route and
//! dispatche. See the [uniffi guide].
//!
//! [transit]: https://codeberg.org/tendulkar/transit
//! [uniffi guide]: https://codeberg.org/tendulkar/transit/src/branch/main/docs/client-uniffi.md

use std::{self, fmt, sync::Arc};

use snafu::Snafu;
use transit_async_io::RtAsyncIo;
use transit_client::{ClientOptions, TransitClient};
use transit_core::{Dispatch, Route};
use transit_tcp::TransitTcp;
use transit_tls::{
    TransitTls,
    client::{ClientAuth, RootCa, TlsOptions as TransitTlsOptions},
};
use uniffi::{Error, Object, Record};

uniffi::setup_scaffolding!("transit");

/// Which certificate authorities to trust.
#[uniffi::remote(Enum)]
pub enum RootCa {
    /// Whatever this platform trusts.
    Internal,
    /// Only the CAs in this PEM.
    Pem(Vec<u8>),
}

/// A client certificate chain and its private key, as PEM, for servers that
/// require one.
#[uniffi::remote(Record)]
pub struct ClientAuth {
    /// The certificate chain, as PEM.
    pub cert_chain: Vec<u8>,
    /// The private key, as PEM.
    pub key: Vec<u8>,
}

/// How to connect over TLS.
#[derive(Record)]
pub struct TlsOptions {
    /// The name the server's certificate has to match.
    pub server_name: String,
    /// Which certificate authorities to trust.
    pub ca: RootCa,
    /// A client certificate, for servers that require one.
    pub client: Option<ClientAuth>,
}

/// Where to connect, and whether to use TLS.
#[derive(Record)]
pub struct ConnectOptions {
    /// The server's host name or IP address.
    pub address: String,
    /// The server's port.
    pub port: u16,
    /// TLS settings, or `None` for plain TCP.
    pub tls: Option<TlsOptions>,
}

/// A connection to a transit server, which reconnects when it needs to.
#[derive(Object)]
pub enum Transit {
    Tls(TransitClient<RtAsyncIo, TransitTls<TransitTcp>>),
    NoTls(TransitClient<RtAsyncIo, TransitTcp>),
}

/// An error from transit itself rather than the protocol, like a closed
/// connection or a timeout.
#[derive(Clone, Debug, Record)]
pub struct TransitError {
    /// A one-line message.
    pub display: String,
    /// The full report, with every cause.
    pub report: String,
}

impl<T> From<T> for TransitError
where
    T: fmt::Display + std::error::Error,
{
    fn from(value: T) -> Self {
        Self {
            display: format!("{value}"),
            report: snafu::Report::from_error(&value).to_string(),
        }
    }
}

impl fmt::Display for TransitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.display.fmt(f)
    }
}

impl Transit {
    /// Sends a request and waits for the response. The generated route
    /// functions call this.
    pub async fn route<R: Route>(&self, q: R::Request) -> Result<R::Response, TransitError> {
        match self {
            Self::Tls(tls) => tls.route::<R>(q).await.map_err(TransitError::from),
            Self::NoTls(notls) => notls.route::<R>(q).await.map_err(TransitError::from),
        }
    }

    /// Registers a handler for dispatches from the server, and returns a handle
    /// to send to the server. The generated `on_<name>` functions call this.
    pub async fn dispatch<D, F, H>(&self, handler: H) -> D::Tx
    where
        D: Dispatch,
        F: Future<Output = D::Response> + Send + 'static,
        H: Fn(D::Request) -> F + Send + Sync + 'static,
    {
        match self {
            Self::Tls(tls) => tls.dispatch::<D, _, _>(handler).await,
            Self::NoTls(notls) => notls.dispatch::<D, _, _>(handler).await,
        }
    }

    /// Unregisters a dispatch handler. The generated `off_<name>` functions
    /// call this.
    pub async fn dispatch_cancel(&self, tx: impl transit_core::__private::DispatchTx) {
        match self {
            Self::Tls(tls) => tls.dispatch_cancel(tx).await,
            Self::NoTls(notls) => notls.dispatch_cancel(tx).await,
        }
    }
}

/// A callback for [`Transit::on_close`].
#[uniffi::export(with_foreign)]
pub trait CloseHandler: Send + Sync {
    /// Called when the connection closes.
    fn closed(&self);
}

#[uniffi::export]
impl Transit {
    /// Runs a callback every time the connection closes. The client reconnects
    /// on the next request.
    pub async fn on_close(&self, handler: Arc<dyn CloseHandler>) {
        let f = move || handler.closed();

        match self {
            Self::Tls(tls) => tls.on_close(f).await,
            Self::NoTls(notls) => notls.on_close(f).await,
        }
    }
}

/// The most detailed level [`begin_logging`] prints.
#[derive(uniffi::Enum)]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

/// Prints transit's logs to stdout, from this level up. Calling it twice
/// will panic.
#[uniffi::export]
pub fn begin_logging(level: LogLevel) {
    use tracing_subscriber::{filter::Targets, layer::SubscriberExt, util::SubscriberInitExt};

    let level = match level {
        LogLevel::Trace => tracing::Level::TRACE,
        LogLevel::Debug => tracing::Level::DEBUG,
        LogLevel::Info => tracing::Level::INFO,
        LogLevel::Warn => tracing::Level::WARN,
        LogLevel::Error => tracing::Level::ERROR,
    };

    let fmt = tracing_subscriber::fmt::layer().pretty();
    let filter = Targets::new().with_default(level);

    tracing_subscriber::registry().with(filter).with(fmt).init();
}

/// Why [`connect`] failed.
#[derive(Snafu, Debug, Error)]
pub enum ConnectError {
    #[snafu(display("{display}"))]
    Inner { display: String, report: String },
}

#[uniffi::export]
impl ConnectError {
    /// A one-line message.
    pub fn display(&self) -> String {
        match self {
            Self::Inner { display, .. } => display.clone(),
        }
    }

    /// A full report, with every cause.
    pub fn report(&self) -> String {
        match self {
            Self::Inner { report, .. } => report.clone(),
        }
    }
}

impl ConnectError {
    fn new<T: fmt::Display + std::error::Error>(value: T) -> Self {
        Self::Inner {
            display: format!("{value}"),
            report: snafu::Report::from_error(&value).to_string(),
        }
    }
}

/// Connect to a server.
#[uniffi::export]
pub async fn connect(opts: ConnectOptions) -> Result<Arc<Transit>, ConnectError> {
    let addr = format!("{}:{}", opts.address, opts.port);

    match opts.tls {
        Some(with) => Ok(Arc::new(Transit::Tls(
            TransitClient::<RtAsyncIo, TransitTls<TransitTcp>>::connect(
                TransitTlsOptions {
                    inner: addr,
                    server_name: with.server_name,
                    ca: with.ca,
                    client: with.client,
                }
                .build()
                .map_err(ConnectError::new)?,
                ClientOptions::default(),
            )
            .await
            .map_err(ConnectError::new)?,
        ))),
        None => Ok(Arc::new(Transit::NoTls(
            TransitClient::connect(addr, ClientOptions::default())
                .await
                .map_err(ConnectError::new)?,
        ))),
    }
}

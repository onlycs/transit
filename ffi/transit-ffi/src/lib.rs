#![cfg_attr(feature = "nightly", feature(error_generic_member_access))]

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

#[uniffi::remote(Enum)]
pub enum RootCa {
    Internal,
    Bytes(Vec<u8>),
}

#[uniffi::remote(Record)]
pub struct ClientAuth {
    pub cert_chain: Vec<u8>,
    pub key: Vec<u8>,
}

#[derive(Record)]
pub struct TlsOptions {
    pub server_name: String,
    pub ca: RootCa,
    pub client: Option<ClientAuth>,
}

#[derive(Record)]
pub struct ConnectOptions {
    pub address: String,
    pub port: u16,
    pub tls: Option<TlsOptions>,
}

#[derive(Object)]
pub enum Transit {
    Tls(TransitClient<RtAsyncIo, TransitTls<TransitTcp>>),
    NoTls(TransitClient<RtAsyncIo, TransitTcp>),
}

#[derive(Clone, Debug, Record)]
pub struct TransitError {
    pub display: String,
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
    pub async fn route<R: Route>(&self, q: R::Request) -> Result<R::Response, TransitError> {
        match self {
            Self::Tls(tls) => tls.route::<R>(q).await.map_err(TransitError::from),
            Self::NoTls(notls) => notls.route::<R>(q).await.map_err(TransitError::from),
        }
    }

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

    pub async fn dispatch_cancel(&self, tx: impl transit_core::__private::DispatchTx) {
        match self {
            Self::Tls(tls) => tls.dispatch_cancel(tx).await,
            Self::NoTls(notls) => notls.dispatch_cancel(tx).await,
        }
    }
}

/// Run every time the connection closes. See [`Transit::on_close`].
#[uniffi::export(with_foreign)]
pub trait CloseHandler: Send + Sync {
    fn closed(&self);
}

#[uniffi::export]
impl Transit {
    pub async fn on_close(&self, handler: Arc<dyn CloseHandler>) {
        let f = move || handler.closed();

        match self {
            Self::Tls(tls) => tls.on_close(f).await,
            Self::NoTls(notls) => notls.on_close(f).await,
        }
    }
}

#[derive(uniffi::Enum)]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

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

#[derive(Snafu, Debug, Error)]
pub enum ConnectError {
    #[snafu(display("{display}"))]
    Inner { display: String, report: String },
}

#[uniffi::export]
impl ConnectError {
    pub fn display(&self) -> String {
        match self {
            Self::Inner { display, .. } => display.clone(),
        }
    }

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

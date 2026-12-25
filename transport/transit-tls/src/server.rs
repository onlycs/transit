use std::{fmt, io, sync::Arc, time::Duration};

use futures_rustls::{TlsAcceptor, server::TlsStream};
use rustls::{
    RootCertStore, ServerConfig,
    pki_types::{
        CertificateDer, PrivateKeyDer,
        pem::{self, PemObject},
    },
    server::{VerifierBuilderError, WebPkiClientVerifier},
};
use snafu::{AsErrorSource, prelude::*};
use tracing::debug;
use transit_macros::core_error;
use transit_rt::{Runtime, send::ArchSend};
use transit_transport::ServerTransport;

use crate::{TransitTls, provider};

/// Why listening or accepting failed.
#[core_error]
pub enum TlsError<E: AsErrorSource + fmt::Display> {
    /// The transport underneath failed.
    #[snafu(display("{source}"))]
    Inner { source: E },

    /// The TLS handshake failed.
    #[snafu(display("tls handshake failure"))]
    Tls { source: io::Error },
}

/// Why [`TlsOptions::build`] failed.
#[core_error]
pub enum ConfigError {
    #[snafu(display("failed to parse certificate chain (expected PEM)"))]
    CertChain { source: pem::Error },

    #[snafu(display("empty certificate chain (expected PEM)"))]
    CertChainEmpty,

    #[snafu(display("failed to parse private key (expected PEM)"))]
    PrivateKey { source: pem::Error },

    #[snafu(display("failed to parse client CA (expected PEM)"))]
    ClientCa { source: pem::Error },

    #[snafu(display("failed to add client CA"))]
    ClientCaAdd { source: rustls::Error },

    #[snafu(display("failed to build client verifier"))]
    ClientVerifier { source: VerifierBuilderError },

    #[snafu(display("failed to configure server TLS"))]
    ServerConfig { source: rustls::Error },
}

/// What [`TransitTls`] listens with. Build one from [`TlsOptions`], or fill it
/// in yourself for a custom rustls config.
#[derive(Clone)]
pub struct TlsConfig<O> {
    /// The transport underneath's listen options.
    pub inner: O,
    /// The rustls config.
    pub config: Arc<ServerConfig>,
}

/// The usual server options. [`build`](Self::build) turns them into a
/// [`TlsConfig`].
#[derive(Clone)]
pub struct TlsOptions<O> {
    /// The transport underneath's listen options.
    pub inner: O,
    /// The server's certificate chain, as PEM.
    pub cert_chain: Vec<u8>,
    /// The server's private key, as PEM.
    pub private_key: Vec<u8>,
    /// Require client certificates signed by one of these CAs, as PEM.
    pub client_ca: Option<Vec<u8>>,
}

impl<O> TlsOptions<O> {
    /// Parses the certificates and builds the rustls config.
    pub fn build(self) -> Result<TlsConfig<O>, ConfigError> {
        let certs = CertificateDer::pem_slice_iter(&self.cert_chain)
            .collect::<Result<Vec<_>, _>>()
            .context(CertChainSnafu)?;

        snafu::ensure!(!certs.is_empty(), CertChainEmptySnafu);

        let key = PrivateKeyDer::from_pem_slice(&self.private_key).context(PrivateKeySnafu)?;

        let builder = ServerConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .context(ServerConfigSnafu)?;

        let builder = match &self.client_ca {
            Some(ca) => {
                debug!("Client CA provided, requiring client certificates");
                let mut roots = RootCertStore::empty();
                for cert in CertificateDer::pem_slice_iter(ca) {
                    roots
                        .add(cert.context(ClientCaSnafu)?)
                        .context(ClientCaAddSnafu)?;
                }

                let verifier =
                    WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider())
                        .build()
                        .context(ClientVerifierSnafu)?;

                builder.with_client_cert_verifier(verifier)
            }
            None => {
                debug!("No client CA, skipping client auth");
                builder.with_no_client_auth()
            }
        };

        let config = builder
            .with_single_cert(certs, key)
            .context(ServerConfigSnafu)?;

        Ok(TlsConfig {
            inner: self.inner,
            config: Arc::new(config),
        })
    }
}

/// A listener or pending connection from the transport underneath, with the
/// TLS acceptor to finish it.
#[derive(Clone)]
pub struct WithAcceptor<I> {
    /// The transport underneath's listener or pending connection.
    pub inner: I,
    /// The rustls acceptor.
    pub acceptor: TlsAcceptor,
}

async fn _listen<Rt: Runtime, I: ServerTransport>(
    TlsConfig { inner, config }: TlsConfig<I::ListenOptions>,
) -> Result<WithAcceptor<I::Listener>, TlsError<I::Error>> {
    Ok(WithAcceptor {
        inner: I::listen::<Rt>(inner).await.context(InnerSnafu)?,
        acceptor: TlsAcceptor::from(config),
    })
}

async fn _accept<Rt: Runtime, I: ServerTransport>(
    li: &mut WithAcceptor<I::Listener>,
) -> Result<WithAcceptor<I::Pending>, TlsError<I::Error>> {
    let pend = I::accept::<Rt>(&mut li.inner).await.context(InnerSnafu)?;

    Ok(WithAcceptor {
        inner: pend,
        acceptor: li.acceptor.clone(),
    })
}

async fn _handshake<Rt: Runtime, I: ServerTransport>(
    pe: WithAcceptor<I::Pending>,
) -> Result<TlsStream<I::IO>, TlsError<I::Error>>
where
    I::Error: ArchSend,
{
    transit_rt::timeout::<Rt, _>(Duration::from_secs(10), async move {
        Ok::<_, TlsError<_>>(
            pe.acceptor
                .accept(I::handshake::<Rt>(pe.inner).await.context(InnerSnafu)?)
                .await,
        )
    })
    .await
    .transpose()?
    .ok_or_else(|| io::Error::from(io::ErrorKind::TimedOut))
    .flatten()
    .context(TlsSnafu)
}

impl<I: ServerTransport> ServerTransport for TransitTls<I>
where
    I::Listener: ArchSend,
    I::ListenOptions: ArchSend,
    I::Error: ArchSend,
{
    type Error = TlsError<I::Error>;
    type IO = TlsStream<I::IO>;
    type ListenOptions = TlsConfig<I::ListenOptions>;
    type Listener = WithAcceptor<I::Listener>;
    type Pending = WithAcceptor<I::Pending>;

    fn accept<Rt: Runtime>(
        listener: &mut Self::Listener,
    ) -> impl Future<Output = Result<Self::Pending, Self::Error>> + ArchSend {
        _accept::<Rt, I>(listener)
    }

    fn listen<Rt: Runtime>(
        opts: Self::ListenOptions,
    ) -> impl Future<Output = Result<Self::Listener, Self::Error>> + ArchSend {
        _listen::<Rt, I>(opts)
    }

    fn handshake<Rt: Runtime>(
        pending: Self::Pending,
    ) -> impl Future<Output = Result<Self::IO, Self::Error>> + ArchSend {
        _handshake::<Rt, I>(pending)
    }
}

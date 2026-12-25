use std::{io, sync::Arc};

use futures_rustls::{TlsConnector, client::TlsStream};
use rustls::{
    ClientConfig, RootCertStore,
    pki_types::{
        CertificateDer, PrivateKeyDer, ServerName,
        pem::{self, PemObject},
    },
};
use rustls_platform_verifier::BuilderVerifierExt;
use snafu::{AsErrorSource, prelude::*};
use tracing::debug;
use transit_macros::core_error;
use transit_rt::{Runtime, send::ArchSend};
use transit_transport::ClientTransport;

use crate::{TransitTls, provider};

/// Why connecting failed.
#[core_error]
pub enum TlsError<E: AsErrorSource> {
    /// The TLS handshake failed.
    #[snafu(display("could not connect to rustls stream"))]
    RustlsConnect { source: io::Error },

    /// The transport underneath failed to connect.
    #[snafu(display("connection failed"))]
    InnerConnect { source: E },
}

/// Why [`TlsOptions::build`] failed.
#[core_error]
pub enum ConfigError {
    #[snafu(display("invalid certificate (expected PEM)"))]
    RootCertParse { source: pem::Error },

    #[snafu(display("invalid certificate"))]
    RootCertAdd { source: rustls::Error },

    #[snafu(display("no CA certificates found (expected PEM)"))]
    RootCertEmpty,

    #[snafu(display("invalid client cert chain (expected PEM)"))]
    ClientCertParse { source: pem::Error },

    #[snafu(display("invalid client private key (expected PEM)"))]
    ClientKeyParse { source: pem::Error },

    #[snafu(display("invalid client auth"))]
    ClientAuth { source: rustls::Error },

    #[snafu(display("platform verifier error"))]
    PlatformVerifier { source: rustls::Error },

    #[snafu(display("failed to configure client TLS"))]
    ClientConfig { source: rustls::Error },

    #[snafu(display("invalid DNS name: {addr}"))]
    DNSName {
        source: rustls::pki_types::InvalidDnsNameError,
        addr: String,
    },
}

/// Which certificate authorities to trust.
#[derive(Clone)]
pub enum RootCa {
    /// Whatever this platform trusts.
    Internal,
    /// Only the CAs in this PEM.
    Pem(Vec<u8>),
}

/// A client certificate chain and its private key, as PEM, for mTLS.
#[derive(Clone)]
pub struct ClientAuth {
    /// The certificate chain, as PEM.
    pub cert_chain: Vec<u8>,
    /// The private key, as PEM.
    pub key: Vec<u8>,
}

/// What [`TransitTls`] connects with. Build one from [`TlsOptions`], or fill it
/// in yourself for a custom rustls config.
#[derive(Clone)]
pub struct TlsConfig<O> {
    /// The transport underneath's connect options.
    pub inner: O,
    /// The name the server's certificate has to match.
    pub server_name: ServerName<'static>,
    /// The rustls config.
    pub config: Arc<ClientConfig>,
}

/// The usual client options. [`build`](Self::build) turns them into a
/// [`TlsConfig`].
#[derive(Clone)]
pub struct TlsOptions<O> {
    /// The transport underneath's connect options.
    pub inner: O,
    /// The name the server's certificate has to match.
    pub server_name: String,
    /// Which certificate authorities to trust.
    pub ca: RootCa,
    /// A client certificate, for servers that require one.
    pub client: Option<ClientAuth>,
}

impl<O> TlsOptions<O> {
    /// Parses the certificates and builds the rustls config.
    pub fn build(self) -> Result<TlsConfig<O>, ConfigError> {
        let builder = ClientConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .context(ClientConfigSnafu)?;

        let builder = match self.ca {
            RootCa::Pem(crt) => {
                let mut roots = RootCertStore::empty();

                for cert in CertificateDer::pem_slice_iter(&crt) {
                    roots
                        .add(cert.context(RootCertParseSnafu)?)
                        .context(RootCertAddSnafu)?;
                }

                snafu::ensure!(!roots.is_empty(), RootCertEmptySnafu);
                debug!(count = roots.len(), "Using custom root certificates");

                builder.with_root_certificates(roots)
            }
            RootCa::Internal => {
                debug!("Using platform certificate verifier");

                builder
                    .with_platform_verifier()
                    .context(PlatformVerifierSnafu)?
            }
        };

        let config = match self.client {
            Some(auth) => builder
                .with_client_auth_cert(
                    CertificateDer::pem_slice_iter(&auth.cert_chain)
                        .collect::<Result<Vec<_>, _>>()
                        .context(ClientCertParseSnafu)?,
                    PrivateKeyDer::from_pem_slice(&auth.key).context(ClientKeyParseSnafu)?,
                )
                .context(ClientAuthSnafu)?,
            None => builder.with_no_client_auth(),
        };

        let server_name = ServerName::try_from(self.server_name.as_str())
            .map(|it| it.to_owned())
            .context(DNSNameSnafu {
                addr: &self.server_name,
            })?;

        Ok(TlsConfig {
            inner: self.inner,
            server_name,
            config: Arc::new(config),
        })
    }
}

async fn _connect<Rt: Runtime, I: ClientTransport>(
    TlsConfig {
        inner,
        server_name,
        config,
    }: TlsConfig<I::ConnectOptions>,
) -> Result<TlsStream<I::IO>, TlsError<I::ConnectError>> {
    let conn = I::connect::<Rt>(inner).await.context(InnerConnectSnafu)?;

    debug!("Performing TLS handshake");

    TlsConnector::from(config)
        .connect(server_name, conn)
        .await
        .context(RustlsConnectSnafu)
}

impl<I: ClientTransport> ClientTransport for TransitTls<I>
where
    I::ConnectOptions: ArchSend,
{
    type ConnectError = TlsError<I::ConnectError>;
    type ConnectOptions = TlsConfig<I::ConnectOptions>;
    type IO = TlsStream<I::IO>;

    fn connect<Rt: Runtime>(
        opts: Self::ConnectOptions,
    ) -> impl Future<Output = Result<Self::IO, Self::ConnectError>> + ArchSend {
        _connect::<Rt, I>(opts)
    }
}

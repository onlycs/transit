//! The real transports, over loopback.

use std::{io, net::SocketAddr, time::Duration};

use async_net::TcpStream;
use async_tungstenite::{client_async, tungstenite::client::IntoClientRequest};
use backon::{ConstantBuilder, Retryable};
use rcgen::{
    BasicConstraints, CertificateParams, CertifiedIssuer, ExtendedKeyUsagePurpose, IsCa, KeyPair,
};
use transit_client::{ClientOptions, TransitClient};
use transit_rt::{Runtime, send::ArchSend};
use transit_server::ServeOptions;
use transit_tcp::TransitTcp;
use transit_tests::{proto::*, server};
use transit_tls::{TransitTls, client, client::RootCa, server as tls_server};
use transit_tokio::RtTokio;
use transit_transport::{ClientTransport, ServerTransport};
use transit_ws::{TransitWs, WebSocketConfig, WsListenOptions, WsStream};

type Client<Tr> = TransitClient<RtTokio, Tr>;

fn loopback() -> SocketAddr {
    let port = portpicker::pick_unused_port().expect("no free ports");
    ([127, 0, 0, 1], port).into()
}

macro_rules! serve {
    ($transport:ty, $listen:expr) => {
        tokio::spawn(transit_server::serve::<RtTokio, $transport, _>(
            $listen,
            ServeOptions::default(),
            server::router(Default::default()),
        ))
    };
}

/// Connects, retrying while the server is still starting.
async fn connect<Tr: ClientTransport>(opts: Tr::ConnectOptions) -> Client<Tr>
where
    Tr::ConnectError: std::fmt::Debug,
{
    let attempt = || Client::<Tr>::connect(opts.clone(), ClientOptions::default());

    attempt
        .retry(
            ConstantBuilder::default()
                .with_delay(Duration::from_millis(20))
                .with_max_times(100),
        )
        .sleep(tokio::time::sleep)
        .await
        .unwrap()
}

async fn echoes<Tr: ClientTransport>(client: &Client<Tr>)
where
    Tr::ConnectError: std::fmt::Debug,
{
    // One small message, and one that takes many reads and writes.
    for text in ["hello".to_string(), "x".repeat(1024 * 1024)] {
        let reply = client.route::<Echo>(text.clone()).await.unwrap();
        assert!(reply.unwrap() == text);
    }
}

async fn is_called_back<Tr: ClientTransport>(client: &Client<Tr>)
where
    Tr::ConnectError: std::fmt::Debug,
{
    let tx = client
        .dispatch::<Ping, _, _>(|n| async move { Ok(n) })
        .await;
    let outcome = client.route::<PingOnce>(tx).await.unwrap().unwrap();
    assert_eq!(outcome, Outcome::Answered);
}

#[tokio::test]
async fn tcp() {
    let addr = loopback();
    serve!(TransitTcp, addr);

    let client = connect::<TransitTcp>(addr.to_string()).await;

    echoes(&client).await;
    is_called_back(&client).await;
}

#[tokio::test]
async fn tcp_connect_fails_with_nobody_listening() {
    let addr = loopback();
    let client = Client::<TransitTcp>::connect(addr.to_string(), ClientOptions::default()).await;
    assert!(client.is_err());
}

type Tls = TransitTls<TransitTcp>;

/// A certificate authority that signs the certificates in these tests.
struct Ca(CertifiedIssuer<'static, KeyPair>);

/// A certificate and its private key, as PEM.
struct Identity {
    cert: Vec<u8>,
    key: Vec<u8>,
}

impl Ca {
    fn new() -> Self {
        let mut params = CertificateParams::new(Vec::new()).unwrap();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        Self(CertifiedIssuer::self_signed(params, KeyPair::generate().unwrap()).unwrap())
    }

    fn pem(&self) -> Vec<u8> {
        self.0.pem().into_bytes()
    }

    fn issue(&self, name: &str, usage: ExtendedKeyUsagePurpose) -> Identity {
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::new(vec![name.to_string()]).unwrap();
        params.extended_key_usages = vec![usage];

        Identity {
            cert: params.signed_by(&key, &self.0).unwrap().pem().into_bytes(),
            key: key.serialize_pem().into_bytes(),
        }
    }

    fn server(&self) -> Identity {
        self.issue("localhost", ExtendedKeyUsagePurpose::ServerAuth)
    }

    fn client(&self) -> Identity {
        self.issue("client", ExtendedKeyUsagePurpose::ClientAuth)
    }
}

fn tls_listen(
    addr: SocketAddr,
    identity: Identity,
    client_ca: Option<Vec<u8>>,
) -> tls_server::TlsConfig<SocketAddr> {
    tls_server::TlsOptions {
        inner: addr,
        cert_chain: identity.cert,
        private_key: identity.key,
        client_ca,
    }
    .build()
    .unwrap()
}

fn tls_connect(
    addr: SocketAddr,
    server_name: &str,
    ca: &Ca,
    identity: Option<Identity>,
) -> client::TlsConfig<String> {
    client::TlsOptions {
        inner: addr.to_string(),
        server_name: server_name.to_string(),
        ca: RootCa::Pem(ca.pem()),
        client: identity.map(|identity| client::ClientAuth {
            cert_chain: identity.cert,
            key: identity.key,
        }),
    }
    .build()
    .unwrap()
}

#[tokio::test]
async fn tls() {
    let (addr, ca) = (loopback(), Ca::new());
    serve!(Tls, tls_listen(addr, ca.server(), None));

    let client = connect::<Tls>(tls_connect(addr, "localhost", &ca, None)).await;

    echoes(&client).await;
    is_called_back(&client).await;
}

#[tokio::test]
async fn tls_rejects_a_server_it_shouldnt_trust() {
    let (addr, ca) = (loopback(), Ca::new());
    serve!(Tls, tls_listen(addr, ca.server(), None));
    // Once a good client is in, the server is up, so later failures are TLS's.
    let _up = connect::<Tls>(tls_connect(addr, "localhost", &ca, None)).await;

    for (what, opts) in [
        (
            "another CA",
            tls_connect(addr, "localhost", &Ca::new(), None),
        ),
        ("another name", tls_connect(addr, "example.com", &ca, None)),
    ] {
        let client = Client::<Tls>::connect(opts, ClientOptions::default()).await;
        assert!(
            matches!(client, Err(client::TlsError::RustlsConnect { .. })),
            "{what}"
        );
    }
}

#[tokio::test]
async fn mtls_lets_in_clients_with_a_good_certificate() {
    let (addr, ca) = (loopback(), Ca::new());
    serve!(Tls, tls_listen(addr, ca.server(), Some(ca.pem())));

    let client = connect::<Tls>(tls_connect(addr, "localhost", &ca, Some(ca.client()))).await;

    echoes(&client).await;
}

#[tokio::test]
async fn mtls_keeps_other_clients_out() {
    let (addr, ca) = (loopback(), Ca::new());
    serve!(Tls, tls_listen(addr, ca.server(), Some(ca.pem())));
    let _up = connect::<Tls>(tls_connect(addr, "localhost", &ca, Some(ca.client()))).await;

    for (what, identity) in [
        ("no certificate", None),
        ("another CA's certificate", Some(Ca::new().client())),
    ] {
        // With TLS 1.3 the client can finish connecting before the server says
        // no, so either step may be the one that fails.
        let opts = tls_connect(addr, "localhost", &ca, identity);
        if let Ok(client) = Client::<Tls>::connect(opts, ClientOptions::default()).await {
            assert!(client.route::<Echo>(String::new()).await.is_err(), "{what}");
        }
    }
}

/// A websocket client. Transit's own only runs in browsers.
struct WsClient;

impl ClientTransport for WsClient {
    type ConnectError = io::Error;
    type ConnectOptions = String;
    type IO = WsStream<TcpStream>;

    #[allow(clippy::manual_async_fn)]
    fn connect<Rt: Runtime>(
        url: String,
    ) -> impl Future<Output = Result<Self::IO, Self::ConnectError>> + ArchSend {
        async move {
            let request = url.into_client_request().map_err(io::Error::other)?;
            let host = request.uri().authority().unwrap().to_string();
            let tcp = TcpStream::connect(host).await?;
            let (ws, _) = client_async(request, tcp).await.map_err(io::Error::other)?;
            Ok(WsStream::new(ws))
        }
    }
}

fn ws_listen<O>(inner: O) -> (O, WsListenOptions) {
    let opts = WsListenOptions {
        path: "api".to_string(),
        config: WebSocketConfig::default(),
    };
    (inner, opts)
}

#[tokio::test]
async fn websocket() {
    let addr = loopback();
    serve!(TransitWs<TransitTcp>, ws_listen(addr));

    let client = connect::<WsClient>(format!("ws://{addr}/api")).await;

    echoes(&client).await;
    is_called_back(&client).await;
}

#[tokio::test]
async fn websocket_on_the_wrong_path_is_a_404() {
    let addr = loopback();
    serve!(TransitWs<TransitTcp>, ws_listen(addr));
    let _up = connect::<WsClient>(format!("ws://{addr}/api")).await;

    let client =
        Client::<WsClient>::connect(format!("ws://{addr}/nope"), ClientOptions::default()).await;

    let error = client.err().expect("connected on the wrong path");
    assert!(error.to_string().contains("404"), "{error}");
}

/// The transports stack, so this has to be a `ServerTransport` too.
#[test]
fn websocket_over_tls_is_a_transport() {
    fn is_transport<T: ServerTransport>() {}
    is_transport::<TransitWs<Tls>>();
}

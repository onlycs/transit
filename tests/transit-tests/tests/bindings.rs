//! The generated bindings, called from the languages they're for.
//!
//! Each test builds `transit-test-proto`, generates bindings from it, and runs
//! the suite next to this file against a real server. The assertions are in
//! those suites: `browser/bindings.test.ts`,
//! `browser/types.ts` and `python/test_bindings.py`.

use std::{
    env::consts::DLL_EXTENSION, io::BufReader, net::SocketAddr, process::Stdio, time::Duration,
};

use camino::Utf8PathBuf;
use cargo_metadata::Message;
use rstest::rstest;
use tokio::process::Command;
use transit_server::ServeOptions;
use transit_tcp::TransitTcp;
use transit_tests::server;
use transit_tls::{TransitTls, server::TlsOptions};
use transit_tokio::RtTokio;
use transit_ws::{TransitWs, WebSocketConfig, WsListenOptions};
use uniffi_bindgen::bindings::{GenerateOptions, TargetLanguage, generate};
use wasm_bindgen_cli_support::Bindgen;

fn loopback() -> SocketAddr {
    let port = portpicker::pick_unused_port().expect("no free ports");
    ([127, 0, 0, 1], port).into()
}

macro_rules! serve {
    ($transport:ty, $listen:expr, $opts:expr) => {
        tokio::spawn(transit_server::serve::<RtTokio, $transport, _>(
            $listen,
            $opts,
            server::router(Default::default()),
        ))
    };
}

/// Closes connections almost as soon as nobody's using them, so the suites can
/// see that happen.
fn impatient() -> ServeOptions {
    ServeOptions {
        idle_timeout: Duration::from_millis(100),
        goaway_grace: Duration::from_millis(50),
        ..ServeOptions::default()
    }
}

/// Builds the test protocol, and returns the shared library or wasm module.
fn build(args: &[&str]) -> Utf8PathBuf {
    let mut cargo = std::process::Command::new(env!("CARGO"));
    cargo
        .args([
            "build",
            "--quiet",
            "--message-format=json-render-diagnostics",
        ])
        .args(["--package", "transit-test-proto"])
        .args(args)
        // If the compiler crashes, it shouldn't leave a report in the repo.
        .env("RUSTC_ICE", "0")
        .stdout(Stdio::piped());
    // Both sides have to hash types the same way.
    if cfg!(feature = "unstable") {
        cargo.args(["--features", "unstable"]);
    }

    let mut cargo = cargo.spawn().unwrap();
    let output = BufReader::new(cargo.stdout.take().unwrap());
    let library = Message::parse_stream(output)
        .filter_map(|message| match message.unwrap() {
            Message::CompilerArtifact(it) if it.target.name == "transit_test_proto" => it
                .filenames
                .into_iter()
                .find(|file| matches!(file.extension(), Some(DLL_EXTENSION | "wasm"))),
            _ => None,
        })
        .last();

    assert!(cargo.wait().unwrap().success(), "the build failed");
    library.expect("cargo didn't build a library")
}

/// Building with the `unstable` feature, the way the wiki's protocol page has
/// it.
#[rstest]
#[case::native(&["--features", "unstable"])]
#[case::uniffi(&["--features", "unstable uniffi"])]
#[case::browser(&["--features", "unstable", "--target", WASM])]
fn builds_with_unstable_hashing(#[case] args: &[&str]) {
    // The other tests use what they build, so this can't replace it.
    let target_dir = concat!(env!("CARGO_TARGET_TMPDIR"), "/unstable");
    build(&[args, &["--target-dir", target_dir]].concat());
}

async fn succeeds(command: &mut Command) {
    let status = command.kill_on_drop(true).status().await.unwrap();
    let program = command.as_std().get_program().display();
    assert!(status.success(), "{program} failed");
}

const WASM: &str = "wasm32-unknown-unknown";
const BROWSER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/browser");

fn generate_browser() {
    let wasm = build(&["--target", WASM]);
    Bindgen::new()
        .input_path(wasm)
        .web(true)
        .unwrap()
        .typescript(true)
        .generate(format!("{BROWSER}/pkg"))
        .unwrap();
}

#[tokio::test]
#[serial_test::file_serial(browser)]
async fn browser_types() {
    generate_browser();
    succeeds(Command::new("tsc").args(["-p", BROWSER])).await;
}

#[tokio::test(flavor = "multi_thread")]
#[serial_test::file_serial(browser)]
async fn browser() {
    generate_browser();

    let ws = |addr| {
        let opts = WsListenOptions {
            path: "api".to_string(),
            config: WebSocketConfig::default(),
        };
        (addr, opts)
    };
    let (addr, impatient_addr) = (loopback(), loopback());
    serve!(TransitWs<TransitTcp>, ws(addr), ServeOptions::default());
    serve!(TransitWs<TransitTcp>, ws(impatient_addr), impatient());

    succeeds(
        Command::new("bun")
            .args(["test", "--only-failures"])
            .current_dir(BROWSER)
            .env("SERVER", format!("ws://{addr}/api"))
            .env("IMPATIENT_SERVER", format!("ws://{impatient_addr}/api")),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn python() {
    let library = build(&["--features", "uniffi"]);

    // The generated modules import each other relatively, so they need to be in
    // a package.
    let path = Utf8PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("python");
    let package = path.join("bindings");
    generate(GenerateOptions {
        languages: vec![TargetLanguage::Python],
        source: library.clone(),
        out_dir: package.clone(),
        ..Default::default()
    })
    .unwrap();
    std::fs::copy(&library, package.join(library.file_name().unwrap())).unwrap();

    let (addr, impatient_addr) = (loopback(), loopback());
    serve!(TransitTcp, addr, ServeOptions::default());
    serve!(TransitTcp, impatient_addr, impatient());

    let tls_addr = loopback();
    let identity = rcgen::generate_simple_self_signed(["localhost".to_string()]).unwrap();
    let ca = path.join("ca.pem");
    std::fs::write(&ca, identity.cert.pem()).unwrap();
    let tls = TlsOptions {
        inner: tls_addr,
        cert_chain: identity.cert.pem().into_bytes(),
        private_key: identity.signing_key.serialize_pem().into_bytes(),
        client_ca: None,
    };
    serve!(
        TransitTls<TransitTcp>,
        tls.build().unwrap(),
        ServeOptions::default()
    );

    succeeds(
        Command::new("python3")
            .args([
                "-m",
                "pytest",
                "-qq",
                "--tb=short",
                "-p",
                "no:cacheprovider",
            ])
            .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/python"))
            .env("PYTHONPATH", path)
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .env("PORT", addr.port().to_string())
            .env("TLS_PORT", tls_addr.port().to_string())
            .env("TLS_CA", ca)
            .env("IMPATIENT_PORT", impatient_addr.port().to_string()),
    )
    .await;
}

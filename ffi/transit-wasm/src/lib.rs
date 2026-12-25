//! Browser bindings for [transit] clients.
//!
//! A protocol crate built for wasm depends on this, and exports `Transit`
//! along with a function for each of its routes and dispatches. See the
//! [browser guide].
//!
//! [transit]: https://codeberg.org/tendulkar/transit
//! [browser guide]: https://codeberg.org/tendulkar/transit/src/branch/main/docs/client-browser.md

/// The browser's WebSocket, as a transport.
pub mod client;
mod dispatch;
/// The browser's event loop, as a runtime.
pub mod rt;

pub use dispatch::on;

#[doc(hidden)]
pub mod __private {
    pub use js_sys;
    pub use serde_wasm_bindgen;
    pub use wasm_bindgen_futures;

    pub fn to_js<T: serde::Serialize + ?Sized>(
        value: &T,
    ) -> Result<wasm_bindgen::JsValue, serde_wasm_bindgen::Error> {
        value.serialize(
            &serde_wasm_bindgen::Serializer::new().serialize_large_number_types_as_bigints(true),
        )
    }
}

use std::rc::Rc;

use transit_client::{ClientOptions, TransitClient};
use wasm_bindgen::prelude::*;

use crate::{client::TransitWsBrowser, rt::RtWasm};

type Client = TransitClient<RtWasm, TransitWsBrowser>;

/// A connection to a transit server, which reconnects when it needs to.
#[wasm_bindgen]
pub struct Transit(Rc<Client>);

#[wasm_bindgen]
impl Transit {
    /// Connects to a server's websocket, like `wss://example.com/api`.
    pub async fn connect(url: String) -> Result<Transit, JsError> {
        let client = Client::connect(url, ClientOptions::default())
            .await
            .map_err(|e| JsError::new(&snafu::Report::from_error(&e).to_string()))?;
        Ok(Transit(Rc::new(client)))
    }

    /// Runs a callback every time the connection closes. The client reconnects
    /// on the next request.
    pub async fn on_close(
        &self,
        #[wasm_bindgen(unchecked_param_type = "() => unknown")] handler: js_sys::Function,
    ) {
        self.0
            .on_close(move || {
                if let Err(err) = handler.call0(&JsValue::NULL) {
                    tracing::warn!("on_close handler threw: {err:?}");
                }
            })
            .await;
    }
}

impl Transit {
    #[doc(hidden)]
    pub fn client(&self) -> Rc<Client> {
        Rc::clone(&self.0)
    }
}

/// An error from transit itself rather than the protocol, like a closed
/// connection or a timeout.
#[derive(Debug, Clone, serde::Serialize, tsify::Tsify)]
pub struct TransitError {
    /// A one-line message.
    pub display: String,
    /// A full report, with every cause.
    pub report: String,
}

impl TransitError {
    /// Builds one from a Rust error. The generated bindings use this.
    pub fn from_err<E: std::error::Error>(e: &E) -> Self {
        Self {
            display: e.to_string(),
            report: snafu::Report::from_error(e).to_string(),
        }
    }
}
impl std::fmt::Display for TransitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.display)
    }
}
impl std::error::Error for TransitError {}

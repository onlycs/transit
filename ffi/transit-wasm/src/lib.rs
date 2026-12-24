pub mod client;
mod dispatch;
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

use std::{rc::Rc, time::Duration};

use transit_client::{ClientOptions, TransitClient};
use wasm_bindgen::prelude::*;

use crate::{client::TransitWsBrowser, rt::RtWasm};

type Client = TransitClient<RtWasm, TransitWsBrowser>;

#[wasm_bindgen]
pub struct Transit(Rc<Client>);

#[wasm_bindgen]
impl Transit {
    pub async fn connect(url: String) -> Result<Transit, JsError> {
        let client = Client::connect(url, ClientOptions::default())
            .await
            .map_err(|e| JsError::new(&snafu::Report::from_error(&e).to_string()))?;
        Ok(Transit(Rc::new(client)))
    }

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

#[derive(Debug, Clone, serde::Serialize, tsify::Tsify)]
pub struct TransitError {
    pub display: String,
    pub report: String,
}

impl TransitError {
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

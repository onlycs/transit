use serde::{Serialize, de::DeserializeOwned};
use transit_core::{
    InternalError,
    route::{Dispatch, FromInternal},
};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

use crate::Transit;

/// Registers a JavaScript function to handle a dispatch, and returns its
/// handle. The generated `on_<name>` functions call this.
pub fn on<D>(transit: &Transit, handler: js_sys::Function) -> impl Future<Output = D::Tx> + 'static
where
    D: Dispatch,
    D::Request: Serialize,
    D::Response: DeserializeOwned,
{
    let client = transit.client();

    async move {
        client
            .dispatch::<D, _, _>(move |request: D::Request| {
                let handler = handler.clone();

                async move {
                    match call(&handler, &request).await {
                        Ok(reply) => reply,
                        Err(message) => D::Response::from_internal(InternalError { message }),
                    }
                }
            })
            .await
    }
}

async fn call<Q: Serialize, P: DeserializeOwned>(
    handler: &js_sys::Function,
    request: &Q,
) -> Result<P, String> {
    let describe = |e: JsValue| format!("dispatch handler failed: {e:?}");

    let request = crate::__private::to_js(request).map_err(|e| e.to_string())?;
    let mut reply = handler.call1(&JsValue::NULL, &request).map_err(describe)?;

    if let Some(promise) = reply.dyn_ref::<js_sys::Promise>() {
        reply = JsFuture::from(promise.clone()).await.map_err(describe)?;
    }

    serde_wasm_bindgen::from_value(reply).map_err(|e| format!("bad dispatch reply: {e}"))
}

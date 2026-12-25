//! Browser bindings for `route!` and `dispatch!`.

use heck::ToSnakeCase;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};

use crate::{
    paths,
    routable::{Names, RoutableDef},
};

/// `route_<name>(transit, [request])`, resolving to `{ Ok } | { Err }`, and
/// the `NameFfiError` class that `Err` holds.
pub fn route(def: &RoutableDef) -> TokenStream {
    let RoutableDef {
        name, request, err, ..
    } = def;
    let cfg = paths::cfg_wasm();
    let wbg = paths::wasm_bindgen_attr();
    let wasm = paths::wasm();
    let wp = paths::wasm_private();
    let snafu = paths::snafu();
    let serde_crate = paths::private_str("serde");
    let p = paths::private();
    let Names {
        request_ts,
        response_ts,
        ..
    } = Names::of(name);

    let function = format_ident!("route_{}", name.to_string().to_snake_case());
    let error_type = format_ident!("{name}FfiError");
    let inner_type = format_ident!("{name}ErrorInner");
    let promise_ts = format!("Promise<{{ Ok: {response_ts} }} | {{ Err: {error_type} }}>");
    let request_ts = request_ts.to_string();

    let (param, decode) = match request {
        Some(ty) => (
            quote! {
                #[wasm_bindgen(unchecked_param_type = #request_ts)]
                request: ::wasm_bindgen::JsValue,
            },
            quote!(let request: #ty = #wp::serde_wasm_bindgen::from_value(request)?;),
        ),
        None => (quote!(), quote!(let request = ();)),
    };

    quote! {
        #cfg
        #[derive(Clone, Debug, #p::serde::Serialize, ::tsify::Tsify)]
        #[serde(crate = #serde_crate)]
        #[serde(tag = "tag", rename_all = "snake_case")]
        #[tsify(large_number_types_as_bigints)]
        pub enum #inner_type {
            Protocol { source: #err },
            Transit { source: #wasm::TransitError },
        }

        #cfg
        #[derive(Clone, Debug)]
        #[#wbg]
        pub struct #error_type {
            inner: #inner_type,
        }

        #cfg
        #[#wbg]
        impl #error_type {
            #[wasm_bindgen(getter)]
            pub fn inner(&self) -> Result<::tsify::Ts<#inner_type>, ::wasm_bindgen::JsError> {
                use ::tsify::Tsify;
                Ok(self.inner.clone().into_ts()?)
            }

            pub fn display(&self) -> String {
                self.to_string()
            }

            pub fn report(&self) -> String {
                match &self.inner {
                    #inner_type::Protocol { source } => #snafu::Report::from_error(source).to_string(),
                    #inner_type::Transit { source } => source.report.clone(),
                }
            }
        }

        #cfg
        impl ::std::fmt::Display for #error_type {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                match &self.inner {
                    #inner_type::Protocol { source } => ::std::fmt::Display::fmt(source, f),
                    #inner_type::Transit { source } => ::std::fmt::Display::fmt(source, f),
                }
            }
        }

        #cfg
        impl ::std::error::Error for #error_type {
            fn source(&self) -> Option<&(dyn ::std::error::Error + 'static)> {
                match &self.inner {
                    #inner_type::Protocol { source } => Some(source),
                    #inner_type::Transit { .. } => None,
                }
            }
        }

        #cfg
        #[#wbg(unchecked_return_type = #promise_ts)]
        pub fn #function(transit: &#wasm::Transit, #param) -> #wp::js_sys::Promise {
            let client = transit.client();

            #wp::wasm_bindgen_futures::future_to_promise(async move {
                #decode

                let result = match client.route::<#name>(request).await {
                    Ok(Ok(value)) => Ok(value),
                    Ok(Err(source)) => Err(#inner_type::Protocol { source }),
                    Err(e) => Err(#inner_type::Transit { source: #wasm::TransitError::from_err(&e) }),
                };

                let obj = #wp::js_sys::Object::new();

                match result {
                    Ok(value) => {
                        let value = #wp::to_js(&value)?;
                        #wp::js_sys::Reflect::set(&obj, &"Ok".into(), &value)?;
                    }
                    Err(inner) => {
                        let error = ::wasm_bindgen::JsValue::from(#error_type { inner });
                        #wp::js_sys::Reflect::set(&obj, &"Err".into(), &error)?;
                    }
                }

                Ok(obj.into())
            })
        }
    }
}

/// `on_<name>(transit, handler)`, resolving to the `NameTx` to send the
/// server. The handler takes the request and returns (or resolves to)
/// `{ Ok: value }` or `{ Err: error }`.
pub fn dispatch(name: &syn::Ident) -> TokenStream {
    let cfg = paths::cfg_wasm();
    let wbg = paths::wasm_bindgen_attr();
    let wasm = paths::wasm();
    let wp = paths::wasm_private();
    let Names {
        request_ts,
        reply_ts,
        ..
    } = Names::of(name);

    let on = format_ident!("on_{}", name.to_string().to_snake_case());
    let off = format_ident!("off_{}", name.to_string().to_snake_case());
    let tx = format_ident!("{name}Tx");
    let tx_ts = tx.to_string();
    let handler_ts = format!("(request: {request_ts}) => {reply_ts} | Promise<{reply_ts}>");
    let promise_ts = format!("Promise<{name}Tx>");

    quote! {
        #cfg
        #[#wbg(unchecked_return_type = #promise_ts)]
        pub fn #on(
            transit: &#wasm::Transit,
            #[wasm_bindgen(unchecked_param_type = #handler_ts)]
            handler: #wp::js_sys::Function,
        ) -> #wp::js_sys::Promise {
            let tx = #wasm::on::<#name>(transit, handler);

            #wp::wasm_bindgen_futures::future_to_promise(async move {
                let tx = tx.await;
                Ok(#wp::to_js(&tx)?)
            })
        }

        #[doc = " Removes the handler `on_<name>` registered. The server can't call"]
        #[doc = " it any more."]
        #cfg
        #[#wbg(unchecked_return_type = "Promise<void>")]
        pub fn #off(
            transit: &#wasm::Transit,
            #[wasm_bindgen(unchecked_param_type = #tx_ts)]
            tx: ::wasm_bindgen::JsValue,
        ) -> #wp::js_sys::Promise {
            let client = transit.client();

            #wp::wasm_bindgen_futures::future_to_promise(async move {
                let tx: #tx = #wp::serde_wasm_bindgen::from_value(tx)?;
                client.dispatch_cancel(tx).await;
                Ok(::wasm_bindgen::JsValue::UNDEFINED)
            })
        }
    }
}

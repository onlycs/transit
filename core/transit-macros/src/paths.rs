use proc_macro2::TokenStream;
use quote::quote;

pub fn core() -> TokenStream {
    quote!(::transit_core)
}

pub fn private() -> TokenStream {
    quote!(::transit_core::__private)
}

pub fn private_str(krate: &str) -> String {
    format!("::transit_core::__private::{krate}")
}

pub fn snafu() -> TokenStream {
    let p = private();
    quote!(#p::snafu)
}

pub fn ffi() -> TokenStream {
    quote!(::transit_ffi)
}

pub fn wasm() -> TokenStream {
    quote!(::transit_wasm)
}

pub fn wasm_private() -> TokenStream {
    quote!(::transit_wasm::__private)
}

pub fn wasm_bindgen_attr() -> TokenStream {
    quote!(::wasm_bindgen::prelude::wasm_bindgen)
}

pub fn cfg_uniffi() -> TokenStream {
    quote!(#[cfg(feature = "uniffi")])
}

pub fn cfg_wasm() -> TokenStream {
    quote!(#[cfg(target_family = "wasm")])
}

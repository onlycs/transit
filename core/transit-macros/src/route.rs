use proc_macro2::TokenStream;
use quote::quote;
use syn::{Token, parse::Parser, punctuated::Punctuated};

use crate::{paths, routable::RoutableDef, uniffi, wasm};

pub fn route(input: TokenStream) -> syn::Result<TokenStream> {
    let defs = Punctuated::<RoutableDef, Token![;]>::parse_terminated.parse2(input)?;
    let core = paths::core();

    Ok(defs
        .iter()
        .map(|def| {
            let name = &def.name;
            let definition = def.define();
            let reuse = def.reuse_macro();
            let uniffi = uniffi::route(def);
            let wasm = wasm::route(def);

            quote! {
                #definition
                impl #core::Route for #name {}
                #reuse

                #uniffi
                #wasm
            }
        })
        .collect())
}

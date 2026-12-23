//! ```ignore
//! dispatch! {
//!     Notify(Message) -> Result<(), NotifyError>;  // new
//!     use Echo;                                     // a route! earlier in this module
//!     use Ping() -> Result<(), PingError>;          // a route! anywhere, types restated
//! }
//! ```
//!
//! Client side only. Each one gets `on_<name>(transit, handler)` for uniffi
//! (the handler implements `NameHandler`) and the browser. Rust clients call
//! `client.dispatch().on::<Name, _, _>(..)`.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    Token,
    parse::{Parse, ParseStream, Parser},
    punctuated::Punctuated,
};

use crate::{
    paths,
    routable::{RoutableDef, reuse_macro_ident},
    uniffi, wasm,
};

enum DispatchDef {
    New(Box<RoutableDef>),
    Restated(Box<RoutableDef>),
    Reuse(syn::Ident),
}

impl Parse for DispatchDef {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        if input.parse::<Option<Token![use]>>()?.is_none() {
            return Ok(Self::New(Box::new(input.parse()?)));
        }

        if input.peek2(syn::token::Paren) {
            Ok(Self::Restated(Box::new(input.parse()?)))
        } else {
            Ok(Self::Reuse(input.parse()?))
        }
    }
}

pub fn dispatch(input: TokenStream) -> syn::Result<TokenStream> {
    let defs = Punctuated::<DispatchDef, Token![;]>::parse_terminated.parse2(input)?;

    Ok(defs
        .iter()
        .map(|def| match def {
            DispatchDef::New(def) => {
                let definition = def.define();
                let bindings = bindings(def);
                quote!(#definition #bindings)
            }
            DispatchDef::Restated(def) => bindings(def),
            DispatchDef::Reuse(name) => {
                let mac = reuse_macro_ident(name);
                quote!(#mac!();)
            }
        })
        .collect())
}

fn bindings(def: &RoutableDef) -> TokenStream {
    let core = paths::core();
    let name = &def.name;
    let rx = format_ident!("{name}Rx");
    let uniffi = uniffi::dispatch(def);
    let wasm = wasm::dispatch(name);

    quote! {
        impl #core::Dispatch for #name {}

        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub struct #rx(pub #core::frame::StreamId);

        impl #core::DispatchRx for #rx {
            type Dispatch = #name;

            fn id(&self) -> #core::frame::StreamId {
                self.0
            }
        }

        #uniffi
        #wasm
    }
}

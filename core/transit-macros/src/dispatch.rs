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
//! `client.dispatch::<Name, _, _>(..)`, which returns the `NameTx` to send the
//! server.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    Token,
    parse::{Parse, ParseStream, Parser},
    punctuated::Punctuated,
};

use crate::{
    derives::{Derives, Uniffi},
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
    let tx = format_ident!("{name}Tx");
    let mut derives = Derives::new();
    derives.uniffi = Some(Uniffi::Record);
    let derives = derives.tokens();
    let uniffi = uniffi::dispatch(def);
    let wasm = wasm::dispatch(name);

    quote! {
        impl #core::Dispatch for #name {
            type Tx = #tx;
        }

        #derives
        #[derive(Copy, PartialEq, Eq, Hash)]
        pub struct #tx {
            #[cfg_attr(target_family = "wasm", tsify(type = "bigint"))]
            id: #core::frame::RequestId,
        }

        impl #core::__private::DispatchTx for #tx {
            type Dispatch = #name;

            fn new(id: #core::frame::RequestId) -> Self {
                Self { id }
            }

            fn id(&self) -> #core::frame::RequestId {
                self.id
            }
        }

        #uniffi
        #wasm
    }
}

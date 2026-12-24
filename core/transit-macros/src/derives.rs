//! The derive stack every protocol type gets.

use proc_macro2::TokenStream;
use quote::quote;

use crate::paths;

#[derive(Clone, Copy)]
pub enum Uniffi {
    Record,
    Enum,
    Error,
}

pub struct Derives {
    pub debug: bool,
    pub uniffi: Option<Uniffi>,
    pub snafu: bool,
    /// Extra `serde(...)` container attribute for the browser, e.g. tagging.
    pub serde: Option<TokenStream>,
}

impl Derives {
    pub fn new() -> Self {
        Self {
            debug: true,
            uniffi: None,
            snafu: false,
            serde: None,
        }
    }

    pub fn tokens(&self) -> TokenStream {
        let p = paths::private();
        let bitcode_crate = paths::private_str("bitcode");
        let serde_crate = paths::private_str("serde");

        let debug = self.debug.then(|| quote!(Debug,));
        let snafu = self.snafu.then(|| {
            quote! {
                #[derive(#p::snafu::Snafu)]
                #[snafu(crate_root(#p::snafu))]
            }
        });
        let serde = self
            .serde
            .as_ref()
            .map(|it| quote!(#[cfg_attr(target_family = "wasm", serde(#it))]));
        let type_signature = type_signature();
        let uniffi = self.uniffi.map(|kind| {
            let kind = match kind {
                Uniffi::Record => quote!(Record),
                Uniffi::Enum => quote!(Enum),
                Uniffi::Error => quote!(Error),
            };
            quote!(#[cfg_attr(feature = "uniffi", derive(::uniffi::#kind))])
        });

        quote! {
            #[derive(#debug Clone, #p::bitcode::Decode, #p::bitcode::Encode)]
            #[bitcode(crate = #bitcode_crate)]
            #snafu
            #type_signature
            #[cfg_attr(target_family = "wasm", derive(
                #p::serde::Serialize,
                #p::serde::Deserialize,
                ::tsify::Tsify,
            ))]
            #[cfg_attr(target_family = "wasm", serde(crate = #serde_crate))]
            #[cfg_attr(target_family = "wasm", tsify(large_number_types_as_bigints))]
            #serde
            #uniffi
        }
    }
}

#[cfg(feature = "unstable")]
fn type_signature() -> TokenStream {
    quote! {}
}

#[cfg(not(feature = "unstable"))]
fn type_signature() -> TokenStream {
    let p = paths::private();

    quote! {
        #[derive(#p::type_signature::TypeSignature)]
        #[type_signature(crate = #p::type_signature)]
    }
}

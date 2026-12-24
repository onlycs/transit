use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    Token,
    parse::{Parse, ParseStream},
};

use crate::paths;

pub struct RoutableDef {
    pub name: syn::Ident,
    pub request: Option<syn::Type>,
    pub ok: syn::Type,
    pub err: syn::Type,
}

impl Parse for RoutableDef {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let name = input.parse()?;

        let inner;
        syn::parenthesized!(inner in input);
        let request = if inner.is_empty() {
            None
        } else {
            Some(inner.parse()?)
        };

        input.parse::<Token![->]>()?;

        let result = input.parse::<syn::Ident>()?;
        if result != "Result" {
            return Err(syn::Error::new(result.span(), "expected `Result<T, E>`"));
        }

        input.parse::<Token![<]>()?;
        let ok = input.parse()?;
        input.parse::<Token![,]>()?;
        let err = input.parse()?;
        input.parse::<Token![>]>()?;

        Ok(Self {
            name,
            request,
            ok,
            err,
        })
    }
}

pub struct Names {
    pub request_ts: syn::Ident,
    pub response_ts: syn::Ident,
    pub reply_ts: syn::Ident,
}

impl Names {
    pub fn of(name: &syn::Ident) -> Self {
        Self {
            request_ts: format_ident!("{name}RequestTs"),
            response_ts: format_ident!("{name}ResponseTs"),
            reply_ts: format_ident!("{name}ReplyTs"),
        }
    }
}

impl RoutableDef {
    pub fn request(&self) -> TokenStream {
        match &self.request {
            Some(ty) => quote!(#ty),
            None => quote!(()),
        }
    }

    /// The marker type, its `Routable` impl, and the TypeScript names.
    pub fn define(&self) -> TokenStream {
        let Self { name, ok, err, .. } = self;
        let core = paths::core();
        let cfg_wasm = paths::cfg_wasm();
        let request = self.request();
        let names = Names::of(name);
        let Names {
            request_ts,
            response_ts,
            reply_ts,
        } = &names;

        quote! {
            pub struct #name;

            impl #core::Routable for #name {
                const NAME: &'static str = stringify!(#name);
                type Request = #request;
                type Response = Result<#ok, #err>;
            }

            #cfg_wasm
            #[::tsify::declare(large_number_types_as_bigints)]
            pub struct #request_ts(pub #request);

            #cfg_wasm
            #[::tsify::declare(large_number_types_as_bigints)]
            pub struct #response_ts(pub #ok);

            #cfg_wasm
            #[::tsify::declare(large_number_types_as_bigints)]
            pub struct #reply_ts(pub Result<#ok, #err>);
        }
    }

    /// A hidden `macro_rules!` holding this definition, so that
    /// `dispatch! { use Name; }` later in the same module (or a child module)
    /// can expand to `dispatch! { use Name(Req) -> Result<T, E>; }`.
    pub fn reuse_macro(&self) -> TokenStream {
        let Self {
            name,
            request,
            ok,
            err,
        } = self;
        let core = paths::core();
        let mac = reuse_macro_ident(name);

        quote! {
            #[doc(hidden)]
            #[allow(unused_macros)]
            macro_rules! #mac {
                () => {
                    #core::dispatch! { use #name(#request) -> Result<#ok, #err>; }
                };
            }
        }
    }
}

pub fn reuse_macro_ident(name: &syn::Ident) -> syn::Ident {
    format_ident!("__transit_routable_{name}")
}

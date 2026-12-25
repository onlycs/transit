//! `#[record]` and `#[oneof]`.

use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::Parser;

use crate::derives::{Derives, Uniffi};

/// The only option either attribute takes is `no_debug`.
fn derives_from_attr(attr: TokenStream) -> syn::Result<Derives> {
    let mut derives = Derives::new();

    if let Some(option) = syn::parse2::<Option<syn::Ident>>(attr)? {
        if option != "no_debug" {
            return Err(syn::Error::new(
                option.span(),
                "expected `no_debug` or nothing",
            ));
        }
        derives.debug = false;
    }

    Ok(derives)
}

pub fn record(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let mut derives = derives_from_attr(attr)?;
    derives.uniffi = Some(Uniffi::Record);
    let derives = derives.tokens();
    let mut item: syn::ItemStruct = syn::parse2(item)?;

    let syn::Fields::Named(named) = &mut item.fields else {
        return Err(syn::Error::new_spanned(
            &item,
            "#[record] needs a struct with named fields",
        ));
    };

    // Missing and `undefined` both mean `None` in the browser.
    for field in &mut named.named {
        if let syn::Type::Path(path) = &field.ty
            && path.path.segments.last().unwrap().ident == "Option"
        {
            field.attrs.extend(syn::Attribute::parse_outer.parse2(quote! {
                #[cfg_attr(target_family = "wasm", tsify(optional))]
                #[cfg_attr(target_family = "wasm", serde(default, skip_serializing_if = "Option::is_none"))]
            })?);
        }
    }

    Ok(quote! {
        #derives
        #item
    })
}

pub fn oneof(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let mut derives = derives_from_attr(attr)?;
    derives.uniffi = Some(Uniffi::Enum);
    let item: syn::ItemEnum = syn::parse2(item)?;

    let has_tuple = item
        .variants
        .iter()
        .any(|variant| matches!(variant.fields, syn::Fields::Unnamed(_)));

    derives.serde = Some(if has_tuple {
        quote!(tag = "tag", content = "value", rename_all = "snake_case")
    } else {
        quote!(tag = "tag", rename_all = "snake_case")
    });

    let derives = derives.tokens();

    Ok(quote! {
        #derives
        #item
    })
}

//! `#[constvar]`: a `const` that bindings can read, as a function.

use heck::ToSnakeCase;
use proc_macro2::TokenStream;
use quote::quote;

use crate::paths;

pub fn constvar(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let item: syn::ItemConst = syn::parse2(item)?;
    let cast = if attr.is_empty() {
        None
    } else {
        Some(syn::parse2::<syn::ExprCast>(attr)?)
    };

    let ident = &item.ident;
    let snake = syn::Ident::new(&ident.to_string().to_snake_case(), ident.span());
    let docs = item
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("doc"))
        .collect::<Vec<_>>();
    let wbg = paths::wasm_bindgen_attr();

    // `#[constvar(f as u64)]` exports `f(CONST)`; a `&str` exports a `String`.
    let (ret_ty, body): (syn::Type, TokenStream) = match (cast, &*item.ty) {
        (Some(syn::ExprCast { expr, ty, .. }), _) => (*ty, quote!(#expr(#ident))),
        (None, syn::Type::Reference(syn::TypeReference { elem, .. })) if matches!(&**elem, syn::Type::Path(p) if p.path.is_ident("str")) => {
            (
                syn::parse_quote!(::std::string::String),
                quote!(::std::string::ToString::to_string(#ident)),
            )
        }
        (None, ty) => (ty.clone(), quote!(#ident)),
    };

    Ok(quote! {
        #item

        #(#docs)*
        #[cfg(any(feature = "uniffi", target_family = "wasm"))]
        #[cfg_attr(target_family = "wasm", #wbg)]
        #[cfg_attr(feature = "uniffi", ::uniffi::export)]
        pub fn #snake() -> #ret_ty {
            #body
        }
    })
}

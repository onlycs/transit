//! `#[error_shard]`, `error!` and `#[core_error]`.

use itertools::{Either, Itertools};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    Token,
    parse::{Parse, ParseStream, Parser},
    punctuated::Punctuated,
    spanned::Spanned,
};

use crate::{
    derives::{Derives, Uniffi},
    paths, uniffi,
};

pub fn error_shard(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let snafu = paths::snafu();
    let record: syn::ItemStruct = syn::parse2(item)?;
    let ident = &record.ident;

    let derives = Derives {
        snafu: true,
        uniffi: Some(Uniffi::Record),
        ..Derives::new()
    }
    .tokens();
    let error_methods = uniffi::error_methods(ident);

    Ok(quote! {
        #derives
        #[snafu(visibility(pub))]
        #[snafu(display(#attr))]
        #record

        impl #ident {
            pub fn fail<T>(self) -> Result<T, #ident> {
                Err(self)
            }
        }

        impl #snafu::IntoError<#ident> for #ident {
            type Source = #snafu::NoneError;

            fn into_error(self, _: Self::Source) -> #ident {
                self
            }
        }

        #error_methods
    })
}

enum ErrorDef {
    Shard {
        name: syn::Ident,
        fmt: syn::LitStr,
        fields: Option<syn::FieldsNamed>,
    },
    Composed {
        name: syn::Ident,
        sum: Vec<syn::Type>,
    },
}

impl Parse for ErrorDef {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let name = input.parse()?;

        if input.parse::<Option<Token![=]>>()?.is_some() {
            let sum = Punctuated::<syn::Type, Token![|]>::parse_separated_nonempty(input)?;

            return Ok(Self::Composed {
                name,
                sum: sum.into_iter().collect(),
            });
        }

        let inner;
        syn::parenthesized!(inner in input);
        let fmt = inner.parse()?;

        let fields = if input.peek(syn::token::Brace) {
            let mut fields = input.parse::<syn::FieldsNamed>()?;
            for field in &mut fields.named {
                field.vis = syn::Visibility::Public(Token![pub](field.span()));
            }
            Some(fields)
        } else {
            None
        };

        Ok(Self::Shard { name, fmt, fields })
    }
}

pub fn error(input: TokenStream) -> syn::Result<TokenStream> {
    let defs = Punctuated::<ErrorDef, Token![;]>::parse_terminated.parse2(input)?;
    let core = paths::core();

    let (shards, composed): (Vec<_>, Vec<_>) = defs.into_iter().partition_map(|def| match def {
        ErrorDef::Shard { name, fmt, fields } => {
            let body = fields.map(|f| quote!(#f)).unwrap_or_else(|| quote!(;));

            Either::Left(quote! {
                #[#core::error_shard(#fmt)]
                pub struct #name #body
            })
        }
        ErrorDef::Composed { name, sum } => Either::Right((name, sum)),
    });

    let composed = composed
        .into_iter()
        .map(|(name, sum)| composed_error(&name, &sum))
        .collect::<syn::Result<Vec<_>>>()?;

    Ok(quote! {
        #(#shards)*
        #(#composed)*
    })
}

fn ident_of(ty: &syn::Type) -> syn::Result<&syn::Ident> {
    let syn::Type::Path(syn::TypePath { path, .. }) = ty else {
        return Err(syn::Error::new(ty.span(), "expected a named error type"));
    };

    let seg = path.segments.last().unwrap();

    if let syn::PathArguments::AngleBracketed(args) = &seg.arguments
        && let Some(inner) = args.args.iter().rev().find_map(|a| match a {
            syn::GenericArgument::Type(ty) => Some(ty),
            _ => None,
        })
    {
        ident_of(inner)
    } else {
        Ok(&seg.ident)
    }
}

fn composed_error(name: &syn::Ident, tys: &[syn::Type]) -> syn::Result<TokenStream> {
    let core = paths::core();
    let snafu = paths::snafu();

    let variants = tys.iter().map(ident_of).collect::<syn::Result<Vec<_>>>()?;

    let item: syn::ItemEnum = syn::parse_quote! {
        pub enum #name {
            #[snafu(display("{source}"))]
            InternalError { source: #core::InternalError },
            #(
                #[snafu(display("{source}"))]
                #variants { source: #tys },
            )*
        }
    };

    let derives = Derives {
        snafu: true,
        serde: Some(quote!(tag = "tag", rename_all = "snake_case")),
        uniffi: Some(Uniffi::Error),
        ..Derives::new()
    }
    .tokens();
    let error_methods = uniffi::error_methods(name);
    let callback_error = uniffi::callback_error(name);

    let cast_ident = format_ident!("{}Cast", name);
    let cast_private = format_ident!("__{}__private", name);

    Ok(quote! {
        #derives
        #[snafu(visibility(pub))]
        #[snafu(module)]
        #item

        impl From<#core::InternalError> for #name {
            fn from(source: #core::InternalError) -> Self {
                Self::InternalError { source }
            }
        }

        #(
            impl From<#tys> for #name {
                fn from(source: #tys) -> Self {
                    Self::#variants { source }
                }
            }
        )*

        impl #snafu::FromString for #name {
            type Source = #snafu::NoneError;

            fn with_source(_: Self::Source, message: String) -> Self {
                Self::InternalError { source: #core::InternalError { message } }
            }

            fn without_source(message: String) -> Self {
                Self::InternalError { source: #core::InternalError { message } }
            }
        }

        // `.context(NameCast)` turns this error into any error that has
        // every one of its parts.
        #[allow(non_snake_case)]
        mod #cast_private {
            pub enum #cast_ident<S> {
                #cast_ident,
                _Phantom(::std::convert::Infallible, ::std::marker::PhantomData<fn(S)>),
            }
        }

        pub use #cast_private::#cast_ident::#cast_ident;

        impl<E> #snafu::IntoError<E> for #cast_private::#cast_ident<E>
        where
            E: #(From<#tys>)+* + From<#core::InternalError> + #snafu::ErrorCompat + ::std::error::Error,
        {
            type Source = #name;

            #[track_caller]
            fn into_error(self, source: #name) -> E {
                source.cast::<E>()
            }
        }

        impl #name {
            pub fn cast<S>(self) -> S
            where
                S: #(From<#tys>)+* + From<#core::InternalError>,
            {
                match self {
                    #(Self::#variants { source } => <S as From<#tys>>::from(source),)*
                    Self::InternalError { source } => <S as From<#core::InternalError>>::from(source),
                }
            }
        }

        #error_methods
        #callback_error
    })
}

/// Internal: an error enum whose variants all get an implicit `location`.
pub fn core_error(item: TokenStream) -> syn::Result<TokenStream> {
    let snafu = paths::snafu();
    let mut item: syn::ItemEnum = syn::parse2(item)?;

    for variant in &mut item.variants {
        let span = variant.span();

        if let syn::Fields::Unit = variant.fields {
            variant.fields = syn::Fields::Named(syn::FieldsNamed {
                brace_token: syn::token::Brace(span),
                named: Punctuated::new(),
            });
        }

        let syn::Fields::Named(named) = &mut variant.fields else {
            return Err(syn::Error::new(
                span,
                "#[core_error] variants need named fields",
            ));
        };

        named.named.push(syn::Field::parse_named.parse2(quote! {
            #[cfg_attr(feature = "nightly", snafu(provide))]
            #[snafu(implicit)]
            location: #snafu::Location
        })?);
    }

    Ok(quote! {
        #[derive(Debug, #snafu::Snafu)]
        #[snafu(crate_root(#snafu))]
        #item
    })
}

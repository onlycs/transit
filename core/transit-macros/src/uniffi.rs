//! uniffi bindings for errors, `route!` and `dispatch!`.

use heck::ToSnakeCase;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};

use crate::{paths, routable::RoutableDef};

/// Exported `display()` and `report()` on an error type.
pub fn error_methods(ident: &syn::Ident) -> TokenStream {
    let cfg = paths::cfg_uniffi();
    let snafu = paths::snafu();

    quote! {
        #cfg
        #[::uniffi::export]
        impl #ident {
            pub fn display(&self) -> String {
                self.to_string()
            }

            pub fn report(&self) -> String {
                #snafu::Report::from_error(self).to_string()
            }
        }
    }
}

/// uniffi needs this before an error can come back from a foreign handler:
/// an exception the foreign side didn't declare becomes an internal error.
pub fn callback_error(ident: &syn::Ident) -> TokenStream {
    let cfg = paths::cfg_uniffi();
    let core = paths::core();

    quote! {
        #cfg
        impl From<::uniffi::UnexpectedUniFFICallbackError> for #ident {
            fn from(error: ::uniffi::UnexpectedUniFFICallbackError) -> Self {
                Self::from(#core::InternalError { message: error.reason })
            }
        }
    }
}

/// `route_<name>(transit, [request])` and the `NameFfiError` it fails with.
pub fn route(def: &RoutableDef) -> TokenStream {
    let RoutableDef {
        name,
        request,
        ok,
        err,
    } = def;
    let cfg = paths::cfg_uniffi();
    let ffi = paths::ffi();
    let snafu = paths::snafu();

    let function = format_ident!("route_{}", name.to_string().to_snake_case());
    let error_type = format_ident!("{name}FfiError");

    let (param, arg) = match request {
        Some(ty) => (quote!(request: #ty), quote!(request)),
        None => (quote!(), quote!(())),
    };

    quote! {
        #cfg
        #[derive(Debug, ::uniffi::Error)]
        pub enum #error_type {
            Protocol { source: #err },
            Transit { source: #ffi::TransitError },
        }

        #cfg
        impl ::std::fmt::Display for #error_type {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                match self {
                    Self::Protocol { source } => ::std::fmt::Display::fmt(source, f),
                    Self::Transit { source } => ::std::fmt::Display::fmt(source, f),
                }
            }
        }

        #cfg
        impl ::std::error::Error for #error_type {
            fn source(&self) -> Option<&(dyn ::std::error::Error + 'static)> {
                match self {
                    Self::Protocol { source } => Some(source),
                    Self::Transit { .. } => None,
                }
            }
        }

        #cfg
        #[::uniffi::export]
        impl #error_type {
            pub fn display(&self) -> String {
                self.to_string()
            }

            pub fn report(&self) -> String {
                match self {
                    Self::Protocol { source } => #snafu::Report::from_error(source).to_string(),
                    Self::Transit { source } => source.report.clone(),
                }
            }
        }

        #cfg
        #[::uniffi::export]
        pub async fn #function(client: &#ffi::Transit, #param) -> Result<#ok, #error_type> {
            match client.route::<#name>(#arg).await {
                Ok(Ok(it)) => Ok(it),
                Ok(Err(source)) => Err(#error_type::Protocol { source }),
                Err(source) => Err(#error_type::Transit { source }),
            }
        }
    }
}

/// `NameHandler`, a trait the foreign side implements, and
/// `on_<name>(transit, handler)` to register one, which returns the `NameTx`.
pub fn dispatch(def: &RoutableDef) -> TokenStream {
    let RoutableDef {
        name,
        request,
        ok,
        err,
    } = def;
    let cfg = paths::cfg_uniffi();
    let ffi = paths::ffi();

    let handler = format_ident!("{name}Handler");
    let tx = format_ident!("{name}Tx");
    let on = format_ident!("on_{}", name.to_string().to_snake_case());
    let off = format_ident!("off_{}", name.to_string().to_snake_case());

    let (param, closure_param, arg) = match request {
        Some(ty) => (
            quote!(request: #ty),
            quote!(request: #ty),
            quote!(request),
        ),
        None => (quote!(), quote!(_: ()), quote!()),
    };

    quote! {
        #cfg
        #[::uniffi::export(with_foreign)]
        #[::async_trait::async_trait]
        pub trait #handler: Send + Sync {
            async fn handle(&self, #param) -> Result<#ok, #err>;
        }

        #cfg
        #[::uniffi::export]
        pub async fn #on(client: &#ffi::Transit, handler: ::std::sync::Arc<dyn #handler>) -> #tx {
            client
                .dispatch::<#name, _, _>(move |#closure_param| {
                    let handler = ::std::sync::Arc::clone(&handler);
                    async move { handler.handle(#arg).await }
                })
                .await
        }

        #[doc = " Removes the handler `on_<name>` registered. The server can't call"]
        #[doc = " it any more."]
        #cfg
        #[::uniffi::export]
        pub async fn #off(client: &#ffi::Transit, tx: #tx) {
            client.dispatch_cancel(tx).await
        }
    }
}

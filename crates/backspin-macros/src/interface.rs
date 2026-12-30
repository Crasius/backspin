//! `#[interface("backspin.tags/1")]`: from `trait Tags` it makes
//!
//! - `struct Tags`, whose methods call whoever provides it, and
//! - `trait ProvideTags` with the same methods, for whoever does.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{FnArg, ItemTrait, LitStr, Pat, ReturnType, TraitItem, TraitItemFn};

pub(crate) fn write(name: &LitStr, input: &ItemTrait) -> syn::Result<TokenStream> {
    let (ident, vis) = (&input.ident, &input.vis);
    let docs: Vec<_> = input.attrs.iter().filter(|attr| attr.path().is_ident("doc")).collect();
    let provide = format_ident!("Provide{ident}");
    let mut own = Vec::new();
    let mut calls = Vec::new();
    let mut serves = Vec::new();
    for item in &input.items {
        let TraitItem::Fn(method) = item else {
            return Err(syn::Error::new_spanned(item, "an interface has methods only"));
        };
        if method.sig.asyncness.is_none() {
            let text = "a call to another add-on takes time: write `async fn`";
            return Err(syn::Error::new_spanned(&method.sig, text));
        }
        let (call, serve) = one(name, &provide, method)?;
        own.push(method);
        calls.push(call);
        serves.push(serve);
    }
    let provided = format!("What an add-on does for others as [`{ident}`].");
    Ok(quote! {
        #(#docs)*
        #[derive(Clone, Copy, Debug)]
        #vis struct #ident;

        impl #ident { #(#calls)* }

        impl ::backspin::interface::Interface for #ident {
            const NAME: &'static str = #name;
        }

        #[doc = #provided]
        #[allow(async_fn_in_trait, reason = "an add-on is one thread: nothing is ever sent")]
        #vis trait #provide: 'static { #(#own)* }

        impl<T: #provide> ::backspin::interface::Provide<T> for #ident {
            fn serve(
                this: ::std::rc::Rc<T>,
                asked: ::backspin::interface::Asked,
            ) -> ::core::option::Option<
                ::core::pin::Pin<::std::boxed::Box<
                    dyn ::core::future::Future<
                        Output = ::backspin::Result<::backspin::contract::Blob>,
                    >,
                >>,
            > {
                match asked.method.as_str() {
                    #(#serves)*
                    _ => ::core::option::Option::None,
                }
            }
        }
    })
}

fn one(
    name: &LitStr,
    provide: &syn::Ident,
    method: &TraitItemFn,
) -> syn::Result<(TokenStream, TokenStream)> {
    let docs = method.attrs.iter().filter(|attr| attr.path().is_ident("doc"));
    let ident = &method.sig.ident;
    let called = ident.to_string();
    let mut names = Vec::new();
    let mut types = Vec::new();
    for input in &method.sig.inputs {
        match input {
            FnArg::Receiver(_) => {}
            FnArg::Typed(own) => {
                let Pat::Ident(name) = &*own.pat else {
                    return Err(syn::Error::new_spanned(&own.pat, "give the argument a name"));
                };
                names.push(&name.ident);
                types.push(&*own.ty);
            }
        }
    }
    let output = match &method.sig.output {
        ReturnType::Default => {
            let text = "a call can fail: return `Result` or `Result<T>`";
            return Err(syn::Error::new_spanned(&method.sig, text));
        }
        ReturnType::Type(_, output) => output,
    };
    let shape = shape(&types, output);
    let call = quote! {
        #(#docs)*
        pub async fn #ident(&self, #(#names: #types),*) -> #output {
            ::backspin::interface::call(#name, #called, #shape, (#(#names,)*)).await
        }
    };
    let serve = quote! {
        #called => ::core::option::Option::Some(::std::boxed::Box::pin(async move {
            let (#(#names,)*): (#(#types,)*) = asked.read(#shape)?;
            ::backspin::interface::returned(#provide::#ident(&*this, #(#names),*).await)
        })),
    };
    Ok((call, serve))
}

/// The types of a method, or of a point, as one number, never 0: FNV-1a over how they are written.
pub(crate) fn shape(types: &[&syn::Type], output: &syn::Type) -> u64 {
    let words = quote!(#(#types,)* -> #output).to_string();
    let bytes = words.bytes().filter(|byte| !byte.is_ascii_whitespace());
    let hash = bytes.fold(0xcbf2_9ce4_8422_2325, |hash: u64, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    hash.max(1)
}

//! `#[data]`, `#[fact]` and `#[event]`: a type that can be kept and sent.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Item, LitStr};

/// What every kept type can do: be copied, printed, written and read.
fn kept(input: &Item) -> TokenStream {
    quote! {
        #[derive(
            ::core::clone::Clone,
            ::core::fmt::Debug,
            ::core::cmp::PartialEq,
            ::backspin::serde::Serialize,
            ::backspin::serde::Deserialize,
        )]
        #[serde(crate = "::backspin::serde")]
        #input
    }
}

fn ident(input: &Item) -> syn::Result<&syn::Ident> {
    match input {
        Item::Struct(own) => Ok(&own.ident),
        Item::Enum(own) => Ok(&own.ident),
        _ => Err(syn::Error::new_spanned(input, "this goes on a struct or an enum")),
    }
}

pub(crate) fn data(input: &Item) -> syn::Result<TokenStream> {
    ident(input)?;
    Ok(kept(input))
}

pub(crate) fn event(topic: Option<LitStr>, input: &Item) -> syn::Result<TokenStream> {
    let ident = ident(input)?;
    let Some(topic) = topic else {
        let text = "an event needs its topic: `#[event(\"my-add-on/what-happened\")]`";
        return Err(syn::Error::new_spanned(ident, text));
    };
    let kept = kept(input);
    Ok(quote! {
        #kept

        impl ::backspin::event::Event for #ident {
            const TOPIC: &'static str = #topic;
            fn read(data: &::backspin::contract::Blob) -> ::core::option::Option<Self> {
                ::backspin::contract::decode(&data.0).ok()
            }
            fn write(&self) -> ::backspin::contract::Blob {
                ::backspin::contract::Blob(::backspin::contract::encode(self))
            }
        }
    })
}

pub(crate) fn fact(name: Option<LitStr>, input: &Item) -> syn::Result<TokenStream> {
    let ident = ident(input)?;
    let name = name.map_or_else(|| ident.to_string().to_lowercase(), |name| name.value());
    let kept = kept(input);
    Ok(quote! {
        #kept

        impl ::backspin::clips::Fact for #ident {
            const NAME: &'static str = #name;
        }
    })
}

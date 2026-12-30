//! `#[point("league-of-legends.match-marks/1")]`: from `type MatchMarks = fn(MatchId) -> Vec<Mark>`
//! it makes `struct MatchMarks`, the name both sides use for the point.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{ItemType, LitStr, ReturnType, Type};

use crate::interface::shape;

pub(crate) fn write(name: &LitStr, input: &ItemType) -> syn::Result<TokenStream> {
    let says = "write what it is about and what each add-on gives: \
                `pub type MatchMarks = fn(MatchId) -> Vec<Mark>;`";
    let Type::BareFn(types) = &*input.ty else {
        return Err(syn::Error::new_spanned(&input.ty, says));
    };
    let (Some(about), 1, ReturnType::Type(_, value)) =
        (types.inputs.first(), types.inputs.len(), &types.output)
    else {
        return Err(syn::Error::new_spanned(&input.ty, says));
    };
    if !has_version(&name.value()) {
        let text = "a name has a version, so that a later one can be another: \
                    `league-of-legends.match-marks/1`";
        return Err(syn::Error::new_spanned(name, text));
    }
    let (ident, vis, about) = (&input.ident, &input.vis, &about.ty);
    let docs = input.attrs.iter().filter(|attr| attr.path().is_ident("doc"));
    let shape = shape(&[about], value);
    Ok(quote! {
        #(#docs)*
        #[derive(Clone, Copy, Debug)]
        #vis struct #ident;

        impl ::backspin::point::Point for #ident {
            const NAME: &'static str = #name;
            const SHAPE: u64 = #shape;
            type About = #about;
            type Value = #value;
        }
    })
}

fn has_version(name: &str) -> bool {
    let version = name.rsplit_once('/').map(|(_, version)| version);
    version.is_some_and(|own| own.parse::<u32>().is_ok_and(|own| own > 0))
}

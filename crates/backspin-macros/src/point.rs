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
    if !is_right(&name.value()) {
        let text = "a name has the name of an add-on, a word of its own and a version, so that a \
                    later one can be another: `league-of-legends.match-marks/1`";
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

/// The same rule as `Point::problem` of the contract, which the host goes by.
fn is_right(name: &str) -> bool {
    let is_letter = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    let is_word = |own: &str| !own.is_empty() && own.chars().all(is_letter);
    name.split_once('/').is_some_and(|(title, version)| {
        title.split('.').count() >= 2
            && title.split('.').all(is_word)
            && version.parse::<u32>().is_ok_and(|own| own > 0)
    })
}

#[cfg(test)]
mod tests {
    use proc_macro2::Span;
    use syn::{LitStr, parse_quote};

    use super::write;

    /// Regression: only the version was looked at, so an add-on that reads such a point never heard that
    /// nobody can give to it.
    #[test]
    fn a_name_the_host_would_refuse_does_not_compile() {
        let own = |name: &str| {
            write(
                &LitStr::new(name, Span::call_site()),
                &parse_quote!(
                    pub type Marks = fn(u8) -> u8;
                ),
            )
        };
        assert!(own("league-of-legends.match-marks/1").is_ok());
        for name in ["marks/1", "league.marks", "league.marks/0", "League.marks/1", "league./1"] {
            let error = own(name).err().map(|own| own.to_string());
            assert!(error.is_some_and(|own| own.contains("a word of its own")), "{name}");
        }
    }
}

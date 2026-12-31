//! `#[derive(Settings)]` and `#[derive(Choices)]`: the page of the settings from the struct.
//!
//! What the user reads stands in `locales/en.json` under the field's name ([`Words`]); where that
//! file has no settings it is the field's comment, the first line the name and the rest the hint. The
//! attribute `#[setting(..)]` says more: `default`, `range`, `step`, `unit`, `placeholder`,
//! `group`, `needs`, `per_game`, `hidden`, `folder`, `key`.

use proc_macro2::TokenStream;
use quote::quote;
use std::rc::Rc;
use syn::spanned::Spanned;

use syn::{
    Attribute, Data, DeriveInput, Expr, ExprLit, Field, Fields, Ident, Lit, LitStr, Meta, Type,
};

use crate::words::{self, English};

/// Where the words of a field or a variant come from.
///
/// When the file has settings it is `settings.<field>`, `choices.<enum>.<variant>` or `groups.<group>` of the
/// file: the name alone, or `{"name": "..", "hint": "..", "unit": "..", "placeholder": ".."}`.
struct Words {
    english: Option<Rc<English>>,
}

impl Words {
    fn of_this_crate(at: &Ident) -> syn::Result<Self> {
        let english = words::english().map_err(|error| syn::Error::new(at.span(), error))?;
        Ok(Self { english: english.filter(|english| english.has_settings()) })
    }

    /// The name and the hint of `key`, else of the comment on it.
    fn name_and_hint(
        &self,
        key: &str,
        own: &Ident,
        attrs: &[Attribute],
    ) -> syn::Result<(TokenStream, TokenStream)> {
        let Some(english) = &self.english else {
            let (label, hint) = commented(attrs);
            let label = if label.is_empty() { from_name(&own.to_string()) } else { label };
            return Ok((quote! { #label }, quote! { #hint }));
        };
        let wrong = |error| syn::Error::new(own.span(), error);
        let name = format!("{key}.name");
        let name = if english.has(&name) { &name } else { key };
        let hint = self.more(key, "hint").map_err(wrong)?;
        Ok((english.say(name).map_err(wrong)?, hint.unwrap_or_else(|| quote! { "" })))
    }

    /// One more word of `key`, when the file has it.
    fn more(&self, key: &str, what: &str) -> Result<Option<TokenStream>, String> {
        let key = format!("{key}.{what}");
        let english = self.english.as_ref().filter(|english| english.has(&key));
        english.map(|english| english.say(&key)).transpose()
    }

    /// The heading of a group: `groups.<group>`, else the word itself.
    fn group(&self, group: &LitStr) -> syn::Result<TokenStream> {
        let Some(english) = &self.english else { return Ok(quote! { #group }) };
        let said = english.say(&format!("groups.{}", group.value()));
        said.map_err(|error| syn::Error::new(group.span(), error))
    }
}

/// `ByItself` as `by_itself`, as keys are written.
fn as_key(name: &Ident) -> String {
    let mut key = String::new();
    for letter in name.to_string().chars() {
        if letter.is_uppercase() && !key.is_empty() {
            key.push('_');
        }
        key.extend(letter.to_lowercase());
    }
    key
}

/// The words of a doc comment: the first line, and the rest in one.
fn commented(attrs: &[Attribute]) -> (String, String) {
    let lines = attrs.iter().filter_map(|attr| {
        let Meta::NameValue(own) = &attr.meta else { return None };
        let Expr::Lit(ExprLit { lit: Lit::Str(text), .. }) = &own.value else { return None };
        own.path.is_ident("doc").then(|| text.value().trim().to_owned())
    });
    let mut lines = lines.filter(|line| !line.is_empty());
    let first = lines.next().unwrap_or_default();
    (first, lines.collect::<Vec<_>>().join(" "))
}

/// The name and the hint of a setting that is on no page.
fn unread() -> (TokenStream, TokenStream) {
    (quote! { "" }, quote! { "" })
}

/// `by_itself` as `By itself`, for a field without a comment.
fn from_name(name: &str) -> String {
    let mut label = name.replace('_', " ");
    if let Some(first) = label.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    label
}

#[derive(Default)]
struct Says {
    default: Option<Expr>,
    drawn: Vec<TokenStream>,
    /// Those of its words that stand here and can stand in the file too.
    words: Vec<Ident>,
    group: Option<LitStr>,
    needs: Option<String>,
    is_per_game: bool,
    is_hidden: bool,
    is_choice: bool,
}

fn said(field: &Field) -> syn::Result<Says> {
    let mut says = Says::default();
    for attr in field.attrs.iter().filter(|attr| attr.path().is_ident("setting")) {
        attr.parse_nested_meta(|meta| {
            let name = meta.path.get_ident().map_or_default(ToString::to_string);
            match name.as_str() {
                "default" => says.default = Some(meta.value()?.parse()?),
                "range" => {
                    let range: Expr = meta.value()?.parse()?;
                    says.drawn.push(quote! {
                        range: ::core::option::Option::Some({
                            let range = #range;
                            (f64::from(*range.start()), f64::from(*range.end()))
                        }),
                    });
                }
                "step" => {
                    let step: Expr = meta.value()?.parse()?;
                    says.drawn
                        .push(quote! { step: ::core::option::Option::Some(f64::from(#step)), });
                }
                "unit" => {
                    let unit: Lit = meta.value()?.parse()?;
                    says.words.extend(meta.path.get_ident().cloned());
                    says.drawn.push(quote! { unit: #unit, });
                }
                "placeholder" => {
                    let placeholder: Lit = meta.value()?.parse()?;
                    says.words.extend(meta.path.get_ident().cloned());
                    says.drawn.push(quote! { placeholder: #placeholder, });
                }
                "folder" => says.drawn.push(quote! { is_folder: true, }),
                "key" => says.drawn.push(quote! { is_key: true, }),
                "group" => says.group = Some(meta.value()?.parse()?),
                "needs" => says.needs = Some(meta.value()?.parse::<syn::LitStr>()?.value()),
                "per_game" => says.is_per_game = true,
                "hidden" => says.is_hidden = true,
                "choice" => says.is_choice = true,
                _ => {
                    return Err(meta.error(
                        "a setting knows: default, range, step, unit, placeholder, group, needs, \
                         per_game, hidden, choice, folder, key",
                    ));
                }
            }
            Ok(())
        })?;
    }
    Ok(says)
}

/// The last name of a type's path: `Secret` of `backspin::settings::Secret`.
fn last_name(ty: &Type) -> String {
    let Type::Path(path) = ty else { return String::new() };
    path.path.segments.last().map_or_default(|last| last.ident.to_string())
}

const DRAWN: &[&str] =
    &["bool", "String", "Secret", "u8", "u16", "u32", "u64", "usize", "i32", "i64", "f32", "f64"];

/// Takes what the language file says besides a field's name and hint.
fn takes_words(says: &mut Says, name: &syn::Ident, words: &Words) -> syn::Result<()> {
    for (what, own) in [("unit", quote! { unit }), ("placeholder", quote! { placeholder })] {
        let word = words.more(&format!("settings.{name}"), what);
        let Some(word) = word.map_err(|error| syn::Error::new(name.span(), error))? else {
            continue;
        };
        if let Some(here) = says.words.iter().find(|here| *here == what) {
            let text = format!(
                "`{what}` of `{name}` stands in locales/en.json too: say it there alone, where it can be \
                 translated"
            );
            return Err(syn::Error::new(here.span(), text));
        }
        says.drawn.push(quote! { #own: #word, });
    }
    Ok(())
}

pub(crate) fn derive(input: &DeriveInput) -> syn::Result<TokenStream> {
    let own = match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Named(fields) => &fields.named,
            _ => return Err(syn::Error::new_spanned(&input.ident, "settings have named fields")),
        },
        _ => return Err(syn::Error::new_spanned(&input.ident, "settings are a struct")),
    };
    let ident = &input.ident;
    let words = Words::of_this_crate(ident)?;
    let (mut fields, mut values, mut names, mut keys, mut types) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for field in own {
        let Some(name) = &field.ident else { continue };
        let (key, ty) = (name.to_string(), &field.ty);
        let place = format!("settings.{key}");
        let mut says = said(field)?;
        let read = (!says.is_hidden).then(|| words.name_and_hint(&place, name, &field.attrs));
        let (label, hint) = read.transpose()?.unwrap_or_else(unread);
        takes_words(&mut says, name, &words)?;
        let known = last_name(ty);
        let kind = if says.is_choice || !DRAWN.contains(&known.as_str()) {
            quote! { ::backspin::settings::draws::choice::<#ty>() }
        } else {
            let drawn = &says.drawn;
            quote! {
                <#ty as ::backspin::settings::draws::Draws>::kind(
                    &::backspin::settings::draws::Says { #(#drawn)* ..::core::default::Default::default() },
                )
            }
        };
        let group = says.group.as_ref().map(|group| words.group(group)).transpose()?;
        let group = group.unwrap_or_else(|| quote! { "" });
        let (per_game, hidden) = (says.is_per_game, says.is_hidden);
        let needs = says.needs.as_ref().map_or_else(
            || quote! { ::core::option::Option::None },
            |needs| quote! { ::core::option::Option::Some(#needs.to_owned()) },
        );
        fields.push(quote! {
            ::backspin::contract::package::Setting {
                key: #key.to_owned(),
                label: #label.to_owned(),
                hint: #hint.to_owned(),
                group: #group.to_owned(),
                kind: #kind,
                default: ::backspin::settings::shipped(&own.#name),
                is_per_game: #per_game,
                is_hidden: #hidden,
                needs: #needs,
            }
        });
        values.push(value(&known, &key, says.default.as_ref(), ty));
        names.push(name);
        keys.push(key);
        types.push(ty);
    }
    let travels = travels(ident, &names, &types);
    Ok(quote! {
        impl ::backspin::settings::Settings for #ident {
            fn fields() -> ::std::vec::Vec<::backspin::contract::package::Setting> {
                let own = <Self as ::backspin::settings::Settings>::unchanged();
                ::std::vec![#(#fields),*]
            }
            fn unchanged() -> Self {
                Self { #(#names: #values),* }
            }
        }

        impl ::core::default::Default for #ident {
            fn default() -> Self {
                <Self as ::backspin::settings::Settings>::unchanged()
            }
        }

        #travels
    })
}

/// How they are written and read. A value the user never changed is not in the file, so each has
/// the shipped one to fall back on.
fn travels(ident: &Ident, names: &[&Ident], types: &[&Type]) -> TokenStream {
    quote! {
        const _: () = {
            #[derive(::backspin::serde::Serialize)]
            #[serde(crate = "::backspin::serde")]
            struct Writes<'a> { #(#names: &'a #types),* }

            impl ::backspin::serde::Serialize for #ident {
                fn serialize<S: ::backspin::serde::Serializer>(
                    &self,
                    serializer: S,
                ) -> ::core::result::Result<S::Ok, S::Error> {
                    Writes { #(#names: &self.#names),* }.serialize(serializer)
                }
            }

            #[derive(::backspin::serde::Deserialize)]
            #[serde(crate = "::backspin::serde", default)]
            struct Reads { #(#names: ::core::option::Option<#types>),* }

            impl ::core::default::Default for Reads {
                fn default() -> Self {
                    Self { #(#names: ::core::option::Option::None),* }
                }
            }

            impl<'de> ::backspin::serde::Deserialize<'de> for #ident {
                fn deserialize<D: ::backspin::serde::Deserializer<'de>>(
                    deserializer: D,
                ) -> ::core::result::Result<Self, D::Error> {
                    let read = Reads::deserialize(deserializer)?;
                    let own = <Self as ::backspin::settings::Settings>::unchanged();
                    ::core::result::Result::Ok(Self { #(#names: read.#names.unwrap_or(own.#names)),* })
                }
            }
        };
    }
}

/// A field's shipped value.
fn value(known: &str, key: &str, default: Option<&Expr>, ty: &Type) -> TokenStream {
    if known == "Secret" {
        // The field's name is the secret's name.
        return quote! { ::backspin::settings::Secret::named(#key) };
    }
    match default {
        Some(own) if known == "String" => quote! { ::std::string::String::from(#own) },
        Some(own) => quote! { #own },
        None => quote! { <#ty as ::core::default::Default>::default() },
    }
}

pub(crate) fn derive_choices(input: &DeriveInput) -> syn::Result<TokenStream> {
    let Data::Enum(data) = &input.data else {
        return Err(syn::Error::new_spanned(&input.ident, "choices are an enum"));
    };
    let ident = &input.ident;
    let words = Words::of_this_crate(ident)?;
    let (mut names, mut labels, mut hints) = (Vec::new(), Vec::new(), Vec::new());
    let variants: Vec<_> = data.variants.iter().map(|variant| &variant.ident).collect();
    for variant in &data.variants {
        if !matches!(variant.fields, Fields::Unit) {
            return Err(syn::Error::new(variant.fields.span(), "a choice holds nothing"));
        }
        let name = variant.ident.to_string();
        let place = format!("choices.{}.{}", as_key(ident), as_key(&variant.ident));
        let (label, hint) = words.name_and_hint(&place, &variant.ident, &variant.attrs)?;
        labels.push(label);
        hints.push(hint);
        names.push(name);
    }
    Ok(quote! {
        impl ::backspin::settings::Choices for #ident {
            fn choices() -> ::std::vec::Vec<::backspin::contract::package::SettingChoice> {
                ::std::vec![#(::backspin::contract::package::SettingChoice {
                    value: #names.to_owned(),
                    label: #labels.to_owned(),
                    hint: #hints.to_owned(),
                }),*]
            }
        }

        impl ::backspin::serde::Serialize for #ident {
            fn serialize<S: ::backspin::serde::Serializer>(
                &self,
                serializer: S,
            ) -> ::core::result::Result<S::Ok, S::Error> {
                serializer.serialize_str(match self { #(Self::#variants => #names),* })
            }
        }

        impl<'de> ::backspin::serde::Deserialize<'de> for #ident {
            fn deserialize<D: ::backspin::serde::Deserializer<'de>>(
                deserializer: D,
            ) -> ::core::result::Result<Self, D::Error> {
                let name = <::std::string::String as ::backspin::serde::Deserialize>::deserialize(deserializer)?;
                match name.as_str() {
                    #(#names => ::core::result::Result::Ok(Self::#variants),)*
                    _ => ::core::result::Result::Err(::backspin::serde::de::Error::custom(
                        ::std::format!("no such choice: {name}"),
                    )),
                }
            }
        }
    })
}

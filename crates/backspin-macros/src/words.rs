//! `t!` and `text!`: a message of `locales/en.json`, looked up while the crate compiles. What does
//! not fit is an error at the key or at the value, with what there is instead.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use backspin_words::Message;
use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Expr, Ident, LitStr, Token};

/// The English words of the crate that is compiled.
pub(crate) struct English {
    file: PathBuf,
    messages: BTreeMap<String, String>,
}

/// A file as it was read, with the time it was changed last.
type Read = (Option<SystemTime>, Rc<English>);

thread_local! {
    /// The file as it was read last, so that a hundred calls read it once.
    static READ: RefCell<Option<Read>> = const { RefCell::new(None) };
}

fn env(name: &str) -> String {
    // Cargo sets both for the crate it compiles, whoever wrote the macro.
    std::env::var(name).unwrap_or_default()
}

/// `None` without a file: the crate says its words in the code.
pub(crate) fn english() -> Result<Option<Rc<English>>, String> {
    let file = Path::new(&env("CARGO_MANIFEST_DIR")).join("locales").join("en.json");
    let Ok(about) = std::fs::metadata(&file) else { return Ok(None) };
    let changed = about.modified().ok();
    READ.with_borrow_mut(|read| {
        if let Some((at, english)) = read
            && english.file == file
            && *at == changed
        {
            return Ok(Some(Rc::clone(english)));
        }
        let text = std::fs::read_to_string(&file)
            .map_err(|error| format!("locales/en.json does not read: {error}"))?;
        let messages = backspin_words::read(&text)
            .map_err(|error| format!("locales/en.json is no JSON: {error}"))?;
        let english = Rc::new(English { file, messages });
        *read = Some((changed, Rc::clone(&english)));
        Ok(Some(english))
    })
}

impl English {
    pub(crate) fn has(&self, key: &str) -> bool {
        self.messages.contains_key(key)
    }

    /// Whether it holds the words of settings, or only those the code says itself.
    pub(crate) fn has_settings(&self) -> bool {
        let is_of_settings =
            |key: &String| key.starts_with("settings.") || key.starts_with("choices.");
        self.messages.keys().any(is_of_settings)
    }

    fn message(&self, key: &str) -> Result<Message<'_>, String> {
        let Some(words) = self.messages.get(key) else { return Err(self.instead_of(key)) };
        Message::parse(words).map_err(|error| format!("`{key}` in locales/en.json: {error}"))
    }

    fn instead_of(&self, key: &str) -> String {
        let below = format!("{key}.");
        let mut parts = self.messages.keys().filter(|own| own.starts_with(&below)).peekable();
        if parts.peek().is_some() {
            let parts: Vec<_> = parts.take(4).map(|own| format!("`{own}`")).collect();
            return format!("`{key}` holds several messages: {}", parts.join(", "));
        }
        let near = self.messages.keys().map(|own| (steps(own, key), own)).min();
        match near {
            Some((steps, own)) if steps <= 2 + key.len() / 4 => {
                format!("locales/en.json has no `{key}`; it has `{own}`")
            }
            _ => format!("locales/en.json has no `{key}`"),
        }
    }

    /// The place of the message `key` for `backspin::words`.
    fn source(&self, key: &str, words: &str) -> TokenStream {
        let of = env("CARGO_PKG_NAME");
        let (file, folder) = (self.file.display().to_string(), env("CARGO_MANIFEST_DIR"));
        quote! {{
            // The compiler looks at this crate again when the file changes; nothing of it stays.
            const _: &str = ::core::include_str!(#file);
            static SOURCE: ::backspin::words::Source = ::backspin::words::Source {
                of: #of,
                #[cfg(not(target_arch = "wasm32"))]
                folder: #folder,
                key: #key,
                english: #words,
            };
            &SOURCE
        }}
    }

    /// The words of `key`, a message that takes no values, as a `&'static str`.
    pub(crate) fn say(&self, key: &str) -> Result<TokenStream, String> {
        let source = self.plain(key)?;
        Ok(quote! { ::backspin::words::say(#source) })
    }

    fn plain(&self, key: &str) -> Result<TokenStream, String> {
        let message = self.message(key)?;
        let Some(words) = message.words() else {
            return Err(format!("`{key}` takes {}", list(message.names())));
        };
        Ok(self.source(key, &words))
    }
}

/// How many letters lie between two keys.
fn steps(one: &str, other: &str) -> usize {
    let mut row: Vec<usize> = (0..=other.len()).collect();
    for (at, a) in one.bytes().enumerate() {
        let mut before = std::mem::replace(&mut row[0], at + 1);
        for (to, b) in other.bytes().enumerate() {
            let swapped = before + usize::from(a != b);
            before = row[to + 1];
            row[to + 1] = swapped.min(before + 1).min(row[to] + 1);
        }
    }
    row.last().copied().unwrap_or_default()
}

fn list<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    names.into_iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ")
}

/// `"key", count, folder = name`
pub(crate) struct Call {
    key: LitStr,
    values: Vec<(Ident, Expr)>,
}

impl Parse for Call {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let key = input.parse()?;
        if !input.is_empty() {
            input.parse::<Token![,]>()?;
        }
        let value = |input: ParseStream| {
            let name: Ident = input.parse()?;
            if input.peek(Token![=]) {
                input.parse::<Token![=]>()?;
                return Ok((name, input.parse()?));
            }
            if !input.is_empty() && !input.peek(Token![,]) {
                return Err(input.error("a value is a variable, or `name = what it is`"));
            }
            let own = syn::parse_quote!(#name);
            Ok((name, own))
        };
        let values = Punctuated::<_, Token![,]>::parse_terminated_with(input, value)?;
        Ok(Self { key, values: values.into_iter().collect() })
    }
}

fn of_this_crate(at: Span) -> syn::Result<Rc<English>> {
    let english = english().map_err(|error| syn::Error::new(at, error))?;
    english.ok_or_else(|| {
        let text =
            "there is no locales/en.json beside this crate's Cargo.toml: `{ \"key\": \"words\" }`";
        syn::Error::new(at, text)
    })
}

pub(crate) fn t(call: &Call) -> syn::Result<TokenStream> {
    said(&*of_this_crate(call.key.span())?, call)
}

fn said(english: &English, call: &Call) -> syn::Result<TokenStream> {
    let at = call.key.span();
    let key = call.key.value();
    let message = english.message(&key).map_err(|error| syn::Error::new(at, error))?;
    let names = message.names();
    let mut wrong: Option<syn::Error> = None;
    let mut says = |error: syn::Error| match &mut wrong {
        Some(wrong) => wrong.combine(error),
        None => wrong = Some(error),
    };
    for (name, _) in call.values.iter().filter(|(own, _)| !names.contains(&*own.to_string())) {
        let text = if names.is_empty() {
            format!("`{key}` takes no values")
        } else {
            format!("`{key}` takes no `{name}`; it takes {}", list(names.clone()))
        };
        says(syn::Error::new(name.span(), text));
    }
    let missing = names.iter().filter(|name| call.values.iter().all(|(own, _)| own != *name));
    let missing = list(missing.copied());
    if !missing.is_empty() {
        says(syn::Error::new(at, format!("`{key}` takes {missing} too")));
    }
    if let Some(wrong) = wrong {
        return Err(wrong);
    }
    if names.is_empty() {
        return english.say(&key).map_err(|error| syn::Error::new(at, error));
    }
    let source = english.source(&key, &english.messages[&key]);
    let values = call.values.iter().map(|(name, value)| {
        let name = name.to_string();
        quote! { (#name, ::backspin::words::AsValue::as_value(&(#value))) }
    });
    Ok(quote! { ::backspin::words::say_with(#source, &[#(#values),*]) })
}

pub(crate) fn text(key: &LitStr) -> syn::Result<TokenStream> {
    let source = of_this_crate(key.span())?.plain(&key.value());
    let source = source.map_err(|error| syn::Error::new(key.span(), error))?;
    Ok(quote! { ::backspin::words::Text(#source) })
}

pub(crate) fn message(key: &LitStr) -> syn::Result<TokenStream> {
    let english = of_this_crate(key.span())?;
    let key_text = key.value();
    english.message(&key_text).map_err(|error| syn::Error::new(key.span(), error))?;
    let source = english.source(&key_text, &english.messages[&key_text]);
    Ok(quote! { ::backspin::words::say(#source) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrong(call: &str) -> Vec<String> {
        let file = r#"{ "sent": "{count, plural, one {# clip} other {# clips}} sent to {place}",
                        "menu": { "add": "Add", "remove": "Remove" }, "broken": "{count" }"#;
        let messages = backspin_words::read(file).unwrap();
        let english = English { file: PathBuf::from("en.json"), messages };
        let call = syn::parse_str(call).unwrap();
        let errors = said(&english, &call).err().into_iter().flatten();
        errors.map(|error| error.to_string()).collect()
    }

    #[test]
    fn what_does_not_fit_is_said_with_what_there_is() {
        let none: [&str; 0] = [];
        assert_eq!(wrong(r#""sent", count = clips.len(), place"#), none);
        assert_eq!(wrong(r#""menu.add""#), none);
        assert_eq!(wrong(r#""menu.ad""#), ["locales/en.json has no `menu.ad`; it has `menu.add`"]);
        assert_eq!(wrong(r#""nothing.like.it""#), ["locales/en.json has no `nothing.like.it`"]);
        assert_eq!(
            wrong(r#""menu""#),
            ["`menu` holds several messages: `menu.add`, `menu.remove`"]
        );
        assert_eq!(
            wrong(r#""sent", cont = 3, place"#),
            ["`sent` takes no `cont`; it takes `count`, `place`", "`sent` takes `count` too"]
        );
        assert_eq!(wrong(r#""menu.add", place"#), ["`menu.add` takes no values"]);
        assert_eq!(
            wrong(r#""broken", count"#),
            ["`broken` in locales/en.json: `count` is not closed"]
        );
    }
}

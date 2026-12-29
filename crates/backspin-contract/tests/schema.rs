//! `contract.txt` is the whole contract on one page: every type that crosses, read from the source.
//! It is committed, so a review sees what a change does to add-ons that are already out there, and
//! nobody changes the contract by accident.
//!
//! Breaks nobody: a new field that may be left out; a new variant of what an add-on says, because
//! Backspin takes no package of a contract newer than its own; a new variant of what an add-on is
//! told, where the page says `(and whatever is newer)`: an add-on from before passes it over.
//! Whatever else changes a line needs a new [`backspin_contract::CONTRACT`].

use std::path::Path;

use quote::ToTokens;
use syn::{Attribute, Fields, Item};

#[test]
fn the_contract_is_what_the_page_says() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let page = root.join("contract.txt");
    let now = contract(&root.join("src"));
    if std::env::var_os("BACKSPIN_WRITE_CONTRACT").is_some() {
        std::fs::write(&page, &now).unwrap();
    }
    let committed = std::fs::read_to_string(&page).unwrap_or_default().replace("\r\n", "\n");
    let gone = lines_only_in(&committed, &now, '-');
    let new = lines_only_in(&now, &committed, '+');
    assert!(
        committed == now,
        "the contract changed:\n{gone}\n{new}\nIf that is meant, run this test once with \
         BACKSPIN_WRITE_CONTRACT=1 and commit contract.txt."
    );
}

fn lines_only_in(page: &str, other: &str, mark: char) -> String {
    let known: std::collections::BTreeSet<_> = other.lines().collect();
    let only = page.lines().filter(|line| !known.contains(line));
    only.map(|line| format!("{mark} {line}")).collect::<Vec<_>>().join("\n")
}

fn contract(src: &Path) -> String {
    let files = std::fs::read_dir(src).expect("the source is there");
    let mut files: Vec<_> = files.map(|own| own.expect("it can be read").path()).collect();
    files.retain(|file| file.extension().is_some_and(|ending| ending == "rs"));
    files.sort();
    let version = backspin_contract::CONTRACT;
    let head = format!("Contract {version}. Written by tests/schema.rs; `?` may be left out.\n");
    let parts = files.iter().map(|file| {
        let source = std::fs::read_to_string(file).expect("it is text");
        let source = syn::parse_file(&source).expect("it compiles");
        let types: String = source.items.iter().filter_map(described).collect();
        if types.is_empty() {
            return types;
        }
        format!("\n== {}\n{types}", file.file_stem().unwrap_or_default().display())
    });
    std::iter::once(head).chain(parts).collect()
}

/// A type that is written, in a few lines; nothing for everything else.
fn described(item: &Item) -> Option<String> {
    match item {
        Item::Struct(own) if crosses(&own.attrs) => {
            let has_default = says(&own.attrs, "default");
            Some(format!("{}{}\n", own.ident, fields(&own.fields, has_default, "\n  ")))
        }
        Item::Enum(own) if crosses(&own.attrs) => {
            let variants = own.variants.iter().map(|variant| {
                let rest =
                    if says(&variant.attrs, "other") { " (and whatever is newer)" } else { "" };
                format!("\n  | {}{}{rest}", variant.ident, fields(&variant.fields, false, " "))
            });
            let variants: String = variants.collect();
            Some(format!("{}{variants}\n", own.ident))
        }
        Item::Type(own) => Some(format!("{} = {}\n", own.ident, plain(&own.ty))),
        Item::Impl(own) => {
            let (_, name, _) = own.trait_.as_ref()?;
            let is_by_hand = name.segments.last()?.ident == "Serialize";
            is_by_hand.then(|| format!("{} is written by hand\n", plain(&own.self_ty)))
        }
        _ => None,
    }
}

fn fields(fields: &Fields, has_default: bool, before: &str) -> String {
    let each = fields.iter().map(|field| {
        let may_miss = if has_default || says(&field.attrs, "default") { "?" } else { "" };
        let inside = if says(&field.attrs, "flatten") { " (its fields stand here)" } else { "" };
        let ty = plain(&field.ty);
        match &field.ident {
            Some(name) => format!("{before}{name}{may_miss}: {ty}{inside}"),
            None => format!("{before}({ty})"),
        }
    });
    each.collect()
}

fn plain(tokens: &impl ToTokens) -> String {
    tokens.to_token_stream().to_string().replace(' ', "").replace(',', ", ")
}

fn crosses(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| attr.path().is_ident("derive") && holds(attr, "Serialize"))
}

fn says(attrs: &[Attribute], word: &str) -> bool {
    attrs.iter().any(|attr| attr.path().is_ident("serde") && holds(attr, word))
}

/// Whether `word` stands in the attribute as a word of its own.
fn holds(attr: &Attribute, word: &str) -> bool {
    let text = attr.meta.to_token_stream().to_string();
    text.split(|c: char| !c.is_alphanumeric() && c != '_').any(|own| own == word)
}

//! `contract.txt` is the whole contract on one page: every type that crosses, read from the source.
//! It is committed, so a review sees what a change does to add-ons that are already out there, and
//! nobody changes the contract by accident.
//!
//! Breaks nobody: a new field that may be left out; a new variant of what an add-on is told, where the
//! page says `(and whatever is newer)`: an add-on from before passes it over. Whatever else changes a
//! line needs a new [`backspin_contract::CONTRACT`], also a new word a package can say ([`WORDS`]):
//! Backspin takes no package of a contract newer than its own, and says so. In the part `storage` a
//! new [`backspin_contract::storage::STORAGE`], which touches no add-on that is none.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use quote::ToTokens;
use syn::{Attribute, Fields, Item, Type};

/// What a package says by names a Backspin from before may not know. The last is each icon's name.
const WORDS: [&str; 5] = ["Place", "Does", "Permission", "Film", "Icons"];

#[test]
fn the_contract_is_what_the_page_says() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let page = root.join("contract.txt");
    let now = contract(&root.join("src"));
    let before = std::fs::read_to_string(&page).unwrap_or_default().replace("\r\n", "\n");
    assert_eq!(
        changed_words(&before, &now),
        [""; 0],
        "a Backspin from before does not know these words of a package: raise CONTRACT in src/lib.rs"
    );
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

/// Those of [`WORDS`] that are not the same in both pages, though these are of one generation.
fn changed_words(before: &str, now: &str) -> Vec<&'static str> {
    if before.lines().next() != now.lines().next() {
        return Vec::new();
    }
    let of = |page: &str, name: &str| -> Vec<String> {
        let own = page.lines().skip_while(|line| *line != name).skip(1);
        own.take_while(|line| line.starts_with("  ")).map(str::to_owned).collect()
    };
    WORDS.into_iter().filter(|name| of(before, name) != of(now, name)).collect()
}

/// The page is renewed with one command, so the number would be forgotten.
#[test]
fn a_new_word_of_a_package_needs_a_new_generation() {
    let page = |generation: u32, places: &str| {
        format!("Contract {generation}.\n\n== place\nPlace\n  | Page{places}\nDoes\n  | Runs\n")
    };
    let grown = |generation| page(generation, "\n  | Shelf");
    assert_eq!(changed_words(&page(5, ""), &grown(5)), ["Place"]);
    assert_eq!(changed_words(&page(5, ""), &grown(6)), [""; 0]);
    let field = page(5, "").replace("== place", "== place\nBadge\n  text?: String");
    assert_eq!(changed_words(&page(5, ""), &field), [""; 0], "a field that may be left out");
}

fn lines_only_in(page: &str, other: &str, mark: char) -> String {
    let known: BTreeSet<_> = other.lines().collect();
    let only = page.lines().filter(|line| !known.contains(line));
    only.map(|line| format!("{mark} {line}")).collect::<Vec<_>>().join("\n")
}

/// Each topic of the contract by its name, in order: a file, or a folder with its `mod.rs` first.
fn sources(src: &Path) -> Vec<(String, Vec<Item>)> {
    let topic = |path: PathBuf| {
        let name = path.file_stem().unwrap_or_default().display().to_string();
        let mut files = if path.is_dir() { sorted(&path) } else { vec![path] };
        files.sort_by_key(|file| !file.ends_with("mod.rs"));
        files.retain(|file| file.extension().is_some_and(|ending| ending == "rs"));
        files.retain(|file| !file.ends_with("tests.rs"));
        let read = |file: PathBuf| {
            let source = std::fs::read_to_string(file).expect("it is text");
            syn::parse_file(&source).expect("it compiles").items
        };
        (name, files.into_iter().flat_map(read).collect())
    };
    sorted(src).into_iter().map(topic).collect()
}

fn sorted(folder: &Path) -> Vec<PathBuf> {
    let inside = std::fs::read_dir(folder).expect("the source is there");
    let mut inside: Vec<_> = inside.map(|own| own.expect("it can be read").path()).collect();
    inside.sort();
    inside
}

/// What an add-on is told grows while add-ons from before are still out there: every enum in it has
/// a case for what it does not know yet.
#[test]
fn whatever_an_add_on_is_told_can_grow() {
    let sources = sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"));
    let mut types = BTreeMap::new();
    for (module, items) in &sources {
        for item in items {
            if let Item::Struct(syn::ItemStruct { ident, .. })
            | Item::Enum(syn::ItemEnum { ident, .. }) = item
            {
                types.insert((module.as_str(), ident.to_string()), item);
            }
        }
    }
    let mut open = vec![("message", "ToAddon".to_owned()), ("op", "Answer".to_owned())];
    let mut seen = BTreeSet::new();
    let mut stuck = Vec::new();
    while let Some(own) = open.pop() {
        if !seen.insert(own.clone()) {
            continue;
        }
        let inside: Vec<&Type> = match types[&own] {
            Item::Struct(item) => item.fields.iter().map(|field| &field.ty).collect(),
            Item::Enum(item) => {
                // One that lies in packed rows has its own way to refuse.
                if crosses(&item.attrs)
                    && !item.variants.iter().any(|own| says(&own.attrs, "other"))
                {
                    stuck.push(own.1.clone());
                }
                item.variants.iter().flat_map(|own| &own.fields).map(|field| &field.ty).collect()
            }
            _ => Vec::new(),
        };
        for name in inside.into_iter().flat_map(names) {
            // The type of the module that is named, else of the same one, else the only one there is.
            let (module, name) = name;
            let of = |module: &str| types.keys().find(|own| own.0 == module && own.1 == name);
            let found = module.map_or_else(|| of(own.0), |module| of(&module));
            let found = found.or_else(|| types.keys().find(|own| own.1 == name));
            open.extend(found.cloned());
        }
    }
    assert!(seen.len() > 30, "it walks through what is told: {seen:?}");
    assert_eq!(stuck, [""; 0], "give each a last case `#[serde(other)] Newer`");
}

/// The types `ty` names, each with the module before it.
fn names(ty: &Type) -> Vec<(Option<String>, String)> {
    let text = ty.to_token_stream().to_string().replace(" :: ", "::");
    let paths = text.split(|c: char| !c.is_alphanumeric() && c != '_' && c != ':');
    let split = |path: &str| {
        let mut parts = path.rsplit("::");
        let name = parts.next()?.to_owned();
        Some((parts.next().map(str::to_owned), name)).filter(|own| !own.1.is_empty())
    };
    paths.filter_map(split).collect()
}

fn contract(src: &Path) -> String {
    let version = backspin_contract::CONTRACT;
    let head = format!("Contract {version}. Written by tests/schema.rs; `?` may be left out.\n");
    let parts = sources(src).into_iter().map(|(name, items)| {
        let types: String = items.iter().filter_map(described).collect();
        if types.is_empty() {
            return types;
        }
        let own = backspin_contract::storage::STORAGE;
        let own = if name == "storage" { &format!(", generation {own} of its own") } else { "" };
        format!("\n== {name}{own}\n{types}")
    });
    let icons = backspin_contract::icons::ALL.iter().map(|own| format!("\n  | {}", own.0));
    let icons = format!("\n== icons\nIcons{}\n", icons.collect::<String>());
    std::iter::once(head).chain(parts).chain([icons]).collect()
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
        let ty = plain(&field.ty);
        // Serde reads an `Option` that is not there as `None`.
        let is_option = field.ident.is_some() && ty.starts_with("Option<");
        let may_miss =
            if has_default || is_option || says(&field.attrs, "default") { "?" } else { "" };
        let inside = if says(&field.attrs, "flatten") { " (its fields stand here)" } else { "" };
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

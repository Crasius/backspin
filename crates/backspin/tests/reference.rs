//! `docs/addons/reference.md` is written from the code by this test, so it says what is there. After
//! a change run it once with `BACKSPIN_WRITE_REFERENCE=1` and commit the page.

#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use backspin::contract::area::{ALL, Gives, Side};
use quote::ToTokens;
use syn::{
    Attribute, FnArg, GenericArgument, Item, ItemImpl, PathArguments, Signature, TraitItem, Type,
    TypeParamBound, UseTree, Visibility,
};

/// What a beginner meets, in the order they meet it: the heading, the type, and the traits whose
/// methods it has besides its own.
const TYPES: [(&str, &str, &[&str]); 76] = [
    ("A place, after the line that adds it", "More", &[]),
    ("A page, after `app.page(..)`", "AddedPage", &[]),
    ("What follows a widget", "View", &[]),
    ("How a view, an area and a `when(..)` look", "Painted", &[]),
    ("The room of a view, and of a `when(..)` that is not of the hand", "Roomed", &[]),
    ("States, motion, hands, drag and drop, of a view and an area", "Alive", &[]),
    (
        "Words with a look of their own in a line: `text((piece(\"Ace\").strong(), \" on Mirage\"))`",
        "Piece",
        &[],
    ),
    ("What stands between things and around them: `.gap(..)`, `.pad(..)`", "Pads", &[]),
    ("How round something is: `.corners(..)`", "Corners", &[]),
    ("A ground that is no plain colour: `.fill(..)`", "Fill", &[]),
    ("How words are set: `.letters(..)`", "Letters", &[]),
    ("The letters themselves", "Face", &[]),
    ("Which way a `scroll` goes: `.scrolls(..)`", "Scrolls", &[]),
    ("A drawing: `drawing(..)`", "Drawing", &[]),
    ("A colour in it", "Color", &[]),
    ("A shape in it: `.shape(..)`", "Shape", &[]),
    ("The line around a shape", "Stroke", &[]),
    ("A part of a drawing with a look and hands: `.area(key, |own| ..)`", "Area", &[]),
    ("A line or an outline: `path(from)`", "Path", &[]),
    ("A key: `.on(Key::S.ctrl(), Self::save)`", "Key", &[]),
    ("What a hand did: `.on(Drag, Self::scrub)`", "HandAt", &[]),
    ("A number the user turns: `range(name, value, within)`", "Ranging", &[]),
    ("How the pointer turns it: `.by(..)`", "Turn", &[]),
    ("A place the user moves: `point(name, value, within)`", "Pointing", &[]),
    ("What was dropped: `.takes_items(says, Self::put)`", "Carried", &[]),
    ("On or off, in the app: `flag(name)`", "Flag", &[]),
    ("A number in the app: `value(name, now, within)`", "Number", &[]),
    ("Two numbers in the app: `place(name, now, within)`", "Position", &[]),
    ("Time that runs in the app: `clock(name, length)`", "Clock", &[]),
    ("A clip that plays: `player(clip)`", "Player", &[]),
    ("The pointer over a group: `pointer(name)`", "Pointer", &[]),
    ("What each of them can be asked, and `over.x()` too", "Read", &[]),
    ("A part with inputs, outputs and a state: `#[component]`", "Component", &[]),
    ("What it tells: `on_save: Output<String>`", "Output", &[]),
    ("A value of somebody else that it changes: `volume: Binding<f64>`", "Binding", &[]),
    ("What a component or the add-on remembers", "State", &[]),
    ("The same for good", "Saved", &[]),
    ("Values by a key, for good", "SavedMap", &[]),
    ("What is worked out once: `won: Memo<usize>`", "Memo", &[]),
    ("Work that goes on: `spawn(work)`", "Task", &[]),
    ("A clip", "Clip", &["ClipExt"]),
    ("Finding clips: `clips::find()`", "Find", &[]),
    ("A point in time", "Time", &["TimeExt"]),
    ("A length of time", "Span", &[]),
    ("A day", "Day", &[]),
    ("Which day of the week", "Weekday", &[]),
    ("What happened in a clip", "Moment", &[]),
    ("A card on the wall", "CardFace", &[]),
    ("A badge: `badge(icon)`", "Badge", &[]),
    ("Over a group on the wall", "Heading", &[]),
    ("On the timeline", "Mark", &[]),
    ("An entry in a menu: `entry(words, method)`", "Entry", &[]),
    ("A picture", "Picture", &[]),
    ("How long a change takes: `.eases(..)`", "Ease", &[]),
    ("A row to pick: `pick_action(key, words)`", "PickRow", &[]),
    ("A part of a board: `board_part((key, words), at, size, drawing)`", "BoardPart", &[]),
    ("What the wall shows: with `area::LIBRARY`", "OnWall", &[]),
    ("What belongs together on the wall: `.group(..)`", "Group", &[]),
    ("A run of a game: `app::running_games()`", "GameRun", &[]),
    ("Colours of your own: `app.theme(..)`", "Theme", &[]),
    ("What a colour says", "Tone", &[]),
    ("A request: `http::get(url)`", "Request", &[]),
    ("Its answer", "Reply", &[]),
    ("A password or a key: a field of the settings", "Secret", &[]),
    ("Work the user sees and can stop: `jobs::start(title)`", "Job", &[]),
    ("A new video: `media::compose(title)`", "Video", &[]),
    ("A clip for elsewhere: `media::portable(&clip)`", "Portable", &[]),
    ("The sound of a clip: `media::sound(&clip, track)`", "Sound", &[]),
    ("A file another device can fetch: `files::offer(file, title)`", "Offered", &[]),
    (
        "An error, and `.context(\"Could not read the match\")` on a result or an option",
        "Error",
        &["Context"],
    ),
    ("Why something failed", "FaultKind", &[]),
    ("What an add-on asks the user for: `app.may(..)`", "Permission", &[]),
    ("What a line about it is about: `app.rule(..)`", "Matter", &[]),
    ("A test: `TestApp::<MyAddon>::new()`", "TestApp", &[]),
    ("What it shows: `app.page(id)`", "Shown", &[]),
    ("What an output brought: `NoteRow::new(note).on_save(&saved)`", "Received", &[]),
];

/// What is picked from a few: the type, its file, and where it is asked for. In the order of the
/// alphabet.
const CHOICES: [(&str, &str, &str); 21] = [
    ("Align", "view/mod.rs", "`.align(..)`, across the way the children run"),
    ("Anchor", "drawing.rs", "which point of a drawing's words stands at their place"),
    ("Arrange", "view/arrange.rs", "`.arrange(..)`, on a place of your own"),
    ("Axis", "view/style.rs", "the way of `Fill`, `Scrolls` and `Turn`"),
    ("Column", "view/style.rs", "`.columns(..)` of a `grid` or a `table`"),
    ("Cursor", "view/style.rs", "`.cursor(..)`"),
    ("Curve", "view/live.rs", "`Ease`"),
    ("Dist", "view/style.rs", "`.gap(..)`, `.pad(..)`"),
    ("Hue", "drawing.rs", "`Color::Of(..)`"),
    ("Media", "op/media.rs", "in a test, what a request sent: `.file(\"file\")`"),
    ("Origin", "clip.rs", "`clip.origin`"),
    ("Phase", "view/hands.rs", "`HandAt`, of a drag"),
    ("Side", "view/hands.rs", "`.opens_at(..)`"),
    ("Sizing", "view/kind.rs", "how the user sizes a `BoardPart`"),
    ("Space", "view/mod.rs", "`.gap(..)`, `.pad(..)`"),
    ("Spot", "view/action.rs", "`Carried`, where it was dropped"),
    ("Spread", "view/style.rs", "`.spread(..)`, along the way the children run"),
    ("Target", "op/mod.rs", "`app::open(..)`"),
    ("Track", "op/media.rs", "`media::sound(..)`, `.tracks(..)`"),
    ("Walk", "view/hands.rs", "`walk(..)`"),
    ("SheetWidth", "view/sheet.rs", "`Sheet::width`"),
];

/// Names of the prelude nobody writes, or whose methods stand with the type they are for.
const UNSAID: [&str; 8] =
    ["ClipExt", "TimeExt", "Context", "Fact", "Condition", "IntoView", "Children", "Words"];

/// The modules whose functions an add-on calls; what each is for.
const MODULES: [(&str, &str); 12] = [
    ("lib", "Without a module before it"),
    ("view", "Widgets"),
    ("region", "Areas and regions, in a view"),
    ("app", "The app and the PC"),
    ("clips", "Clips"),
    ("recorder", "The recorder"),
    ("media", "Pictures, sound and new videos"),
    ("files", "Files, and other devices at home"),
    ("jobs", "Work that takes long"),
    ("sheet", "Dialogs"),
    ("settings", "Settings"),
    ("storage", "A place for clips: with `app.storage(..)`"),
];

const HEAD: &str = "\
# Reference

What you can call and the types you meet first, written from the code by a test. The editor shows \
the same words. Every place is a method of `Setup`: [places.md](places.md), or type `app.`.

Lengths of time are written `secs(3)`, `mins(5)`, `hours(24)` and `millis(250)`.
";

const EVENTS: &str = "\
## What happens

`app.on(Self::saved)` hears it, and the method takes it apart: \
`fn saved(&self, ClipSaved(clip): ClipSaved)`. Events of another add-on are its own structs with \
`#[event(\"..\")]`.";

const AREAS: &str = "\
## The areas of the app

What `app.beside(..)`, `app.wrap(..)` and `app.replace(..)` take first: [regions.md](regions.md). \
Every one can be wrapped.";

#[test]
fn the_reference_says_what_the_code_says() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let page = root.join("../../docs/addons/reference.md");
    let now = written(root);
    if std::env::var_os("BACKSPIN_WRITE_REFERENCE").is_some() {
        std::fs::write(&page, &now).unwrap();
    }
    let committed = std::fs::read_to_string(&page).unwrap_or_default().replace("\r\n", "\n");
    assert!(
        committed == now,
        "a type of the reference changed: run this test once with BACKSPIN_WRITE_REFERENCE=1 and \
         commit docs/addons/reference.md"
    );
}

/// Whoever imports the prelude sees these names in the editor, and a name no page says is one to guess at.
#[test]
fn every_name_of_the_prelude_is_on_a_page() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let pages = std::fs::read_dir(root.join("../../docs/addons")).unwrap();
    let pages: String = pages
        .map(|own| own.unwrap().path())
        .filter(|own| own.extension().is_some_and(|ending| ending == "md"))
        .map(|own| std::fs::read_to_string(own).unwrap())
        .collect();
    let said: BTreeSet<&str> =
        pages.split(|own: char| !(own.is_alphanumeric() || own == '_')).collect();
    let items = items_in(&root.join("src/lib.rs"));
    let prelude = items.iter().find_map(|item| match item {
        Item::Mod(own) if own.ident == "prelude" => own.content.as_ref(),
        _ => None,
    });
    let mut names = Vec::new();
    for item in &prelude.unwrap().1 {
        if let Item::Use(own) = item {
            named(&own.tree, &mut names);
        }
    }
    assert!(names.len() > 200, "{names:?}");
    names.retain(|own| !said.contains(own.as_str()) && !UNSAID.contains(&own.as_str()));
    assert!(
        names.is_empty(),
        "say what they are for in `TYPES`, `CHOICES` or on a page: {names:?}"
    );
}

/// The names a `use` brings.
fn named(tree: &UseTree, names: &mut Vec<String>) {
    match tree {
        UseTree::Path(own) => named(&own.tree, names),
        UseTree::Name(own) if own.ident != "self" => names.push(own.ident.to_string()),
        UseTree::Rename(own) => names.push(own.rename.to_string()),
        UseTree::Group(own) => own.items.iter().for_each(|own| named(own, names)),
        _ => {}
    }
}

fn written(root: &Path) -> String {
    let sdk = items_in(&root.join("src"));
    let mut all = items_in(&root.join("../backspin-contract/src"));
    all.extend(items_in(&root.join("src")));
    let mut page = HEAD.to_owned();
    for (module, heading) in MODULES {
        writeln!(page, "\n## {heading}").unwrap();
        table(&mut page, functions(root, module));
    }
    for (heading, name, traits) in TYPES {
        // A name of the SDK's own can be one of the contract too, which nobody sees.
        let items = if sdk.iter().any(|own| is_called(own, name)) { &sdk } else { &all };
        let (about, rows) = described(items, name, traits);
        writeln!(page, "\n## {heading}\n\n`{name}`: {about}").unwrap();
        if name == "Key" {
            writeln!(page, "\n{}", keys(root)).unwrap();
            continue;
        }
        assert!(!rows.is_empty(), "`{name}` is not there any more");
        table(&mut page, rows);
    }
    writeln!(page, "\n{EVENTS}").unwrap();
    table(&mut page, events(root));
    writeln!(page, "\n{}", choices(root)).unwrap();
    writeln!(page, "\n{AREAS}\n\n{}", areas(root)).unwrap();
    let icons = backspin::contract::icons::ALL.iter();
    let icons = icons.map(|icon| format!("`{}`", icon.0.to_uppercase())).collect::<Vec<_>>();
    let icons = icons.join(", ");
    writeln!(
        page,
        "\n## Icons\n\n`Icon::TROPHY` in the code, `icon = \"trophy\"` in `Cargo.toml`.\n\n{icons}"
    )
    .unwrap();
    page
}

/// A row for each type of [`CHOICES`] with what there is to pick.
fn choices(root: &Path) -> String {
    let mut page = "## What you pick from\n\n| | What there is | For |\n|---|---|---|\n".to_owned();
    for (name, file, about) in CHOICES {
        let items = items_in(&root.join("../backspin-contract/src").join(file));
        let (_, rows) = described(&items, name, &[]);
        let of_it = format!("{name}::");
        let variant = |(code, _): &(String, String)| {
            let own = code.strip_prefix(&of_it).filter(|own| own.starts_with(char::is_uppercase));
            own.map(|own| format!("`{own}`"))
        };
        let all: Vec<_> = rows.iter().filter_map(variant).collect();
        assert!(!all.is_empty(), "`{name}` is not in {file} any more");
        let name = if name == "SheetWidth" { "Width" } else { name };
        writeln!(page, "| `{name}::` | {} | {about} |", all.join(", ")).unwrap();
    }
    page.trim_end().to_owned()
}

/// A row for each event the SDK knows: the struct, or the name one of its macros makes it of, with the
/// words above it.
fn events(root: &Path) -> Vec<(String, String)> {
    let source = std::fs::read_to_string(root.join("src/services/event.rs")).unwrap();
    let mut said = String::new();
    let mut rows = Vec::new();
    for line in source.lines().map(str::trim) {
        if let Some(words) = line.strip_prefix("///") {
            said.push_str(words);
            continue;
        }
        let holds = |inside: &str| format!("({})", inside.trim_end_matches([';', ')']));
        let made = line.split_once(": ").filter(|_| line.ends_with(';'));
        let own = match (line.strip_prefix("pub struct "), made) {
            (Some(own), _) if own.starts_with(char::is_uppercase) => {
                own.split_once("(pub ").map(|(name, inside)| (name, holds(inside)))
            }
            (None, Some((name, topic))) if name.chars().all(char::is_alphanumeric) => {
                let inside = topic.split_once(" of ").map(|(_, inside)| holds(inside));
                Some((name, inside.unwrap_or_default()))
            }
            _ => None,
        };
        if let Some((name, inside)) = own.filter(|_| !said.is_empty()) {
            let words = said.split(". ").next().unwrap_or_default().trim().trim_end_matches('.');
            rows.push((format!("{name}{inside}"), format!("{}.", unlinked(words))));
        }
        if !line.starts_with('#') {
            said.clear();
        }
    }
    assert!(rows.len() >= 6, "{rows:?}");
    rows
}

/// A row for each area of the app: its constant, its name, and what it takes.
fn areas(root: &Path) -> String {
    let source = std::fs::read_to_string(root.join("src/area.rs")).unwrap();
    let consts =
        syn::parse_file(&source).unwrap().items.into_iter().filter_map(|item| match item {
            Item::Const(own) => Some((own.ident.to_string(), own.ty.to_token_stream().to_string())),
            _ => None,
        });
    let consts: Vec<(String, String)> = consts.collect();
    assert_eq!(consts.len(), ALL.len(), "each area has a constant");
    let mut page =
        "| `area::` | Name | About | Beside | Instead |\n|---|---|---|---|---|\n".to_owned();
    for own in ALL {
        let name = own.name.trim_start_matches("backspin/").to_uppercase().replace(['/', '-'], "_");
        assert!(consts.iter().any(|(own, _)| *own == name), "`area::{name}` is missing");
        let about = match own.gives {
            Gives::Nothing => "",
            Gives::Game => "`&str`",
            Gives::Clip => "`&Clip`",
            Gives::Clips => "`&[Clip]`",
            Gives::Wall => "`&OnWall`",
        };
        let beside = match own.beside {
            None => "",
            Some(Side::Above) => "above",
            Some(Side::Below) => "below",
            Some(Side::InLine) => "in its row",
        };
        let instead = if own.is_replaced { "yes" } else { "" };
        writeln!(page, "| `{name}` | `{}` | {about} | {beside} | {instead} |", own.name).unwrap();
    }
    page.trim_end().to_owned()
}

/// The names of the keys, which a macro makes, with the methods of one.
fn keys(root: &Path) -> String {
    let source = std::fs::read_to_string(root.join("src/view/hands.rs")).unwrap();
    let list = source.split("\nkeys! {").nth(1).and_then(|own| own.split("\n}").next()).unwrap();
    let names = list.split_whitespace().filter(|own| !own.starts_with('"'));
    let names: Vec<String> = names.map(|own| format!("`Key::{own}`")).collect();
    let held =
        "`.ctrl()`, `.shift()` and `.alt()` ask for the keys held with it, `.alone()` for none.";
    format!("{}\n\n{held}", names.join(", "))
}

/// Everything a file declares, or a folder with those in it: `mod.rs` first, the others by name.
fn items_in(place: &Path) -> Vec<Item> {
    if place.is_file() {
        let source = std::fs::read_to_string(place).expect("it is text");
        return syn::parse_file(&source).expect("it compiles").items;
    }
    let inside = std::fs::read_dir(place).expect("the source is there");
    let mut inside: Vec<_> = inside.map(|own| own.expect("it can be read").path()).collect();
    inside.retain(|own| own.is_dir() || own.extension().is_some_and(|ending| ending == "rs"));
    inside.sort_by_key(|own| (!own.ends_with("mod.rs"), own.clone()));
    inside.iter().flat_map(|own| items_in(own)).collect()
}

fn table(page: &mut String, rows: Vec<(String, String)>) {
    page.push_str("\n| | |\n|---|---|\n");
    for (code, words) in rows {
        writeln!(page, "| `{}` | {} |", code.replace('|', "\\|"), words.replace('|', "\\|"))
            .unwrap();
    }
}

/// A row for each function of a module.
fn functions(root: &Path, module: &str) -> Vec<(String, String)> {
    let places = ["src", "src/services", "src/others"].map(|folder| root.join(folder).join(module));
    let place = places.into_iter().find(|own| own.is_dir() || own.with_extension("rs").is_file());
    let place = place.expect("the module is there");
    let items = items_in(&if place.is_dir() { place } else { place.with_extension("rs") });
    let rows = items.iter().filter_map(|item| match item {
        Item::Fn(own) if is_open(&own.vis) && !is_hidden(&own.attrs) => {
            // The prelude has these by their own names.
            let code = called(&own.sig, module);
            let code = code.replace("settings::", "").replace("view::clips(", "clip_grid(");
            let code = code.replace("view::", "").replace("lib::", "");
            Some((code, first(&own.attrs)))
        }
        _ => None,
    });
    rows.collect()
}

/// Whether this declares the type.
fn is_called(own: &Item, name: &str) -> bool {
    match own {
        Item::Struct(own) => own.ident == name,
        Item::Enum(own) => own.ident == name,
        Item::Trait(own) => own.ident == name,
        _ => false,
    }
}

/// What is said about a type, and a row for each of its parts and methods.
fn described(items: &[Item], name: &str, traits: &[&str]) -> (String, Vec<(String, String)>) {
    let mut about = String::new();
    let mut rows = Vec::new();
    for item in items {
        match item {
            Item::Struct(own) if own.ident == name => {
                about = whole(&own.attrs);
                for field in own.fields.iter().filter(|field| is_open(&field.vis)) {
                    if let Some(ident) = &field.ident {
                        rows.push((format!("{ident}: {}", plain(&field.ty)), first(&field.attrs)));
                    }
                }
            }
            Item::Enum(own) if own.ident == name => {
                about = whole(&own.attrs);
                let variants = own.variants.iter().filter(|variant| variant.ident != "Newer");
                rows.extend(variants.map(|variant| {
                    let is_named = matches!(variant.fields, syn::Fields::Named(_));
                    let field = |field: &syn::Field| match &field.ident {
                        Some(name) => format!("{name}: {}", plain(&field.ty)),
                        None => plain(&field.ty),
                    };
                    let inside: Vec<_> = variant.fields.iter().map(field).collect();
                    let inside = match inside.join(", ") {
                        none if none.is_empty() => none,
                        inside if is_named => format!(" {{ {inside} }}"),
                        inside => format!("({inside})"),
                    };
                    (format!("{name}::{}{inside}", variant.ident), first(&variant.attrs))
                }));
            }
            Item::Trait(own) if own.ident == name => about = whole(&own.attrs),
            _ => {}
        }
    }
    for item in items {
        match item {
            // What a permission does is the host's business.
            Item::Impl(own) if own.trait_.is_none() && is_of(own, name) && name != "Permission" => {
                rows.extend(own.items.iter().filter_map(|item| match item {
                    syn::ImplItem::Fn(own) if is_open(&own.vis) && !is_hidden(&own.attrs) => {
                        Some((called(&own.sig, name), first(&own.attrs)))
                    }
                    syn::ImplItem::Const(own) if is_open(&own.vis) && !is_hidden(&own.attrs) => {
                        Some((format!("{name}::{}", own.ident), first(&own.attrs)))
                    }
                    _ => None,
                }));
            }
            Item::Trait(own) if own.ident == name || traits.iter().any(|one| own.ident == one) => {
                for item in &own.items {
                    if let TraitItem::Fn(own) = item
                        && !is_hidden(&own.attrs)
                    {
                        rows.push((called(&own.sig, name), first(&own.attrs)));
                    }
                }
            }
            _ => {}
        }
    }
    (about, rows)
}

fn is_open(vis: &Visibility) -> bool {
    matches!(vis, Visibility::Public(_))
}

fn is_of(own: &ItemImpl, name: &str) -> bool {
    matches!(&*own.self_ty, Type::Path(own)
        if own.path.segments.last().is_some_and(|last| last.ident == name))
}

fn is_hidden(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| attr.meta.to_token_stream().to_string().contains("hidden"))
}

/// `.line(line: impl Into<String>) -> Self` as it is called.
fn called(own: &Signature, name: &str) -> String {
    let has_self = own.inputs.iter().any(|input| matches!(input, FnArg::Receiver(_)));
    let inputs = own.inputs.iter().filter_map(|input| match input {
        FnArg::Typed(own) => {
            let named = || format!("{}: {}", plain(&own.pat), plain(&own.ty));
            Some(what_is_written(&own.ty).unwrap_or_else(named))
        }
        FnArg::Receiver(_) => None,
    });
    let inputs = inputs.collect::<Vec<_>>().join(", ");
    let before = if has_self { ".".to_owned() } else { format!("{name}::") };
    let after = match &own.output {
        syn::ReturnType::Type(_, ty) if plain(ty) != "Self" => {
            format!(" -> {}", what_is_written(ty).unwrap_or_else(|| plain(ty)))
        }
        _ => String::new(),
    };
    let waits = if own.asyncness.is_some() { ".await" } else { "" };
    format!("{before}{}({inputs}){waits}{after}", own.ident)
}

/// What stands where a trait is asked for that nobody writes by its name: `a handler that gets
/// String` for `impl Hears<T, String, M>`.
fn what_is_written(asked: &Type) -> Option<String> {
    let Type::ImplTrait(own) = asked else { return None };
    let Some(TypeParamBound::Trait(own)) = own.bounds.first() else { return None };
    let last = own.path.segments.last()?;
    let PathArguments::AngleBracketed(inside) = &last.arguments else { return None };
    Some(match last.ident.to_string().as_str() {
        "Action" | "Hears" => {
            let Some(GenericArgument::Type(brings)) = inside.args.get(1) else { return None };
            match plain(brings).as_str() {
                "()" => "a handler".to_owned(),
                "V" | "A" => "a handler that gets the value".to_owned(),
                "G::Brings" => "a handler that gets what the trigger brings".to_owned(),
                brings => format!("a handler that gets {brings}"),
            }
        }
        "Fills" => "a method that returns bool".to_owned(),
        "Lists" => "a method that returns the clips".to_owned(),
        "Arranges" => "an Arrange, or a method that gets Parts".to_owned(),
        _ => return None,
    })
}

fn plain(tokens: &impl ToTokens) -> String {
    let mut text = tokens.to_token_stream().to_string();
    for (from, to) in [
        (" :: ", "::"),
        (" < ", "<"),
        (" >", ">"),
        ("< ", "<"),
        ("& ", "&"),
        (" ,", ","),
        (" (", "("),
        ("( ", "("),
        (" )", ")"),
        ("=(", "= ("),
        (" ; ", "; "),
    ] {
        text = text.replace(from, to);
    }
    short(&text)
}

/// The names of a type as an add-on writes them: without the way through this crate, which leads nowhere there.
fn short(text: &str) -> String {
    let mut parts = text.split("crate::");
    let first = parts.next().unwrap_or_default().to_owned();
    parts.fold(first, |mut out, mut part| {
        while let Some((module, rest)) = part.split_once("::")
            && module.chars().all(|own| own.is_ascii_lowercase() || own == '_')
        {
            part = rest;
        }
        out.push_str(part);
        out
    })
}

/// Everything said about something, as one paragraph, without its examples and what leads to them.
fn whole(attrs: &[Attribute]) -> String {
    let lines = attrs.iter().filter_map(|attr| match &attr.meta {
        syn::Meta::NameValue(own) if own.path.is_ident("doc") => match &own.value {
            syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(line), .. }) => Some(line.value()),
            _ => None,
        },
        _ => None,
    });
    let mut is_code = false;
    let mut paragraphs = vec![Vec::new()];
    for line in lines {
        let line = line.trim().to_owned();
        if line.starts_with("```") {
            is_code = !is_code;
            let leads = |own: &mut Vec<String>| own.last().is_none_or(|own| own.ends_with(':'));
            if is_code && paragraphs.len() > 1 {
                while paragraphs.len() > 1 && paragraphs.last_mut().is_some_and(leads) {
                    paragraphs.pop();
                }
                paragraphs.push(Vec::new());
            }
        } else if !is_code && line.is_empty() {
            paragraphs.push(Vec::new());
        } else if !is_code {
            paragraphs.last_mut().expect("there is one").push(line);
        }
    }
    unlinked(&paragraphs.concat().join(" "))
}

/// Its first sentence.
fn first(attrs: &[Attribute]) -> String {
    let whole = whole(attrs);
    let end = whole.match_indices(". ").map(|(at, _)| at + 1).next();
    end.map_or(whole.clone(), |end| whole[..end].to_owned())
}

/// Links as their words alone, without the way to the type in front: the page has nowhere to lead.
fn unlinked(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("[`") {
        let Some(end) = rest[at..].find("`]") else { break };
        out.push_str(&rest[..at]);
        out.push_str(&rest[at + 1..=at + end]);
        rest = &rest[at + end + 2..];
        if let Some(link) = rest.strip_prefix('(') {
            rest = link.split_once(')').map_or("", |(_, after)| after);
        }
    }
    (out + rest).replace("`mod@crate::", "`").replace("`crate::", "`").replace("`super::", "`")
}

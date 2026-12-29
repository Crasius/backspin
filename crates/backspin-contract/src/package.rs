//! An add-on as a package, before any of its code runs.
//!
//! ```text
//! addons/<id>/
//!   addon.json      this module: written by `backspin pack`, never by hand
//!   addon.wasm      the code; absent for a theme or a game the screen rules alone read
//!   pictures/ game/
//!   locales/        what its code says in other languages, a file for each: [`crate::op::Messages`]
//! ```
//!
//! `pack` builds the add-on, sends it [`crate::message::ToAddon::Setup`] and writes down what
//! it answered ([`Setup`]). So the app can draw its entries, the recorder can know its game and
//! the user can read what it may do, all without starting it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::place::{Contribution, Place};
use crate::view::Icon;
use crate::{icons, is_default, keys, name_of};

/// What makes a folder a package.
pub const PACKAGE_FILE: &str = "addon.json";
/// Its code, and the same compiled for this kind of PC.
pub const CODE_FILE: &str = "addon.wasm";
pub const COMPILED_FILE: &str = "addon.cwasm";

/// Whether `id` can name an add-on: words of small letters and digits with `-` between them, at
/// most 48 characters, and no name Windows keeps for a device. It is then safe as a folder, a
/// file and a part of a name.
pub fn is_id(id: &str) -> bool {
    let is_word = |word: &str| {
        !word.is_empty() && word.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    };
    let is_device = matches!(id, "con" | "prn" | "aux" | "nul")
        || id.len() == 4
            && (id.starts_with("com") || id.starts_with("lpt"))
            && id.ends_with(|c: char| c.is_ascii_digit());
    id.len() <= 48 && id.split('-').all(is_word) && !is_device
}

/// Whether `host` is a host's name, or its address in numbers, in the one way it is written here:
/// small letters, no dot at its end.
pub(crate) fn is_host(host: &str) -> bool {
    let is_letter =
        |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_');
    let is_label = |own: &str| (1..=63).contains(&own.len()) && own.bytes().all(is_letter);
    host.len() <= 253 && host.split('.').all(is_label)
}

/// Whether `path` is one of plain names, each as the user would read it: no way up, and no second
/// spelling of another folder (`Name.`, `NAME~1`).
fn is_folder(path: &str) -> bool {
    let is_letter = |c: char| c.is_alphanumeric() || " -_.,&'()+".contains(c);
    let is_name =
        |own: &str| !own.is_empty() && !own.ends_with(['.', ' ']) && own.chars().all(is_letter);
    path.split(['/', '\\']).all(is_name)
}

/// `addon.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Package {
    /// The folder's name too: small letters, digits and `-`.
    pub id: String,
    pub name: String,
    pub version: String,
    /// The generation of the contract it was built with ([`crate::CONTRACT`]).
    pub contract: u32,
    /// What it is good for, in one sentence.
    pub description: String,
    pub author: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<Icon>,
    /// Whether it has code.
    pub has_code: bool,
    #[serde(flatten)]
    pub setup: Setup,
    /// The words of this file in other languages, by the language and by what they stand for:
    /// `{"de": {"name": "Sammlungen", "contributions.page.title": "Sammlungen"}}`. The app shows
    /// them while the add-on does not run. What is not here is said in English.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub translations: BTreeMap<String, BTreeMap<String, String>>,
}

impl Package {
    /// As a user of the language `tag` reads it.
    #[must_use]
    pub fn in_language(&self, tag: &str) -> Self {
        let mut own = Self { translations: BTreeMap::new(), ..self.clone() };
        if let Some(words) = self.translations.get(tag) {
            own.each_word(&mut |place, own| {
                if let Some(word) = words.get(place) {
                    own.clone_from(word);
                }
            });
        }
        own
    }

    /// Takes its words in the language `tag` from `said`, the same package as it says it there.
    /// An error when that is not the same package.
    pub fn learns(&mut self, tag: &str, mut said: Self) -> Result<(), String> {
        let mut theirs = Vec::new();
        said.each_word(&mut |_, word| theirs.push(word.clone()));
        let mut theirs = theirs.into_iter();
        let mut words = BTreeMap::new();
        let mut is_whole = true;
        self.each_word(&mut |place, own| match theirs.next() {
            Some(word) if word != *own => {
                words.insert(place.to_owned(), word);
            }
            Some(_) => {}
            None => is_whole = false,
        });
        if !is_whole || theirs.next().is_some() {
            return Err(format!("`setup` adds other things in the language `{tag}`"));
        }
        if !words.is_empty() {
            self.translations.insert(tag.to_owned(), words);
        }
        Ok(())
    }

    /// Calls `each` with every word a user reads here and the place it stands in.
    fn each_word(&mut self, each: &mut dyn FnMut(&str, &mut String)) {
        // What is empty has no word in any language.
        let mut each = |place: &str, word: &mut String| {
            if !word.is_empty() {
                each(place, word);
            }
        };
        each("name", &mut self.name);
        each("description", &mut self.description);
        for own in &mut self.setup.contributions {
            let place = format!("contributions.{}", own.id);
            each(&format!("{place}.title"), &mut own.title);
            if let Some(submenu) = &mut own.submenu {
                each(&format!("{place}.submenu"), submenu);
            }
        }
        for (at, wish) in self.setup.permissions.iter_mut().enumerate() {
            each(&format!("permissions.{at}.reason"), &mut wish.reason);
        }
        for own in &mut self.setup.settings {
            let place = format!("settings.{}", own.key);
            each(&format!("{place}.label"), &mut own.label);
            each(&format!("{place}.hint"), &mut own.hint);
            each(&format!("{place}.group"), &mut own.group);
            match &mut own.kind {
                SettingKind::Number { unit, .. } => each(&format!("{place}.unit"), unit),
                SettingKind::Text { placeholder } | SettingKind::Secret { placeholder } => {
                    each(&format!("{place}.placeholder"), placeholder);
                }
                SettingKind::Choice { choices } => {
                    for choice in choices {
                        let place = format!("{place}.{}", choice.value);
                        each(&format!("{place}.label"), &mut choice.label);
                        each(&format!("{place}.hint"), &mut choice.hint);
                    }
                }
                SettingKind::Switch | SettingKind::Folder | SettingKind::Key => {}
            }
        }
        if let Some(theme) = &mut self.setup.theme {
            each("theme.name", &mut theme.name);
        }
    }
}

/// What an add-on says about itself when it is set up.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    pub contributions: Vec<Contribution>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub permissions: Vec<Wish>,
    /// The topics it listens to.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub listens: Vec<String>,
    /// The interfaces it provides, `backspin.tags/1`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub provides: Vec<String>,
    /// The interfaces it cannot work without.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<String>,
    /// The settings the app draws for it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<Setting>,
    /// The regions it opens to others.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<String>,
    /// Whether it works while no window is open and no game of it runs.
    #[serde(skip_serializing_if = "is_default")]
    pub works_in_background: bool,
    /// Whether it is on until the user says otherwise: it brings something Backspin did before it
    /// had add-ons. Honoured only for one that ships with Backspin.
    #[serde(skip_serializing_if = "is_default")]
    pub on_at_first: bool,
    /// The games it brings, each as the JSON `bsp-integration` reads.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub games: Vec<String>,
    /// Colours and corners the user can pick for the whole app.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<Theme>,
    /// Colours of the add-on's own surfaces: its pages, its sheets and its panels beside the
    /// player. The corners stay the app's, and so does everything of the add-on that stands among
    /// the app's own things: cards, menus, headings, settings. The user can switch it off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look: Option<Theme>,
}

impl Setup {
    /// What is wrong with it, a sentence for each. `pack` and a test refuse it with these, and so
    /// does whoever reads a package: nobody has to have made it with `pack`.
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let mut ids = std::collections::BTreeSet::new();
        for own in &self.contributions {
            problems.extend(no_id(&own.id));
            problems.extend(own.action.as_deref().and_then(no_id));
            if !ids.insert(&own.id) {
                problems.push(format!(
                    "two things are called `{}`: give one of them another name with `.id(\"..\")`",
                    own.id
                ));
            }
        }
        for icon in self.contributions.iter().filter_map(|own| own.icon.as_ref()) {
            if !icons::ALL.contains(icon) {
                problems.push(format!("there is no icon `{}`", icon.0));
            }
        }
        let mut taken = std::collections::BTreeMap::new();
        for (own, text) in
            self.contributions.iter().filter_map(|own| Some((own, own.key.as_ref()?)))
        {
            let Some(key) = keys::normal(text) else {
                problems.push(format!("`{text}` is no key: write it like `Ctrl+Shift+D` or `F9`"));
                continue;
            };
            // The keys of both work on every page.
            let place = if own.place == Place::Page { &Place::Command } else { &own.place };
            let before = taken.insert((name_of(place), &own.game, key), own);
            if let Some(other) = before.filter(|other| other.action() != own.action()) {
                problems.push(format!(
                    "`{}` and `{}` have the same key, `{text}`: give one another key, or both the \
                     same `.action(\"..\")` when they do the same",
                    other.id, own.id
                ));
            }
        }
        let keys: std::collections::BTreeSet<_> =
            self.settings.iter().map(|own| &own.key).collect();
        for own in &self.settings {
            if own.needs.as_ref().is_some_and(|needs| !keys.contains(needs)) {
                problems.push(format!("the setting `{}` needs one that does not exist", own.key));
            }
        }
        let has_storage = self.contributions.iter().any(|own| own.place == Place::Storage);
        if has_storage && !self.permissions.iter().any(|own| own.permission == Permission::Storage)
        {
            problems.push("a storage needs `app.may(Permission::Storage, \"..\")`".to_owned());
        }
        let reads_a_game = self.provides.iter().any(|own| own == crate::link::GAME_INTERFACE);
        if reads_a_game && !self.permissions.iter().any(|own| own.permission == Permission::Game) {
            problems.push("who reads a game needs `app.may(Permission::Game, \"..\")`".to_owned());
        }
        for own in &self.contributions {
            if let crate::place::Place::Region(name) = &own.place
                && !name.contains('/')
            {
                problems.push(format!(
                    "`{name}` is no place of another add-on: write its id before it, `<add-on>/{name}`"
                ));
            }
        }
        for wish in self.permissions.iter().filter(|wish| wish.reason.trim().is_empty()) {
            let call = wish.permission.asked_with("");
            problems
                .push(format!("the user is not told why; write it into the last \"\" of {call}"));
        }
        problems.extend(self.permissions.iter().filter_map(|wish| wish.permission.problem()));
        problems
    }
}

/// Why `id` cannot be one, and what could.
fn no_id(id: &str) -> Option<String> {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    if !id.is_empty() && id.chars().all(is_plain) {
        return None;
    }
    let near = id.replace(|c: char| !is_plain(c), "-");
    let near = near.trim_matches('-');
    let near = if near.is_empty() { "" } else { &format!("; try `{near}`") };
    Some(format!("`{id}` is no id: letters without accents, digits, `-`, `_` and `.`{near}"))
}

/// A permission with the reason the user reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wish {
    pub permission: Permission,
    pub reason: String,
}

/// What an add-on may do beyond showing things and keeping its own data.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Permission {
    /// A host by its name, `discord.com`; `*.example.com` for all below it, with at least two words
    /// behind the `*.`.
    Internet(String),
    /// Send a clip's video or picture to the hosts it may reach. An add-on that ever used
    /// [`Permission::Sound`] or [`Permission::Input`] needs it for each request, whatever is in it.
    /// The user is asked once for every place it sends to.
    SendClips,
    /// Read a folder: `steam:730/game/csgo` for a game's install, `riot:league_of_legends` for
    /// one of Riot's by its product name, `appdata:Name` for another program's data, `backspin:earlier`
    /// for what Backspin kept itself before an add-on did (`collections.json`), and nothing else
    /// of it. Never written.
    Files(String),
    /// Offer a clip to other devices at home.
    HomeNetwork,
    /// Titles, tags, favourites, pictures.
    ChangeClips,
    /// Put new clips into the library.
    MakeClips,
    DeleteClips,
    /// Start and stop recordings of its own.
    Record,
    /// Say what happens in the game it brings.
    Game,
    /// Keep copies of clips in the place the user sets up, and take a video off this PC once its
    /// copy is checked and the user wants that.
    Storage,
    /// See which keys were pressed and how the mouse moved while a clip was recorded.
    Input,
    /// Hear the sound of clips, the user's own voice too, and put another in its place in a copy.
    Sound,
}

impl Permission {
    /// What an operation that needs it says while `setup` does not ask for it: the line to add.
    pub fn missing(&self) -> String {
        format!("`setup` does not ask for it yet; add {}", self.asked_with("to .."))
    }

    /// The line of `setup` that asks for it.
    fn asked_with(&self, reason: &str) -> String {
        match self {
            Self::Internet(host) => format!("app.may_reach(\"{host}\", \"{reason}\")"),
            Self::Files(root) => {
                format!("app.may(Permission::Files(\"{root}\".into()), \"{reason}\")")
            }
            own => format!("app.may(Permission::{own:?}, \"{reason}\")"),
        }
    }

    /// Whether it gives an add-on something of the user themselves: what they said, what they
    /// typed. What follows from it stands at [`Permission::SendClips`].
    pub fn tells_of_user(&self) -> bool {
        matches!(self, Self::Sound | Self::Input)
    }

    /// What is wrong with how it is written: the user reads it as it stands, so it may not mean
    /// more than it says.
    fn problem(&self) -> Option<String> {
        let is_right = match self {
            Self::Internet(host) => match host.strip_prefix("*.") {
                Some(domain) => is_host(domain) && domain.contains('.'),
                None => is_host(host),
            },
            Self::Files(root) => match root.split_once(':') {
                Some(("appdata", path)) => {
                    let start = path.get(..8).unwrap_or_default();
                    is_folder(path) && !start.eq_ignore_ascii_case("backspin")
                }
                Some(("steam", place)) => {
                    let (app, path) = place.split_once('/').unwrap_or((place, "game"));
                    app.parse::<u32>().is_ok() && is_folder(path)
                }
                Some(("riot", product)) => is_host(product) && !product.contains('.'),
                _ => root == "backspin:earlier",
            },
            _ => true,
        };
        (!is_right).then(|| {
            format!(
                "{self:?} says more, or less, than it means: a host is `example.com`, \
                 `*.example.com` or, without a port, `127.0.0.1`, a folder `appdata:Name`, `steam:730/game` or `riot:valorant`"
            )
        })
    }

    /// Whether this one, granted, covers `asked`.
    pub fn covers(&self, asked: &Self) -> bool {
        match (self, asked) {
            (Self::Internet(own), Self::Internet(host)) => match own.strip_prefix("*.") {
                Some(domain) => host.strip_suffix(domain).is_some_and(|rest| rest.ends_with('.')),
                None => own == host,
            },
            _ => self == asked,
        }
    }
}

/// The fact that holds a clip's own values of its add-on's settings, those a game can have too
/// ([`Setting::is_per_game`]): an encoded map from key to value. They win over the game's.
pub const CLIP_SETTINGS: &str = "settings";

/// One setting; the app draws it and keeps its value.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setting {
    /// The field's name.
    pub key: String,
    pub label: String,
    #[serde(skip_serializing_if = "is_default")]
    pub hint: String,
    /// The heading it stands under.
    #[serde(skip_serializing_if = "is_default")]
    pub group: String,
    pub kind: SettingKind,
    /// The shipped value: what the app shows while the user changed nothing.
    pub default: SettingValue,
    /// Whether a game can have a value of its own.
    #[serde(skip_serializing_if = "is_default")]
    pub is_per_game: bool,
    /// Kept like every other and shown on no page of the app: the add-on has a page of its own for
    /// it.
    #[serde(skip_serializing_if = "is_default")]
    pub is_hidden: bool,
    /// The key of a switch that must be on for this one to matter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs: Option<String>,
}

/// What a setting holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum SettingKind {
    #[default]
    Switch,
    Number {
        min: f64,
        max: f64,
        step: f64,
        unit: String,
    },
    Text {
        placeholder: String,
    },
    /// Kept by Windows; the add-on never sees the value.
    Secret {
        placeholder: String,
    },
    /// One of these.
    Choice {
        choices: Vec<SettingChoice>,
    },
    Folder,
    Key,
}

/// One of the choices of a setting.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SettingChoice {
    /// What the setting holds then: the variant of an enum by its name.
    pub value: String,
    pub label: String,
    #[serde(skip_serializing_if = "is_default")]
    pub hint: String,
}

/// A setting's value as it stands in the add-on's settings: a switch as true or false, a number,
/// everything else as text (a choice by its name). It is written bare, so the add-on's own
/// struct reads it: `15`, never `15.0`, for a whole number.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingValue {
    Switch(bool),
    Number(f64),
    Text(String),
}

/// As it stands in a log: `"9"`, `4`, `true`.
impl std::fmt::Display for SettingValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Switch(is_on) => write!(f, "{is_on}"),
            Self::Number(number) => write!(f, "{number}"),
            Self::Text(text) => write!(f, "{text:?}"),
        }
    }
}

impl Default for SettingValue {
    fn default() -> Self {
        Self::Switch(false)
    }
}

/// The settings of an add-on by their keys: what the blobs of
/// [`crate::link::AddonState::settings`] and [`crate::link::ToHost::SaveSettings`] hold.
pub type SettingValues = std::collections::BTreeMap<String, SettingValue>;

impl Serialize for SettingValue {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        /// Up to here a float holds every whole number.
        const WHOLE: f64 = 9_007_199_254_740_992.0;
        match self {
            Self::Switch(is_on) => serializer.serialize_bool(*is_on),
            #[expect(clippy::cast_possible_truncation, reason = "a whole number in range")]
            Self::Number(number) if number.fract() == 0.0 && number.abs() <= WHOLE => {
                serializer.serialize_i64(*number as i64)
            }
            Self::Number(number) => serializer.serialize_f64(*number),
            Self::Text(text) => serializer.serialize_str(text),
        }
    }
}

impl<'de> Deserialize<'de> for SettingValue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Read;
        impl serde::de::Visitor<'_> for Read {
            type Value = SettingValue;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("true, false, a number or a text")
            }
            fn visit_bool<E>(self, is_on: bool) -> Result<SettingValue, E> {
                Ok(SettingValue::Switch(is_on))
            }
            #[expect(clippy::cast_precision_loss, reason = "no setting is that large")]
            fn visit_i64<E>(self, number: i64) -> Result<SettingValue, E> {
                Ok(SettingValue::Number(number as f64))
            }
            #[expect(clippy::cast_precision_loss, reason = "no setting is that large")]
            fn visit_u64<E>(self, number: u64) -> Result<SettingValue, E> {
                Ok(SettingValue::Number(number as f64))
            }
            fn visit_f64<E>(self, number: f64) -> Result<SettingValue, E> {
                Ok(SettingValue::Number(number))
            }
            fn visit_str<E>(self, text: &str) -> Result<SettingValue, E> {
                Ok(SettingValue::Text(text.to_owned()))
            }
        }
        deserializer.deserialize_any(Read)
    }
}

/// A look: colours by role as `#rrggbb`, for dark and for light.
///
/// `frame`, `text_primary` and `accent` are enough: the other surfaces, words and lines follow them,
/// and a colour that would not read is moved until it does. A half that names nothing is ours.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    /// What the user picks it by; the add-on's name when empty.
    #[serde(skip_serializing_if = "is_default")]
    pub name: String,
    #[serde(skip_serializing_if = "is_default")]
    pub dark: std::collections::BTreeMap<String, String>,
    #[serde(skip_serializing_if = "is_default")]
    pub light: std::collections::BTreeMap<String, String>,
    /// The corner of a card in points; the others follow it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radius: Option<u8>,
}

impl Theme {
    /// A look for the dark half; the light one stays Backspin's.
    pub fn dark<const N: usize>(colors: [(&str, &str); N]) -> Self {
        Self::both(colors, [])
    }

    /// A look for both halves.
    pub fn both<const N: usize, const M: usize>(
        dark: [(&str, &str); N],
        light: [(&str, &str); M],
    ) -> Self {
        let own = |(role, color): (&str, &str)| (role.to_owned(), color.to_owned());
        Self { dark: dark.map(own).into(), light: light.map(own).into(), ..Self::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{decode, encode};

    #[test]
    fn who_reads_a_game_without_asking_for_it_is_a_problem() {
        let provides = vec![crate::link::GAME_INTERFACE.to_owned()];
        let mut own = Setup { provides, ..Setup::default() };
        assert_eq!(own.problems().len(), 1);
        let reason = "to notice kills".to_owned();
        own.permissions.push(Wish { permission: Permission::Game, reason });
        assert_eq!(own.problems(), [""; 0]);
    }

    #[test]
    fn a_key_that_is_none_or_taken_twice_is_a_problem() {
        let command = |id: &str, key: &str| Contribution {
            key: Some(key.to_owned()),
            ..Contribution::new(id, Place::Command, "Do it")
        };
        let problems = |contributions: Vec<Contribution>| {
            Setup { contributions, ..Setup::default() }.problems()
        };
        assert_eq!(problems(vec![command("a", "Ctrl+M"), command("b", "F9")]), [""; 0]);
        assert_eq!(problems(vec![command("a", "Ctrl+NotARealKey")]).len(), 1);
        let two = vec![command("a", "Ctrl+Shift+M"), command("b", "shift+ctrl+m")];
        let own = problems(two.clone());
        assert!(own[0].starts_with("`a` and `b` have the same key, `shift+ctrl+m`"), "{own:?}");
        let [first, second] = two.try_into().expect("two of them");
        let second = Contribution { action: Some("a".to_owned()), ..second };
        assert_eq!(problems(vec![first, second]), [""; 0], "they do the same");
        let page = Contribution { place: Place::Page, ..command("page", "Ctrl+M") };
        assert_eq!(problems(vec![page, command("b", "Ctrl+M")]).len(), 1);
    }

    #[test]
    fn a_problem_says_what_to_write_instead() {
        let contributions = vec![Contribution::new("light now", Place::Command, "Light")];
        let own = Setup { contributions, ..Setup::default() }.problems();
        assert!(own[0].ends_with("; try `light-now`"), "{own:?}");
        let wish = |permission| Wish { permission, reason: String::new() };
        let permissions = vec![wish(Permission::Internet("discord.com".to_owned()))];
        let own = Setup { permissions, ..Setup::default() }.problems();
        assert!(own[0].ends_with(r#"of app.may_reach("discord.com", "")"#), "{own:?}");
    }

    #[test]
    fn a_permission_that_means_more_than_it_says_is_a_problem() {
        let problems = |permission: Permission| {
            let permissions = vec![Wish { permission, reason: "to work".to_owned() }];
            Setup { permissions, ..Setup::default() }.problems().len()
        };
        let internet = |host: &str| problems(Permission::Internet(host.to_owned()));
        for host in ["discord.com", "*.leagueoflegends.com", "127.0.0.1", "localhost"] {
            assert_eq!(internet(host), 0, "{host}");
        }
        for host in ["", "*", "*.", "*.com", "*.com.", "*..com", "a.com.", "A.com", "a.com/x"] {
            assert_eq!(internet(host), 1, "{host}");
        }
        let files = |root: &str| problems(Permission::Files(root.to_owned()));
        for root in [
            "appdata:FPSAimTrainer/stats",
            "steam:730",
            "steam:730/game/csgo",
            "riot:league_of_legends",
            "backspin:earlier",
        ] {
            assert_eq!(files(root), 0, "{root}");
        }
        for root in [
            "appdata:",
            "appdata:.",
            "appdata:./Mozilla",
            "appdata:../Local/Mozilla",
            "appdata:a//b",
            r"appdata:a\..\Mozilla",
            "appdata:Backspin",
            "appdata:BACKSPIN/addons",
            "appdata:Mozilla.",
            "appdata:MICROS~1",
            "appdata:C:/Users",
            "steam:x",
            "steam:730/..",
            "riot:../x",
            "backspin:else",
            "music:",
            "",
        ] {
            assert_eq!(files(root), 1, "{root}");
        }
    }

    #[test]
    fn an_id_is_never_the_name_of_a_device() {
        for id in ["con", "nul", "prn", "aux", "com1", "lpt9", "", "a--b", "../x", "Tags"] {
            assert!(!is_id(id), "{id}");
        }
        for id in ["tags", "com", "com12", "console", "con-man", "cs2"] {
            assert!(is_id(id), "{id}");
        }
    }

    #[test]
    fn a_settings_value_reads_as_the_type_the_add_on_gave_it() {
        #[derive(Debug, PartialEq, Deserialize)]
        struct Own {
            by_itself: bool,
            longest: u32,
            share: f32,
            place: String,
        }
        let values = SettingValues::from([
            ("by_itself".to_owned(), SettingValue::Switch(true)),
            ("longest".to_owned(), SettingValue::Number(60.0)),
            ("share".to_owned(), SettingValue::Number(0.5)),
            ("place".to_owned(), SettingValue::Text("Top".to_owned())),
        ]);
        let bytes = encode(&values);
        let own = Own { by_itself: true, longest: 60, share: 0.5, place: "Top".to_owned() };
        assert_eq!(decode::<Own>(&bytes).unwrap(), own);
        assert_eq!(decode::<SettingValues>(&bytes).unwrap(), values);
        let json = serde_json::to_string(&values).unwrap();
        assert_eq!(serde_json::from_str::<SettingValues>(&json).unwrap(), values);
    }

    #[test]
    fn a_package_reads_in_the_users_language_and_in_english_where_a_word_is_missing() {
        let page = |title: &str| Contribution::new("week", Place::Page, title);
        let send = |label: &str| Setting {
            key: "send".to_owned(),
            label: label.to_owned(),
            ..Setting::default()
        };
        let said = |name: &str, title: &str, label: &str| Package {
            id: "week".to_owned(),
            name: name.to_owned(),
            setup: Setup {
                contributions: vec![page(title)],
                settings: vec![send(label)],
                ..Setup::default()
            },
            ..Package::default()
        };
        let mut own = said("Week", "Your week", "Send it");
        own.learns("de", said("Woche", "Deine Woche", "Send it")).unwrap();
        let json = serde_json::to_string(&own).unwrap();
        assert!(json.contains(r#""contributions.week.title":"Deine Woche""#), "{json}");
        assert!(!json.contains("settings.send.label"), "the same word is kept once: {json}");
        let own: Package = serde_json::from_str(&json).unwrap();
        assert_eq!(own.in_language("de"), said("Woche", "Deine Woche", "Send it"));
        assert_eq!(own.in_language("es"), said("Week", "Your week", "Send it"));

        let mut more = said("Woche", "Deine Woche", "Send it");
        more.setup.contributions.push(page("Noch eine"));
        let mut own = own;
        assert!(own.learns("de", more).unwrap_err().contains("`de`"));
    }

    #[test]
    fn a_theme_stands_in_the_package_and_says_only_what_it_has() {
        let mut package = Package::default();
        let json = serde_json::to_string(&package).unwrap();
        assert!(!json.contains("theme"), "{json}");
        package.setup.theme = Some(Theme::dark([("accent", "#ffd23f")]));
        package.setup.look = Some(Theme::both([], [("frame", "#f0e6d2")]));
        let json = serde_json::to_string(&package).unwrap();
        assert!(json.contains(r##""theme":{"dark":{"accent":"#ffd23f"}}"##), "{json}");
        assert!(json.contains(r##""look":{"light":{"frame":"#f0e6d2"}}"##), "{json}");
        assert_eq!(serde_json::from_str::<Package>(&json).unwrap(), package);
    }
}

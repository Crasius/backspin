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

use crate::is_default;
use crate::place::{Contribution, Place};
use crate::view::{Choice, Icon};

/// Whether `id` can name an add-on: words of small letters and digits with `-` between them, at
/// most 48 characters. It is then safe as a folder, a file and a part of a name.
pub fn is_id(id: &str) -> bool {
    let is_word = |word: &str| {
        !word.is_empty() && word.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    };
    id.len() <= 48 && id.split('-').all(is_word)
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
                SettingKind::Choice { values, choices } => {
                    for (value, choice) in values.iter().zip(choices) {
                        each(&format!("{place}.{value}.label"), &mut choice.label);
                        each(&format!("{place}.{value}.hint"), &mut choice.hint);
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
    /// What is wrong with it, a sentence for each; `pack` and a test refuse it with these.
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let mut ids = std::collections::BTreeSet::new();
        for own in &self.contributions {
            let is_plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
            if own.id.is_empty() || !own.id.chars().all(is_plain) {
                problems.push(format!(
                    "`{}` is no id: letters without accents, digits, `-`, `_` and `.`",
                    own.id
                ));
            }
            if !ids.insert(&own.id) {
                problems.push(format!(
                    "two things are called `{}`: give one of them another name with `.id(\"..\")`",
                    own.id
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
            problems.push(format!("the user is not told why it wants {:?}", wish.permission));
        }
        problems
    }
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
    /// A host by its name, `discord.com`; `*.example.com` for all below it.
    Internet(String),
    /// Send a clip's video or picture to the hosts it may reach.
    SendClips,
    /// Read a folder: `steam:730/game/csgo` for a game's install, `riot:league_of_legends` for
    /// one of Riot's by its product name, `appdata:Name` for a program's data, `backspin:earlier`
    /// for what Backspin kept itself before an add-on did (`collections.json`), and nothing else
    /// of it. Never written.
    Files(String),
    /// Offer a clip to other devices at home.
    HomeNetwork,
    /// Titles, tags, favourites, pictures, sound.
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
}

impl Permission {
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
    /// One of the variants of an enum: its names, and what the user reads.
    Choice {
        values: Vec<String>,
        choices: Vec<Choice>,
    },
    Folder,
    Key,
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

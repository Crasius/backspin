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

pub(crate) mod address;
mod opening;
mod others;
mod permission;
mod rule;
mod setting;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::op::{Op, SignIn};
use crate::place::{Contribution, Does, Place};
use crate::view::Icon;
use crate::{Blob, area, decode, icons, is_default, keys, name_of};
pub use opening::{Opening, Opens};
pub use others::{Fit, Lack, Other, Rests};
pub(crate) use permission::is_host;
pub use permission::{Entered, Permission, Wish, is_this_pc, missing_for, reaches};
pub use rule::{Matter, Rule};
pub use setting::{Setting, SettingChoice, SettingKind, SettingValue, SettingValues};

/// What makes a folder a package.
pub const PACKAGE_FILE: &str = "addon.json";

/// Its code, and the same compiled for this kind of PC.
pub const CODE_FILE: &str = "addon.wasm";

pub const COMPILED_FILE: &str = "addon.cwasm";

/// What a package in one file ends in.
pub const PACKED: &str = "bspaddon";

/// The most files a package from elsewhere has, and the most folders (ours).
pub const MOST_FILES: usize = 500;

/// The most bytes all of them hold (ours).
pub const MOST_IN_ALL: u64 = 64 << 20;

/// The most things a package adds (our own bound): every place goes through those of all add-ons.
pub const CONTRIBUTIONS: usize = 256;

/// Whether `id` can name an add-on: words of small letters and digits with `-` between them, at
/// most 48 characters, no name Windows keeps for a device, and not the app's own
/// ([`area::OWNER`]). It is then safe as a folder, a file and a part of a name.
pub fn is_id(id: &str) -> bool {
    let is_word = |word: &str| {
        !word.is_empty() && word.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    };
    let is_device = matches!(id, "con" | "prn" | "aux" | "nul")
        || id.len() == 4
            && (id.starts_with("com") || id.starts_with("lpt"))
            && id.ends_with(|c: char| c.is_ascii_digit());
    id.len() <= 48 && id.split('-').all(is_word) && !is_device && id != area::OWNER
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
            let english = self.setup.contributions.iter();
            for (own, english) in own.setup.contributions.iter_mut().zip(english) {
                if let (Some(layer), Some(said)) = (&mut own.layer, &english.layer) {
                    let also = format!(" {} {}", english.title, said.words.search);
                    layer.words.search.push_str(&also);
                }
            }
        }
        own
    }

    /// What a user of the language `tag` calls it.
    pub fn name_in(&self, tag: &str) -> &str {
        self.translations.get(tag).and_then(|words| words.get("name")).unwrap_or(&self.name)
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
            each(&format!("{place}.title_of_many"), &mut own.title_of_many);
            if let Some(button) = &mut own.in_selection_bar {
                let place = format!("{place}.in_selection_bar");
                each(&format!("{place}.label"), &mut button.label);
                each(&format!("{place}.hint"), &mut button.hint);
                each(&format!("{place}.name_of_one"), &mut button.name_of_one);
                each(&format!("{place}.name_of_many"), &mut button.name_of_many);
            }
            each(&format!("{place}.alone"), &mut own.alone);
            for step in own.group.iter_mut().flat_map(|group| &mut group.0) {
                each(&format!("{place}.group.{}", step.key), &mut step.word);
            }
            if let Some(layer) = &mut own.layer {
                layer.each_word(&format!("{place}.layer"), &mut each);
            }
        }
        for (at, wish) in self.setup.permissions.iter_mut().enumerate() {
            each(&format!("permissions.{at}.reason"), &mut wish.reason);
        }
        for (list, own) in [
            ("needs_addons", &mut self.setup.needs_addons),
            ("goes_with", &mut self.setup.goes_with),
        ] {
            for own in own {
                each(&format!("{list}.{}.why", own.addon), &mut own.why);
            }
        }
        for own in &mut self.setup.rules {
            each(&format!("rules.{}", name_of(&own.about)), &mut own.rule);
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

    /// The hosts it may reach: one and everything below it (`*.example.com`) is one.
    pub fn servers(&self) -> impl Iterator<Item = &str> {
        let hosts = || {
            self.setup.permissions.iter().filter_map(|wish| match &wish.permission {
                Permission::Internet(host) => Some(host.as_str()),
                _ => None,
            })
        };
        let is_named = move |host: &str| hosts().any(|other| other == host);
        hosts().filter(move |host| !host.strip_prefix("*.").is_some_and(is_named))
    }
}

/// What an add-on says about itself when it is set up.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    pub contributions: Vec<Contribution>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub permissions: Vec<Wish>,
    /// What it says of itself on the Add-ons page, a line for each thing at most. What it may do and
    /// says no rule for stands there in Backspin's words and with the reason of the permission.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<Rule>,
    /// The topics it listens to.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub listens: Vec<String>,
    /// The interfaces it provides, `backspin.tags/1`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub provides: Vec<String>,
    /// The interfaces it cannot work without.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<String>,
    /// The add-ons it cannot work without: it rests while one of them does not work.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub needs_addons: Vec<Other>,
    /// The add-ons it does more with.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub goes_with: Vec<Other>,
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
    pub enabled_by_default: bool,
    /// The generation of [`crate::storage`] it was built with; none for one that is no storage.
    #[serde(skip_serializing_if = "is_default")]
    pub storage: u32,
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
    /// Whether it keeps clips elsewhere.
    pub fn is_storage(&self) -> bool {
        self.contributions.iter().any(|own| own.place == Place::Storage)
    }

    /// The other add-ons it names: what it needs, then what it goes well with.
    pub fn others(&self) -> impl Iterator<Item = &Other> {
        self.needs_addons.iter().chain(&self.goes_with)
    }

    /// The other add-on `id`, if it names that.
    pub fn other(&self, id: &str) -> Option<&Other> {
        self.others().find(|own| own.addon == id)
    }

    /// Leaves out what stands in an area as this version does not know it, and takes out of its group
    /// what is in one this version has no word for, so an add-on that was made for a newer one works
    /// here. Its author hears of it all the same ([`Self::problems`]).
    pub fn skip_unknown(&mut self) {
        self.contributions.retain(area::is_known);
        for own in &mut self.contributions {
            own.group.take_if(|group| group.problem().is_some());
        }
    }

    /// What is wrong with it, a sentence for each. `pack` and a test refuse it with these, and so
    /// does whoever reads a package: nobody has to have made it with `pack`.
    pub fn problems(&self) -> Vec<String> {
        let count = self.contributions.len();
        if count > CONTRIBUTIONS {
            return vec![format!("it adds {count} things, and {CONTRIBUTIONS} are the most")];
        }
        let mut problems = Vec::new();
        let mut ids = std::collections::BTreeSet::new();
        for own in &self.contributions {
            problems.extend(no_id(&own.id));
            problems.extend(own.action.as_deref().and_then(no_id));
            if !own.place.takes(own.does) {
                let (place, does) = (name_of(&own.place), name_of(&own.does));
                problems
                    .push(format!("`{}`: the place `{place}` takes none that `{does}`", own.id));
            }
            problems.extend(no_group(own));
            problems.extend(no_button(own));
            if !ids.insert(&own.id) {
                problems.push(format!(
                    "two things are called `{}`: give one of them another name with `.id(\"..\")`",
                    own.id
                ));
            }
        }
        let steps = self.contributions.iter().flat_map(|own| &own.group).flat_map(|own| &own.0);
        let icons = steps.filter_map(|step| step.icon.as_ref());
        for icon in icons.chain(self.contributions.iter().filter_map(|own| own.icon.as_ref())) {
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
        problems.extend(self.unreachable());
        if self.is_storage()
            && !self.permissions.iter().any(|own| own.permission == Permission::Storage)
        {
            problems.push("a storage needs `app.may(Permission::Storage, \"..\")`".to_owned());
        }
        let reads_a_game = self.provides.iter().any(|own| own == crate::link::GAME_INTERFACE);
        if reads_a_game && !self.permissions.iter().any(|own| own.permission == Permission::Game) {
            problems.push("who reads a game needs `app.may(Permission::Game, \"..\")`".to_owned());
        }
        problems.extend(self.contributions.iter().filter_map(area::problem));
        problems.extend(self.contributions.iter().filter_map(|own| match &own.place {
            Place::Point(point) => point.problem(),
            _ => None,
        }));
        for wish in self.permissions.iter().filter(|wish| wish.reason.trim().is_empty()) {
            let call = wish.permission.asked_with("");
            problems
                .push(format!("the user is not told why; write it into the last \"\" of {call}"));
        }
        problems.extend(self.permissions.iter().filter_map(|wish| wish.permission.problem()));
        problems.extend(self.unsaid());
        problems.extend(rule::problems(&self.rules));
        problems
    }

    /// What is wrong with the other add-ons it names.
    fn unsaid(&self) -> Vec<String> {
        let (needs, goes_with) = (&self.needs_addons, &self.goes_with);
        let mut problems: Vec<_> = needs.iter().flat_map(|own| own.problems("needs")).collect();
        problems.extend(goes_with.iter().flat_map(|own| own.problems("goes_with")));
        let mut named = std::collections::BTreeSet::new();
        for own in self.others().filter(|own| !named.insert(&own.addon)) {
            problems.push(format!("`{}` is named twice: one line says all of it", own.addon));
        }
        problems
    }

    /// What is wrong with the addresses the user enters: settings nobody can enter one into, and
    /// secrets no request can use.
    fn unreachable(&self) -> Vec<String> {
        let mut problems = Vec::new();
        for wish in &self.permissions {
            if let Permission::Entered(key) = &wish.permission
                && !self.settings.iter().any(|own| own.key == *key && own.holds_an_address())
            {
                problems.push(format!(
                    "`{key}` of `may_reach_entered` is no setting the user enters an address into: a \
                     text without a shipped value or a secret, the same for every game"
                ));
            }
        }
        // A secret goes into a request and nowhere else.
        let goes_out = |own: &Wish| {
            matches!(
                own.permission,
                Permission::Internet(_) | Permission::Entered(_) | Permission::Storage
            )
        };
        if let Some(own) = self.settings.iter().find(|own| own.is_secret())
            && !self.permissions.iter().any(goes_out)
        {
            let entered = Permission::Entered(own.key.clone()).asked_with("to ..");
            problems.push(format!(
                "no request can use the secret `{}`: add {entered} if it is an address of the user's \
                 own, or app.may_reach(\"example.com\", \"to ..\") for the host it is meant for",
                own.key
            ));
        }
        problems
    }

    /// The setting of [`Permission::Entered`] that `op` would change, which only the user does.
    /// `now` are the settings as they hold where it would, an encoded map as in
    /// [`Op::SaveSettings`]: a whole map that leaves the address as it is changes nothing.
    pub fn changes_entered(&self, op: &Op, now: Option<&Blob>) -> Option<&str> {
        type Texts = BTreeMap<String, Option<SettingValue>>;
        let mut entered = self.permissions.iter().filter_map(|wish| match &wish.permission {
            Permission::Entered(key) => Some(key.as_str()),
            _ => None,
        });
        match op {
            Op::SignIn(SignIn { secret, .. }) => entered.find(|key| key == secret),
            Op::SaveSettings { value, .. } => {
                let read = |own: &Blob| decode::<Texts>(&own.0).ok();
                let (next, now) = (read(value), now.and_then(read).unwrap_or_default());
                let text = |own: Option<&Option<SettingValue>>| match own {
                    None | Some(None) => SettingValue::Text(String::new()),
                    Some(Some(own)) => own.clone(),
                };
                let is_text =
                    |key: &str| self.settings.iter().any(|own| own.key == key && !own.is_secret());
                entered.find(|key| {
                    is_text(key)
                        && next.as_ref().is_none_or(|next| {
                            next.contains_key(*key) && text(next.get(*key)) != text(now.get(*key))
                        })
                })
            }
            _ => None,
        }
    }
}

/// What is wrong with the group of `own`: its place has none like it, it can be none, or it is a
/// button there without an icon.
fn no_group(own: &Contribution) -> Option<String> {
    let group = own.group.as_ref()?;
    let path = group.path();
    if !own.place.takes_group(group) {
        let place = name_of(&own.place);
        let id = &own.id;
        return Some(format!(
            "`{id}`: nothing stands in the group `{path}` in the place `{place}`"
        ));
    }
    if let Some(problem) = group.problem() {
        return Some(format!("`{}`: {problem}", own.id));
    }
    let is_button = own.place == Place::WallTool || own.in_selection_bar.is_some();
    let has_icon = group.known().is_some() || group.0.first().is_some_and(|own| own.icon.is_some());
    (is_button && !has_icon).then(|| {
        format!("`{}`: the group `{path}` is a button, which needs an icon: `.icon(..)`", own.id)
    })
}

/// Why `own` cannot have a button for a selection.
fn no_button(own: &Contribution) -> Option<String> {
    let has_place = own.place == Place::ClipMenu && !own.one_clip && own.does == Does::Runs;
    (own.in_selection_bar.is_some() && !has_place).then(|| {
        let who = &own.id;
        format!("`{who}`: only an entry of a clip's menu that runs on several clips has a button")
    })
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
    use crate::group::{Group, Step};
    use crate::layer::{Layer, LayerWords};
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

    /// Regression: a package could add as many things as it liked, which every place it adds to went
    /// through.
    #[test]
    fn an_add_on_adds_so_many_things_and_no_more() {
        let own = |count: usize| {
            let own = |at: usize| Contribution::new(format!("t{at}"), Place::Tray, "Entry");
            Setup { contributions: (0..count).map(own).collect(), ..Setup::default() }.problems()
        };
        assert_eq!(own(CONTRIBUTIONS), [""; 0]);
        assert_eq!(own(CONTRIBUTIONS + 1), ["it adds 257 things, and 256 are the most"]);
    }

    #[test]
    fn a_rule_says_something_and_stands_once() {
        let rule = |about, rule: &str| Rule { about, rule: rule.to_owned() };
        let problems = |rules: Vec<Rule>| Setup { rules, ..Setup::default() }.problems().len();
        let says = "Connects only to the server you enter.";
        assert_eq!(problems(vec![rule(Matter::Network, says), rule(Matter::Clips, "Reads.")]), 0);
        assert_eq!(problems(vec![rule(Matter::Network, " ")]), 1);
        assert_eq!(problems(vec![rule(Matter::Network, says), rule(Matter::Network, says)]), 1);
    }

    /// A package from tomorrow is read today: what it says about a new matter stays a rule.
    #[test]
    fn a_rule_about_something_newer_is_still_read() {
        let json = r#"{"id":"a","rules":[{"about":"Hologram","rule":"Draws in the air."}]}"#;
        let own: Package = serde_json::from_str(json).unwrap();
        assert_eq!(own.setup.rules[0].about, Matter::Newer);
        assert_eq!(own.setup.rules[0].rule, "Draws in the air.");
        assert_eq!(own.setup.problems(), [""; 0]);
    }

    #[test]
    fn a_host_and_what_is_below_it_are_one_server() {
        let hosts = ["cloud.example.com", "s3.example.com", "*.s3.example.com", "*.other.com"];
        let wish = |host: &&str| {
            let permission = Permission::Internet((*host).to_owned());
            Wish { permission, reason: "to keep clips".to_owned() }
        };
        let permissions = hosts.iter().map(wish).collect();
        let own =
            Package { setup: Setup { permissions, ..Setup::default() }, ..Package::default() };
        let servers: Vec<&str> = own.servers().collect();
        assert_eq!(servers, ["cloud.example.com", "s3.example.com", "*.other.com"]);
    }

    fn setting(key: &str, kind: SettingKind) -> Setting {
        let default = SettingValue::Text(String::new());
        Setting { key: key.to_owned(), kind, default, ..Setting::default() }
    }

    fn text() -> SettingKind {
        SettingKind::Text { placeholder: String::new() }
    }

    fn secret() -> SettingKind {
        SettingKind::Secret { placeholder: String::new() }
    }

    fn entered(key: &str, settings: Vec<Setting>) -> Setup {
        let permission = Permission::Entered(key.to_owned());
        let permissions = vec![Wish { permission, reason: "to switch your lamps".to_owned() }];
        Setup { permissions, settings, ..Setup::default() }
    }

    #[test]
    fn an_entered_address_stands_in_a_setting_only_the_user_fills() {
        let problems = |own: Setting| entered("lamp", vec![own]).problems().len();
        assert_eq!(problems(setting("lamp", text())), 0);
        assert_eq!(problems(setting("lamp", secret())), 0);
        assert_eq!(problems(setting("lamps", text())), 1);
        assert_eq!(problems(setting("lamp", SettingKind::Folder)), 1);
        assert_eq!(problems(Setting { is_per_game: true, ..setting("lamp", text()) }), 1);
        let default = SettingValue::Text("https://ours.example.com".to_owned());
        assert_eq!(problems(Setting { default, ..setting("lamp", text()) }), 1);
    }

    #[test]
    fn a_secret_no_request_can_use_is_a_problem() {
        let mut own = entered("lamp", vec![setting("lamp", secret())]);
        assert_eq!(own.problems(), [""; 0]);
        own.permissions.clear();
        let problems = own.problems();
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("app.may_reach_entered(\"lamp\", \"to ..\")"), "{problems:?}");
    }

    #[test]
    fn an_add_on_changes_every_setting_but_the_address_the_user_entered() {
        let own = entered("lamp", vec![setting("lamp", text()), setting("note", text())]);
        let values = |lamp: &str, note: &str| {
            let text = |own: &str| SettingValue::Text(own.to_owned());
            Blob(encode(&SettingValues::from([
                ("lamp".to_owned(), text(lamp)),
                ("note".to_owned(), text(note)),
            ])))
        };
        let changes = |value: Blob, now: Option<&Blob>| {
            own.changes_entered(&Op::SaveSettings { game: None, value }, now).map(str::to_owned)
        };
        let now = values("https://a.net", "old");
        assert_eq!(changes(values("https://a.net", "new"), Some(&now)), None);
        assert_eq!(
            changes(values("", "new"), None),
            None,
            "nothing is entered and nothing changes"
        );
        let refused = Some("lamp".to_owned());
        assert_eq!(changes(values("https://b.net", "old"), Some(&now)), refused);
        let nothing = Blob(encode(&BTreeMap::from([("lamp", None::<String>)])));
        assert_eq!(changes(nothing, Some(&now)), refused);
        assert_eq!(changes(Blob(vec![0xc1]), Some(&now)), refused, "nobody can read it");

        let own = entered("lamp", vec![setting("lamp", secret())]);
        let signs_in = |name: &str| {
            let op = Op::SignIn(SignIn { secret: name.to_owned(), ..SignIn::default() });
            own.changes_entered(&op, None).is_some()
        };
        assert!(signs_in("lamp") && !signs_in("token"));
    }

    #[test]
    fn a_request_goes_to_a_named_host_or_exactly_where_the_user_entered() {
        let own = [
            Permission::Internet("*.discord.com".to_owned()),
            Permission::Internet("127.0.0.1".to_owned()),
            Permission::Entered("lamp".to_owned()),
        ];
        let entered = Entered::from([
            ("lamp".to_owned(), "http://homeassistant.local:8123".to_owned()),
            ("other".to_owned(), "https://other.net".to_owned()),
        ]);
        for (url, may) in [
            ("https://API.discord.com/x", true),
            ("http://api.discord.com/x", false),
            ("https://discord.com.evil.net/x", false),
            ("http://127.0.0.1:2999/x", true),
            ("http://homeassistant.local:8123/api/webhook/1", true),
            ("https://homeassistant.local:8123/", false),
            ("http://homeassistant.local/", false),
            ("http://homeassistant.local:8123@evil.net/", false),
            ("https://other.net/", false),
        ] {
            assert_eq!(reaches(&own, &entered, url), may, "{url}");
        }
        assert!(!reaches(&own, &Entered::new(), "http://homeassistant.local:8123/"));
        assert!(
            missing_for(&entered, "https://other.net/x").contains("may_reach_entered(\"other\"")
        );
        assert!(missing_for(&entered, "https://a.net/x").contains("may_reach(\"a.net\""));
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
        let page = Contribution::new("page", Place::Page, "Page");
        let page = Contribution { key: Some("Ctrl+M".to_owned()), ..page };
        assert_eq!(problems(vec![page, command("b", "Ctrl+M")]).len(), 1);
    }

    #[test]
    fn a_place_refuses_what_it_has_no_use_for() {
        let problems = |place: Place, does: Does| {
            let own = Contribution { does, ..Contribution::new("own", place, "Own") };
            Setup { contributions: vec![own], ..Setup::default() }.problems()
        };
        assert_eq!(problems(Place::Page, Does::Asks), [""; 0]);
        assert_eq!(problems(Place::Settings, Does::Asks), [""; 0]);
        assert_eq!(problems(Place::ClipMenu, Does::Runs), [""; 0]);
        let told = ["`own`: the place `Command` takes none that `Shows`"];
        assert_eq!(problems(Place::Command, Does::Shows), told);
        assert_eq!(problems(Place::Page, Does::Runs).len(), 1);
    }

    #[test]
    fn only_an_entry_that_runs_on_several_clips_has_a_button_for_a_selection() {
        let problems = |place: Place, one_clip: bool| {
            let in_selection_bar = Some(crate::place::SelectionButton::default());
            let own = Contribution::new("own", place, "Own");
            let own = Contribution { one_clip, in_selection_bar, ..own };
            Setup { contributions: vec![own], ..Setup::default() }.problems().len()
        };
        assert_eq!(problems(Place::ClipMenu, false), 0);
        assert_eq!((problems(Place::ClipMenu, true), problems(Place::GroupMenu, false)), (1, 1));
    }

    #[test]
    fn a_place_refuses_a_group_it_does_not_have() {
        let problems = |place: Place, keys: &[&str]| {
            let step = |key: &&str| Step { key: (*key).to_owned(), ..Step::default() };
            let group = Some(Group(keys.iter().map(step).collect()));
            let own = Contribution { group, ..Contribution::new("own", place, "Own") };
            Setup { contributions: vec![own], ..Setup::default() }.problems()
        };
        for place in [Place::ClipMenu, Place::GroupMenu, Place::Tray, Place::Page, Place::Settings]
        {
            assert_eq!(problems(place, &["uploads"]), [""; 0]);
        }
        assert_eq!(problems(Place::Details, &["organise"]), [""; 0]);
        let told = ["`own`: nothing stands in the group `share` in the place `Details`"];
        assert_eq!(problems(Place::Details, &["share"]), told);
        assert_eq!(problems(Place::Card, &["organise"]).len(), 1);
        let told = ["`own`: the group `daily` needs a word the user reads"];
        assert_eq!(problems(Place::ClipMenu, &["uploads", "daily"]), told);
        assert_eq!(problems(Place::WallTool, &["uploads"]), [""; 0], "it has its icon");
        let tables = Step { key: "tables".into(), word: "Tables".into(), ..Step::default() };
        let tool = |icon: Option<Icon>| {
            let group = Some(Group(vec![Step { icon, ..tables.clone() }]));
            let own = Contribution::new("own", Place::WallTool, "Own");
            Setup { contributions: vec![Contribution { group, ..own }], ..Setup::default() }
        };
        assert_eq!(tool(None).problems().len(), 1, "a button without a picture is none");
        assert_eq!(tool(Some(Icon::SKULL)).problems(), [""; 0]);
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
    fn an_id_is_never_the_name_of_a_device_or_the_apps_own() {
        for id in
            ["backspin", "con", "nul", "prn", "aux", "com1", "lpt9", "", "a--b", "../x", "Tags"]
        {
            assert!(!is_id(id), "{id}");
        }
        for id in ["tags", "backspin-tags", "com", "com12", "console", "con-man", "cs2"] {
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
    fn the_row_of_a_layer_is_found_by_its_english_words_in_every_language() {
        let said = |title: &str, search: &str| {
            let words = LayerWords { search: search.to_owned(), ..LayerWords::default() };
            let layer = Layer { words, ..Layer::default() };
            let layer = Contribution {
                layer: Some(Box::new(layer)),
                ..Contribution::new("mouse", Place::Overlay, title)
            };
            Package {
                setup: Setup { contributions: vec![layer], ..Setup::default() },
                ..Package::default()
            }
        };
        let mut own = said("Mouse overlay", "trail clicks");
        own.learns("de", said("Maus-Overlay", "Spur Klicks")).unwrap();
        let finds = |tag: &str| {
            let own = own.in_language(tag);
            let mouse = &own.setup.contributions[0];
            (mouse.title.clone(), mouse.layer.as_ref().unwrap().words.search.clone())
        };
        let german = "Spur Klicks Mouse overlay trail clicks".to_owned();
        assert_eq!(finds("de"), ("Maus-Overlay".to_owned(), german));
        assert_eq!(finds("en"), ("Mouse overlay".to_owned(), "trail clicks".to_owned()));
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

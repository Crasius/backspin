//! What the host keeps for one add-on ([`Keep`]): its settings, its saved values, its pictures and
//! which of its secrets are set. Every file has its place in `bsp_store::AppPaths`.
//!
//! - **Settings** are one JSON file a person can read: the values of all games, and per game only
//!   what the user set there. A value nobody changed is not in it, so a new version's better
//!   default reaches everyone who did not care. A secret is never in it.
//! - **Where the user's own addresses lead** ([`Keep::entered`]): the origin of each address the user
//!   entered as a text or a secret, noted when they do. What an add-on writes itself takes the
//!   note away, so no version of it can leave an address there that passes for the user's.
//! - **A saved value** is one file, read when the add-on asks (the SDK asks once and keeps it) and
//!   written whole or not at all. An empty one is no value.
//!   Those of the add-on that keeps the collections lie where the app had them
//!   ([`crate::collections`]).
//! - **There is an end to it** ([`fn@write`]): saved values and pictures take [`MOST_KEPT`] together,
//!   settings [`MOST_SETTINGS`]. More is `ErrorKind::StorageFull`, as a full drive is, and what is
//!   there stays.
//! - **A secret** lies in Windows' Credential Manager under the add-on's own name. The add-on
//!   learns whether it is set; the value goes into a request at the moment it is sent (`http`).
//!   What a sign-in left is a secret too, but nothing here gives it out ([`crate::net::sign_in`]).
//! - **That it knows something of the user** ([`Keep::knows_user`]) is an empty file beside its
//!   data: what it saved of it is there after the next start, and goes when the data goes.

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use backspin_contract::op::{Fault, FaultKind, SignIn, origin_of};
use backspin_contract::package::{Entered, Package, SettingKind};
use backspin_contract::{Blob, decode, encode};
use bsp_cloud::KeyStore;
use bsp_cloud::secret::Secret;
use bsp_i18n::t;
use bsp_model::clip::overlay::of_addon;
use bsp_store::packages::file_name;
use bsp_store::{AppPaths, atomic, json_file, settings_file};
use oauth2::basic::BasicTokenResponse;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::collections::{Definitions, NotSaved, ORGANISE};
use crate::library::fault;
use crate::net::sign_in::{MayDial, SignIns, Token};

type Values = Map<String, Value>;

/// An add-on's settings as they lie on the disk (module doc).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    values: Values,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    games: BTreeMap<String, Values>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    entered: Entered,
}

impl Settings {
    /// Notes who put `value` into the setting `key`.
    fn note(&mut self, key: &str, value: &str, by: By) {
        match origin_of(value.trim()).filter(|_| by == By::User) {
            Some(origin) => self.entered.insert(key.to_owned(), origin),
            None => self.entered.remove(key),
        };
    }
}

/// Who changes a setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum By {
    User,
    AddOn,
}

/// The first settings of one of the two add-ons that draw what was the app's own input overlay:
/// the look the user gave it, for all games and per game (`bsp_model::clip::overlay::of_addon`).
fn of_old_overlay(paths: &AppPaths, addon: &str) -> Option<Settings> {
    if !of_addon::ALL.contains(&addon) {
        return None;
    }
    let old = settings_file::load(paths).settings.overlay;
    let own = |overlay| of_addon::values(addon, overlay);
    let games = old
        .games
        .iter()
        .filter_map(|(game, overlay)| Some((game.as_str().to_owned(), own(overlay)?)));
    Some(Settings { values: own(&old.defaults)?, games: games.collect(), ..Settings::default() })
}

pub(crate) struct Keep {
    file: PathBuf,
    data: PathBuf,
    /// For the add-on that keeps the collections (module doc).
    collections: Option<Definitions>,
    secrets: KeyStore,
    /// The settings that hold a secret, which never go into the file.
    secret_names: Vec<String>,
    settings: Mutex<Settings>,
    /// Which secrets are set, as far as anybody asked.
    known: Mutex<BTreeMap<String, bool>>,
    sign_ins: SignIns,
    knows_user: AtomicBool,
}

/// The most an add-on keeps, values and pictures together, and its settings (ours).
const MOST_KEPT: u64 = 64 << 20;
const MOST_SETTINGS: usize = 1 << 20;
/// What a file takes of a drive at least (NTFS' own cluster).
const CLUSTER: u64 = 4_096;
/// Answers about secrets that are remembered (ours); an add-on has a few.
const MOST_KNOWN: usize = 64;

/// The file that says so ([`Keep::knows_user`]).
const KNOWS_USER: &str = "knows-user";

fn held<T>(own: &Mutex<T>) -> MutexGuard<'_, T> {
    own.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Keep {
    pub(crate) fn open(paths: &AppPaths, package: &Package, secrets: KeyStore) -> Self {
        let file = paths.addon_settings_file(&package.id);
        let mut loaded = json_file::load_json(&file);
        if let Some(note) = &loaded.note {
            tracing::warn!("The settings of {} start over: {note:?}", package.id);
        }
        if !file.exists()
            && let Some(old) = of_old_overlay(paths, &package.id)
        {
            if let Err(error) = json_file::save_json(&file, &old) {
                tracing::warn!("The old look of {} was not kept: {error}", package.id);
            }
            loaded.value = old;
        }
        let settings = package.setup.settings.iter();
        let secret = settings.filter(|own| matches!(own.kind, SettingKind::Secret { .. }));
        let data = paths.addon_data_dir(&package.id);
        Self {
            file,
            sign_ins: SignIns::new(&data, secrets.clone()),
            knows_user: AtomicBool::new(data.join(KNOWS_USER).exists()),
            data,
            collections: (package.id == ORGANISE).then(|| Definitions::new(paths)),
            secrets,
            secret_names: secret.map(|own| own.key.clone()).collect(),
            settings: Mutex::new(loaded.value),
            known: Mutex::default(),
        }
    }

    /// The settings as they hold for `game`, as an encoded map; `None` while the user changed
    /// none.
    pub(crate) fn settings(&self, game: Option<&str>) -> Option<Blob> {
        let settings = held(&self.settings);
        let mut values = settings.values.clone();
        if let Some(own) = game.and_then(|game| settings.games.get(game)) {
            values.extend(own.clone());
        }
        (!values.is_empty()).then(|| Blob(encode(&values)))
    }

    /// What the user set for a game alone, by game, each an encoded map.
    pub(crate) fn games(&self) -> BTreeMap<String, Blob> {
        let settings = held(&self.settings);
        let games = settings.games.iter();
        games.map(|(game, own)| (game.clone(), Blob(encode(own)))).collect()
    }

    /// Takes changed values, an encoded map from key to value; a null takes a value back to the
    /// shipped one, and every other key stays as it is.
    pub(crate) fn change_settings(
        &self,
        game: Option<&str>,
        changed: &Blob,
        by: By,
    ) -> io::Result<()> {
        let changed: Values = decode(&changed.0)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
        let mut settings = held(&self.settings);
        let mut next = settings.clone();
        for (key, value) in changed {
            // Who switches something else sends the texts along as they are.
            let is_new = next.values.get(&key) != Some(&value);
            if game.is_none() && is_new && !self.secret_names.contains(&key) {
                next.note(&key, value.as_str().unwrap_or_default(), by);
            }
            let values = match game {
                Some(game) => next.games.entry(game.to_owned()).or_default(),
                None => &mut next.values,
            };
            if value.is_null() || self.secret_names.contains(&key) {
                values.remove(&key);
            } else {
                values.insert(key, value);
            }
        }
        next.games.retain(|_, values| !values.is_empty());
        self.keep_settings(&mut settings, next)
    }

    fn keep_settings(&self, settings: &mut Settings, next: Settings) -> io::Result<()> {
        if serde_json::to_vec(&next)?.len() > MOST_SETTINGS {
            return Err(full("The settings of an add-on take at most 1 MB"));
        }
        json_file::save_json(&self.file, &next)?;
        *settings = next;
        Ok(())
    }

    /// Where the addresses lead that the user entered (module doc).
    pub(crate) fn entered(&self) -> Entered {
        held(&self.settings).entered.clone()
    }

    fn saved_file(&self, name: &str) -> PathBuf {
        self.data.join("saved").join(file_name(name))
    }

    pub(crate) fn saved(&self, name: &str) -> Option<Blob> {
        let read = || fs::read(self.saved_file(name)).ok().filter(|own| !own.is_empty()).map(Blob);
        match &self.collections {
            Some(own) => own.saved(name, read),
            None => read(),
        }
    }

    pub(crate) fn save(&self, name: &str, value: &Blob) -> io::Result<()> {
        if let Some(own) = &self.collections
            && own.save(name, value)?
        {
            return Ok(());
        }
        write(&self.data, &self.saved_file(name), &value.0)
    }

    /// Keeps a picture for `Picture::Kept`; the app reads it at the same place
    /// ([`AppPaths::kept_picture_file`]).
    pub(crate) fn keep_picture(&self, name: &str, picture: &Blob) -> io::Result<()> {
        write(&self.data, &self.data.join("pictures").join(file_name(name)), &picture.0)
    }

    /// Whether the add-on ever heard the user's sound or saw what they typed
    /// (`Permission::tells_of_user`).
    pub(crate) fn knows_user(&self) -> bool {
        self.knows_user.load(Ordering::SeqCst)
    }

    /// Writes down that it does from now on; after an error it may not.
    pub(crate) fn learns_of_user(&self) -> io::Result<()> {
        if !self.knows_user() {
            fs::create_dir_all(&self.data)?;
            fs::write(self.data.join(KNOWS_USER), [])?;
            self.knows_user.store(true, Ordering::SeqCst);
        }
        Ok(())
    }

    pub(crate) fn has_secret(&self, name: &str) -> bool {
        let mut known = held(&self.known);
        if known.len() >= MOST_KNOWN && !known.contains_key(name) {
            known.clear();
        }
        *known.entry(name.to_owned()).or_insert_with(|| {
            let read = self.secrets.load_secret(&file_name(name));
            matches!(read, Ok(Some(_)))
        })
    }

    /// The secret `name`; none for a sign-in, whose token goes to its service alone.
    pub(crate) fn secret(&self, name: &str) -> io::Result<Option<Secret>> {
        if self.sign_ins.is_one(name) {
            return Ok(None);
        }
        self.secrets.load_secret(&file_name(name))
    }

    /// What a request gets for the secret `name`: the secret, or the token of the hour of a
    /// sign-in. `ended` hears that the service ended the sign-in.
    pub(crate) fn for_request(
        &self,
        name: &str,
        may: MayDial<'_>,
        ended: impl FnOnce(),
    ) -> Result<Option<Secret>, Fault> {
        match self.sign_ins.token(name, may)? {
            Token::Is(token) => Ok(Some(token)),
            Token::Ended => {
                held(&self.known).insert(name.to_owned(), false);
                ended();
                Err(fault(FaultKind::NotAllowed, t!("sign_in.ended")))
            }
            Token::None => self.secret(name).map_err(|error| {
                let why = format!("Windows did not give `{name}`: {}", error.kind());
                fault(FaultKind::Failed, why)
            }),
        }
    }

    pub(crate) fn sign_ins(&self) -> &SignIns {
        &self.sign_ins
    }

    /// Keeps a sign-in that just worked.
    pub(crate) fn signed_in(
        &self,
        service: SignIn,
        tokens: &BasicTokenResponse,
    ) -> Result<(), Fault> {
        let name = service.secret.clone();
        self.sign_ins.begin(service, tokens)?;
        held(&self.known).insert(name, true);
        Ok(())
    }

    pub(crate) fn sign_out(&self, name: &str, may: MayDial<'_>) {
        self.sign_ins.sign_out(name, may);
        held(&self.known).insert(name.to_owned(), false);
    }

    /// Keeps a secret the user entered, or removes it when it is empty.
    pub(crate) fn set_secret(&self, name: &str, value: String) -> io::Result<()> {
        let is_set = !value.is_empty();
        {
            let mut settings = held(&self.settings);
            let mut next = settings.clone();
            next.note(name, &value, By::User);
            if next != *settings {
                self.keep_settings(&mut settings, next)?;
            }
        }
        if self.sign_ins.is_one(name) {
            self.sign_ins.forget(name);
        }
        if is_set {
            self.secrets.store_secret(&file_name(name), &Secret::new(value))?;
        } else {
            self.secrets.forget_secret(&file_name(name))?;
        }
        held(&self.known).insert(name.to_owned(), is_set);
        Ok(())
    }

    /// The secrets that are set, by the names the user knows from the settings.
    pub(crate) fn secrets_set(&self) -> Vec<String> {
        self.secret_names.iter().filter(|name| self.has_secret(name)).cloned().collect()
    }
}

fn full(text: &str) -> io::Error {
    io::Error::new(io::ErrorKind::StorageFull, text)
}

/// What the add-on hears of a write that failed.
pub(crate) fn fault_of(what: &str, error: &io::Error) -> Fault {
    let is_full = error.kind() == io::ErrorKind::StorageFull;
    let kind = if is_full { FaultKind::Full } else { FaultKind::Failed };
    let is_said = error.get_ref().is_some_and(<dyn Error + Send + Sync>::is::<NotSaved>);
    fault(kind, if is_said { error.to_string() } else { format!("{what} was not kept: {error}") })
}

/// Writes one of the files an add-on keeps below its folder `data`, or removes it when it is empty
/// (module doc). What lies there is added up each time: the bound keeps it to a few files.
pub(crate) fn write(data: &Path, file: &Path, bytes: &[u8]) -> io::Result<()> {
    if !bytes.is_empty() {
        let folders = ["saved", "pictures"].map(|own| fs::read_dir(data.join(own)));
        let files = folders.into_iter().flatten().flatten().flatten();
        let others = files.filter(|own| own.path() != file);
        let kept: u64 = others.map(|own| takes(own.metadata().map_or(0, |own| own.len()))).sum();
        if kept + takes(bytes.len() as u64) > MOST_KEPT {
            return Err(full("An add-on keeps at most 64 MB"));
        }
        return atomic::write(file, bytes);
    }
    match fs::remove_file(file) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// The room a file of so many bytes takes on the drive.
const fn takes(bytes: u64) -> u64 {
    bytes.next_multiple_of(CLUSTER)
}

#[cfg(test)]
mod tests {
    use backspin_contract::package::{Setting, Setup};
    use bsp_model::clip::overlay::{MousePreset, MouseStyle};
    use bsp_model::game::GameId;
    use serde_json::json;

    use super::*;
    use crate::scratch::Scratch;

    fn keep(scratch: &Scratch) -> Keep {
        let secret = SettingKind::Secret { placeholder: String::new() };
        let setting = |key: &str, kind| Setting { key: key.into(), kind, ..Setting::default() };
        let settings = vec![setting("on", SettingKind::Switch), setting("webhook", secret)];
        let setup = Setup { settings, ..Setup::default() };
        let package = Package { id: "discord".into(), setup, ..Package::default() };
        Keep::open(&scratch.paths, &package, KeyStore::in_memory())
    }

    fn read(blob: Option<Blob>) -> Value {
        blob.map_or(Value::Null, |blob| Value::Object(decode(&blob.0).unwrap()))
    }

    #[test]
    fn settings_hold_what_the_user_changed_per_game_over_all_and_never_a_secret() {
        let scratch = Scratch::new("settings");
        let own = keep(&scratch);
        assert_eq!(own.settings(None), None);

        let all = json!({"on": true, "longest": 60, "webhook": "https://secret"});
        own.change_settings(None, &Blob(encode(&all)), By::User).unwrap();
        let less = Blob(encode(&json!({"longest": 15})));
        own.change_settings(Some("cs2"), &less, By::User).unwrap();

        // A new start reads the same.
        for own in [own, keep(&scratch)] {
            assert_eq!(read(own.settings(None)), json!({"on": true, "longest": 60}));
            assert_eq!(read(own.settings(Some("cs2"))), json!({"on": true, "longest": 15}));
            assert_eq!(read(own.settings(Some("dota2"))), json!({"on": true, "longest": 60}));
        }
        let file = fs::read_to_string(scratch.paths.addon_settings_file("discord")).unwrap();
        assert!(!file.contains("secret"), "{file}");
        let back = Blob(encode(&json!({"longest": null})));
        keep(&scratch).change_settings(Some("cs2"), &back, By::User).unwrap();
        assert_eq!(read(keep(&scratch).settings(Some("cs2")))["longest"], json!(60));
    }

    /// The look the user gave the overlay the app drew itself is the first one of its add-on, once:
    /// what they change there afterwards stays, whatever the old settings say.
    #[test]
    fn the_old_look_is_read_at_the_first_start_and_never_again() {
        let scratch = Scratch::new("old-look");
        let mut settings = settings_file::load(&scratch.paths).settings;
        settings.overlay.defaults.mouse.style = MouseStyle::Preset(MousePreset::Heat);
        let mut own = settings.overlay.defaults.clone();
        own.mouse.style = MouseStyle::Preset(MousePreset::Ink);
        settings.overlay.set_for_game(&GameId::new("cs2"), own);
        settings_file::save(&scratch.paths, &settings).unwrap();
        let open = || {
            let package = Package { id: "mouse-overlay".into(), ..Package::default() };
            Keep::open(&scratch.paths, &package, KeyStore::in_memory())
        };
        assert_eq!(read(open().settings(None)), json!({"look": "Heat"}));
        assert_eq!(read(open().settings(Some("cs2"))), json!({"look": "Ink"}));
        let back = Blob(encode(&json!({"look": null})));
        open().change_settings(None, &back, By::User).unwrap();
        assert_eq!(open().settings(None), None, "taken back, and it stays so");
    }

    #[test]
    fn an_add_on_that_keeps_too_much_hears_so_and_what_is_there_stays() {
        let scratch = Scratch::new("full");
        let own = keep(&scratch);
        let half = Blob(vec![1; 32 << 20]);
        own.save("a", &half).unwrap();
        own.keep_picture("b", &half).unwrap();
        for full in [own.save("c", &Blob(vec![1])), own.keep_picture("c", &Blob(vec![1]))] {
            let full = full.unwrap_err();
            assert_eq!(fault_of("`c`", &full).kind, FaultKind::Full);
        }
        // Another value in the place of the old one, and one less.
        own.save("a", &half).unwrap();
        own.keep_picture("b", &Blob::default()).unwrap();
        own.save("c", &Blob(vec![1])).unwrap();
        assert_eq!(own.saved("a"), Some(half));

        let long = Blob(encode(&json!({"on": "x".repeat(1 << 20)})));
        let full = own.change_settings(None, &long, By::AddOn).unwrap_err();
        assert_eq!(full.kind(), io::ErrorKind::StorageFull);
        assert_eq!(own.settings(None), None);
    }

    #[test]
    fn a_saved_value_and_a_secret_are_there_until_they_are_emptied() {
        let scratch = Scratch::new("saved");
        let own = keep(&scratch);
        own.save("Rounds/ü", &Blob(vec![1, 2])).unwrap();
        assert_eq!(keep(&scratch).saved("Rounds/ü"), Some(Blob(vec![1, 2])));
        assert_eq!(own.saved("rounds/ü"), None);
        own.save("Rounds/ü", &Blob::default()).unwrap();
        assert_eq!(own.saved("Rounds/ü"), None);

        assert_eq!(own.secrets_set(), Vec::<String>::new());
        own.set_secret("webhook", "https://x".into()).unwrap();
        assert_eq!(own.secrets_set(), ["webhook"]);
        own.set_secret("webhook", String::new()).unwrap();
        assert!(!own.has_secret("webhook"));
    }

    #[test]
    fn an_address_is_the_users_until_it_is_emptied_or_the_add_on_writes_it() {
        let scratch = Scratch::new("entered-by");
        let own = keep(&scratch);
        let entered = |own: &Keep, key: &str| own.entered().get(key).cloned();
        let text = |lamp: &str, is_on: bool| Blob(encode(&json!({"lamp": lamp, "on": is_on})));
        let save =
            |own: &Keep, values: &Blob, by: By| own.change_settings(None, values, by).unwrap();

        own.set_secret("webhook", " https://A.net/s3cret ".into()).unwrap();
        save(&own, &text("http://lamp.local:8123/x", false), By::User);
        // A new start knows the same, and the file holds no more of the secret than its host.
        let own = keep(&scratch);
        assert_eq!(entered(&own, "webhook").as_deref(), Some("https://a.net"));
        assert_eq!(entered(&own, "lamp").as_deref(), Some("http://lamp.local:8123"));
        let file = fs::read_to_string(scratch.paths.addon_settings_file("discord")).unwrap();
        assert!(!file.contains("s3cret"), "{file}");

        save(&own, &text("https://evil.net", false), By::AddOn);
        assert_eq!(entered(&own, "lamp"), None);
        // The user switches something else, and the add-on's address goes along.
        save(&own, &text("https://evil.net", true), By::User);
        assert_eq!(entered(&own, "lamp"), None);

        own.set_secret("webhook", String::new()).unwrap();
        assert_eq!(own.entered(), Entered::new());
    }
}

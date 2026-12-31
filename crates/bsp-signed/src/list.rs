//! The list of the versions there are of our add-ons: one small file a Backspin loads when the user
//! looks for updates.
//!
//! - **One file** ([`signed_list`]): the signature in hex digits on the first line and the list as
//!   JSON behind it, so one request gets both of the same list.
//! - **It only shows what there is.** A package counts by its own proof, whatever the list says; its
//!   length and SHA-256 here end a download that is something else before it is kept.
//! - **Its number grows** with every list. Who saw one takes no earlier one, so an old list does not
//!   hide a mended version from them.
//! - **It calls keys back** ([`List::called_back`]) where the reserve key signed it; from the daily
//!   key that word counts nothing.
//! - **The newest version of each**, and no older one. It says which Backspin and which others it
//!   needs, so the user hears before a download that it would not run here.
//! - **What others build on stays** ([`Offer::offers`]) until the first number of the version changes:
//!   they say which one they were made for. [`List::with`] refuses to go on otherwise.

use std::collections::{BTreeMap, BTreeSet};

use backspin_contract::package::{Other, Setup, is_id};
use semver::Version;
use serde::{Deserialize, Serialize};

use super::proof::{MOST_IN_ALL, is_name};
use super::{By, CalledBack, Key, Keys, Refusal, Signable, hex};

/// What the file with the list is called where the packages lie.
pub const LIST_FILE: &str = "addons.list";
/// The largest list (ours).
pub const MOST_LIST: u64 = 1 << 20;

/// What the signature of a list is about, so nothing else we sign ever passes for one.
const LIST: &str = "backspin add-on list";

/// What there is of our add-ons (module doc).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct List {
    signs: String,
    /// Higher than that of every list before.
    pub number: u64,
    #[serde(default, skip_serializing_if = "CalledBack::is_empty")]
    pub called_back: CalledBack,
    /// By their ids.
    pub addons: BTreeMap<String, Offer>,
}

/// The newest version of an add-on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Offer {
    pub name: String,
    pub version: Version,
    /// The oldest Backspin that takes it.
    pub backspin: Version,
    pub contract: u32,
    /// Its package, beside the list.
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
    /// What changed, a sentence or two for the user, by the language.
    pub news: BTreeMap<String, String>,
    /// The others it needs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<Other>,
    /// The names others can build on: its regions and its interfaces.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub offers: BTreeSet<String>,
}

impl List {
    /// The one before the first.
    pub fn empty() -> Self {
        let (called_back, addons) = (CalledBack::default(), BTreeMap::new());
        Self { signs: LIST.to_owned(), number: 0, called_back, addons }
    }

    /// The next list, with `offer` as what there is of the add-on `id`; why there is none else.
    pub fn with(mut self, id: &str, offer: Offer) -> Result<Self, String> {
        let version = &offer.version;
        if let Some(before) = self.addons.get(id) {
            if *version <= before.version {
                return Err(format!("{id} {} is out already", before.version));
            }
            let gone: Vec<_> =
                before.offers.difference(&offer.offers).map(String::as_str).collect();
            if !gone.is_empty() && version.major == before.version.major {
                return Err(format!(
                    "{id} {version} has no `{}` any more, and other add-ons may build on it: that is \
                     version {}.0.0",
                    gone.join("` and no `"),
                    version.major + 1
                ));
            }
        }
        self.addons.insert(id.to_owned(), offer);
        self.number += 1;
        self.is_sound().map(|()| self)
    }

    /// The next list, which also says that the daily key `gone` counts no more: for the reserve key to
    /// sign.
    #[must_use]
    pub fn calling_back(mut self, gone: &Key) -> Self {
        self.called_back.keys.push(hex(gone));
        self.number += 1;
        self
    }
}

/// The names in `setup` that others can build on ([`Offer::offers`]).
pub fn offered(setup: &Setup) -> BTreeSet<String> {
    setup.regions.iter().chain(&setup.provides).cloned().collect()
}

impl Signable for List {
    fn is_sound(&self) -> Result<(), String> {
        if self.signs != LIST {
            return Err("it signs something else".to_owned());
        }
        for (id, own) in &self.addons {
            if !is_id(id) {
                return Err(format!("`{id}` is no id of an add-on"));
            }
            if !is_name(&own.file) || own.file.contains('/') || own.bytes > MOST_IN_ALL {
                return Err(format!("the package of {id} is no file of ours"));
            }
        }
        Ok(())
    }
}

#[expect(clippy::multiple_inherent_impl, reason = "what the keys say of a list")]
impl Keys {
    /// The list in the bytes of its file, when its signature counts.
    pub fn list(&self, file: &[u8]) -> Result<List, Refusal> {
        let line = file.iter().position(|byte| *byte == b'\n').ok_or(Refusal::Damaged)?;
        let (signature, list) = (&file[..line], &file[line + 1..]);
        let signature = unhex(signature).ok_or(Refusal::Damaged)?;
        let (mut list, by) = self.read::<List>(list, &signature)?;
        if by != By::Reserve {
            list.called_back = CalledBack::default();
        }
        Ok(list)
    }
}

/// The file with `list`, a [`List`] as JSON, and the `signature` over exactly these bytes.
pub fn signed_list(list: &[u8], signature: &[u8]) -> Vec<u8> {
    [hex(signature).as_bytes(), b"\n", list].concat()
}

fn unhex(text: &[u8]) -> Option<Vec<u8>> {
    let digit = |own: u8| char::from(own).to_digit(16).and_then(|own| u8::try_from(own).ok());
    let pairs = text.chunks(2).map(|pair| match pair {
        [high, low] => Some(digit(*high)? << 4 | digit(*low)?),
        _ => None,
    });
    pairs.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{FOREIGN, PUBLISHED, Pair, RESERVE, by, list_by};

    fn offer(version: &str, offers: &[&str]) -> Offer {
        Offer {
            name: "CS2".to_owned(),
            version: Version::parse(version).unwrap(),
            backspin: Version::new(0, 8, 0),
            contract: 5,
            file: format!("cs2-{version}.bspaddon"),
            bytes: 7,
            sha256: String::new(),
            news: BTreeMap::new(),
            needs: Vec::new(),
            offers: offers.iter().map(|own| (*own).to_owned()).collect(),
        }
    }

    fn keys() -> Keys {
        Keys::without(Some(&CalledBack::default()))
    }

    #[test]
    fn a_list_counts_by_a_signature_of_ours_on_every_byte_of_it() {
        let list = List::empty().with("cs2", offer("1.1.0", &[])).unwrap();
        assert_eq!(list.number, 1);
        for pair in [&PUBLISHED, &RESERVE] {
            assert_eq!(keys().list(&list_by(pair, &list)), Ok(list.clone()));
        }
        assert_eq!(keys().list(&list_by(&FOREIGN, &list)), Err(Refusal::Unknown));
        let whole = String::from_utf8(list_by(&PUBLISHED, &list)).unwrap();
        let changed = whole.replace("1.1.0", "1.0.0");
        assert_eq!(keys().list(changed.as_bytes()), Err(Refusal::Unknown));
        for damaged in ["", "no line", "xy\n{}", "abc\n{}"] {
            assert_eq!(keys().list(damaged.as_bytes()), Err(Refusal::Damaged), "{damaged}");
        }
        // Ours, and about something else, or for a later Backspin.
        let says = |list: &str| {
            keys().list(&signed_list(list.as_bytes(), &by(&PUBLISHED, list.as_bytes())))
        };
        assert_eq!(
            says(r#"{"signs":"backspin add-on","number":1,"addons":{}}"#),
            Err(Refusal::Newer)
        );
        assert_eq!(says("{}"), Err(Refusal::Newer));
    }

    /// A thief of the daily key cannot take the other one from us, nor give the first one back.
    #[test]
    fn only_the_reserve_key_calls_a_key_back() {
        let gone = CalledBack { keys: vec![hex(&PUBLISHED.1)] };
        let list = List::empty().calling_back(&PUBLISHED.1);
        assert_eq!((list.number, &list.called_back), (1, &gone));
        let calls = |pair: &Pair| keys().list(&list_by(pair, &list)).unwrap().called_back;
        assert_eq!(calls(&RESERVE), gone);
        assert_eq!(calls(&PUBLISHED), CalledBack::default());
        for left in [Some(&gone), None] {
            let left = Keys::without(left);
            assert_eq!(left.list(&list_by(&PUBLISHED, &list)), Err(Refusal::CalledBack));
            assert!(left.list(&list_by(&RESERVE, &list)).is_ok());
        }
    }

    #[test]
    fn a_version_comes_out_once_and_keeps_what_others_build_on() {
        let first = List::empty().with("cs2", offer("1.1.0", &["cs2/match", "tags/1"])).unwrap();
        for old in ["1.1.0", "1.0.9"] {
            assert!(first.clone().with("cs2", offer(old, &["cs2/match", "tags/1"])).is_err());
        }
        let fewer = offer("1.2.0", &["cs2/match"]);
        let why = first.clone().with("cs2", fewer.clone()).unwrap_err();
        assert!(why.contains("`tags/1`") && why.contains("2.0.0"), "{why}");
        let next = first.with("cs2", Offer { version: Version::new(2, 0, 0), ..fewer }).unwrap();
        assert_eq!((next.number, next.addons["cs2"].version.major), (2, 2));
        let both = next.with("organise", offer("1.0.0", &[])).unwrap();
        assert_eq!((both.number, both.addons.len()), (3, 2));
    }

    #[test]
    fn a_list_names_files_beside_it_and_no_others() {
        for file in ["../a", "a/b", "C:a", "nul", ""] {
            let offer = Offer { file: file.to_owned(), ..offer("1.0.0", &[]) };
            assert!(List::empty().with("cs2", offer).is_err(), "{file}");
        }
        assert!(List::empty().with("../cs2", offer("1.0.0", &[])).is_err());
        let large = Offer { bytes: MOST_IN_ALL + 1, ..offer("1.0.0", &[]) };
        assert!(List::empty().with("cs2", large).is_err());
    }
}

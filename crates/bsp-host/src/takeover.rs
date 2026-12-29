//! What a user already had before the storages were add-ons of the host: the settings, the keys and
//! the sign-in of the three programs that kept clips elsewhere until version 0.7. The user's clips
//! go on to where they went, under the same rules, and nobody is asked anything again.
//!
//! **Each add-on is taken over once** (`Choices::taken_over`). One whose old files or secrets did
//! not read, or whose new ones were not written, is tried again at every start, until it worked or
//! the user has set it up anew: what they typed since counts.
//!
//! | Add-on | Its settings lay in | Its secret, in the user's own store |
//! |---|---|---|
//! | `s3-storage` | `addons\cloud-s3\settings.json` | both halves of the key, under the target's id |
//! | `network-share` | `addons\share\settings.json` | user and password, as [`SHARE`] |
//! | `backspin-cloud` | `addons\backspin-cloud\settings.json` | the refresh token, as [`SESSION`] |
//!
//! - **The journals and the copies** need nothing: the engine works in the same folder under the
//!   same names (`bsp_store::packages::name_in_sidecars`). Only a bucket's copies were recorded
//!   under an id of the old page, which the engine is told ([`Before`]).
//! - **Going back works without typing anything.** Nothing of the old programs is changed: their
//!   settings files and the entries of their secrets stay. The add-ons get copies of the keys and of
//!   the login, so another bucket here leaves the old one its own. A refresh token is spent by each
//!   use, so of that there is one: both programs keep the sign-in in the old entry
//!   (`crate::net::sign_in::SignIns::take_over`).
//! - **The public links** of Backspin Cloud lay in `shares.json` beside its settings. The add-on gets
//!   them as its own list, and the engine the files that exist for them alone.
//! - **The collections** lay in `collections.json` beside the settings, and which of them a clip is in
//!   in the clip's own file. The add-on `organise` finds the first as its own list
//!   ([`collections`]), the second as its own fact ([`filed`]). Neither file is written.
//! - **What the user chose** the add-ons find as they save it themselves, to the bit a second and the
//!   minute: the rules and the line ([`CHOSEN`]), the bucket ([`BUCKET`]), the folder ([`FOLDER`])
//!   and what a link plays ([`SHARING`]). A speed limit counts when the user set it, as it did before.

use std::io;

use backspin_contract::clip::{self as contract, Span};
use backspin_contract::op::SignIn;
use backspin_contract::storage::{
    Age, AgeUnit, Days, Folder, Hours, Line, Published, Quality, Rules, S3, Signed, Target,
};
use backspin_contract::{Blob, encode};
use bsp_cloud::files::load_settings;
use bsp_cloud::settings::{
    self as old, Addressing, AfterUpload, CloudSettings, NetworkLimits, S3Provider, TargetCheck,
    TargetId, TargetKind, UploadAge, UploadKinds,
};
use bsp_model::addon::AddonId;
use bsp_model::collection::CollectionId;
use bsp_model::ids::ClipId;
use bsp_model::units::Bitrate;
use bsp_storage::storage::{Before, keep_link_files};
use bsp_store::packages::name_in_sidecars;
use bsp_store::{AppPaths, json_file, settings_file};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::keep::Keep;

/// The add-ons that go on from a program before them.
pub(crate) const STORAGES: [&str; 3] = ["s3-storage", "network-share", "backspin-cloud"];

/// What the refresh token of Backspin Cloud was kept as.
const SESSION: &str = "backspin-cloud.sign-in";
/// The secret the add-on names for it.
const ACCOUNT: &str = "account";
/// The value the add-on of Backspin Cloud keeps of its account.
const KNOWN: &str = "Known";
/// Where that token is renewed and ended, and the app's id there.
const CLOUD: &str = "https://cloud.backspin-clips.com/connect";
const CLIENT: &str = "backspin-desktop";
/// The network share's name: of its folder, its login and its one place.
const SHARE: &str = "share";

/// The settings of a program with one place: the network share's and Backspin Cloud's.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Old {
    upload_after: UploadAge,
    kinds: UploadKinds,
    /// The network share.
    place: Option<Share>,
    /// Backspin Cloud.
    after_upload: AfterUpload,
    network: NetworkLimits,
    link_quality: Plays,
    account: Option<TargetId>,
}

/// What a link of Backspin Cloud played, also by the names of version 0.7.3.
#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Plays {
    #[default]
    #[serde(alias = "raw")]
    Original,
    High,
    Balanced,
    #[serde(alias = "everywhere")]
    Small,
}

impl From<Plays> for Quality {
    fn from(own: Plays) -> Self {
        match own {
            Plays::Original => Self::Original,
            Plays::High => Self::High,
            Plays::Balanced => Self::Balanced,
            Plays::Small => Self::Small,
        }
    }
}

#[derive(Deserialize)]
struct Share {
    folder: String,
    #[serde(default)]
    access: Access,
    #[serde(default)]
    after_upload: AfterUpload,
    #[serde(default)]
    last_check: Option<TargetCheck>,
}

#[derive(Default, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Access {
    #[default]
    Windows,
    Saved,
}

/// The links Backspin Cloud knew, and the files that had to go.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Shares {
    links: Vec<OldLink>,
    leftovers: Vec<Leftover>,
}

#[derive(Deserialize)]
struct OldLink {
    account: TargetId,
    id: String,
    url: String,
    object: String,
    #[serde(default)]
    is_blocked: bool,
    #[serde(default)]
    made: Option<OldMade>,
    #[serde(default)]
    clip: Option<ClipId>,
}

#[derive(Deserialize)]
struct OldMade {
    clip: ClipId,
    video: OldVideo,
    played: Played,
    extras: Vec<String>,
}

#[derive(Deserialize)]
struct OldVideo {
    size: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Played {
    object_id: String,
    poster_id: Option<String>,
    preview_id: Option<String>,
    preview_count: u32,
    quality: String,
    length_ms: i64,
    width: u32,
    height: u32,
    fps: f64,
    codecs: String,
}

#[derive(Deserialize)]
struct Leftover {
    account: TargetId,
    object: String,
}

/// A link as the add-on keeps it, in its list [`LINKS`].
#[derive(Serialize)]
struct Link {
    account: String,
    id: String,
    url: String,
    video: String,
    is_blocked: bool,
    clip: Option<contract::ClipId>,
    made: Option<Made>,
}

#[derive(Serialize)]
struct Made {
    published: Published,
    bytes: u64,
}

const LINKS: &str = "Links";

/// The rules and the line, as each of the three saves them.
#[derive(Serialize)]
struct Chosen {
    rules: Rules,
    line: Line,
}

/// The add-ons' own names for what they save (module doc).
const CHOSEN: &str = "Chosen";
const BUCKET: &str = "Bucket";
const FOLDER: &str = "Share";
const SHARING: &str = "Sharing";

impl From<Played> for Published {
    fn from(own: Played) -> Self {
        Self {
            video: own.object_id,
            picture: own.poster_id,
            preview: own.preview_id,
            previews: own.preview_count,
            is_encoded: own.quality == "everywhere",
            length: Span(own.length_ms),
            width: own.width,
            height: own.height,
            fps: own.fps,
            codecs: own.codecs,
        }
    }
}

/// Gives the add-on `id` what the program before it knew: whether that was switched on, or `None`
/// when there was none.
pub(crate) fn take_over(id: &str, paths: &AppPaths, keep: &Keep) -> io::Result<Option<bool>> {
    let was_there = match id {
        "s3-storage" => bucket(paths, keep)?,
        "network-share" => folder(paths, keep)?,
        "backspin-cloud" => cloud(paths, keep)?,
        _ => false,
    };
    let is_on = || settings_file::load(paths).settings.addons.enabled(name_in_sidecars(id));
    Ok(was_there.then(is_on))
}

/// Whether the add-on `id` has a place already: what is taken over is written last, so the user set
/// it up themselves.
pub(crate) fn is_set_up(id: &str, keep: &Keep) -> bool {
    match id {
        "s3-storage" => keep.saved(BUCKET).is_some(),
        "network-share" => keep.saved(FOLDER).is_some(),
        _ => keep.sign_ins().is_one(ACCOUNT),
    }
}

/// The add-on that keeps the collections, and what it saves them as.
const ORGANISE: &str = "organise";
const SHELF: &str = "Shelf";

/// Gives [`ORGANISE`] the collections the user had before it, unless it has some of its own. A
/// file that cannot be read stays as it is and is tried again at the next start.
pub(crate) fn collections(paths: &AppPaths, id: &str, keep: &Keep) -> io::Result<()> {
    let file = paths.config_dir().join("collections.json");
    if id != ORGANISE || !file.exists() || keep.saved(SHELF).is_some() {
        return Ok(());
    }
    let tree: Value = serde_json::from_slice(&std::fs::read(file)?)?;
    keep.save(SHELF, &Blob(encode(&json!({ "tree": tree }))))
}

/// The collections a clip was put into before [`ORGANISE`] kept them, as that writes them. They are
/// read from the clip's own file each time, so one that comes back from a storage years later is
/// still in its place.
pub(crate) fn filed(own: &[CollectionId]) -> Option<(String, Blob)> {
    let own: Vec<String> = own.iter().map(ToString::to_string).collect();
    let fact = || Blob(encode(&json!({ "collections": own })));
    (!own.is_empty()).then(|| (format!("{ORGANISE}/filed"), fact()))
}

fn save(keep: &Keep, name: &str, value: &impl Serialize) -> io::Result<()> {
    keep.save(name, &Blob(encode(value)))
}

fn bucket(paths: &AppPaths, keep: &Keep) -> io::Result<bool> {
    let old = load_settings(paths).settings;
    if old == CloudSettings::default() {
        return Ok(false);
    }
    let target = old.targets.into_iter().next();
    let after = target.as_ref().map(|own| own.after_upload).unwrap_or_default();
    let rules = rules(old.upload_after, old.kinds, after);
    save(keep, CHOSEN, &Chosen { rules, line: line(&old.network) })?;
    let Some(target) = target else { return Ok(true) };
    let TargetKind::S3(own) = target.kind;
    if let Some(keys) = keep.secrets_before().load(&target.id)? {
        keep.set_secret("key_id", keys.access_key_id().to_owned())?;
        keep.set_secret("key", keys.secret_key().to_owned())?;
    }
    let provider = match own.provider {
        S3Provider::AmazonS3 => "AmazonS3",
        S3Provider::BackblazeB2 => "BackblazeB2",
        S3Provider::CloudflareR2 => "CloudflareR2",
        S3Provider::MinIo => "MinIo",
        S3Provider::Other => "Other",
    };
    let is_in_host = own.addressing == Addressing::VirtualHost;
    let bucket = json!({
        "provider": provider,
        "name": target.name,
        "endpoint": own.endpoint,
        "region": own.region,
        "bucket": own.bucket,
        "folder": own.prefix,
        "is_in_host": is_in_host,
        "cache": old.playback.cache_budget.as_bytes(),
    });
    // As the add-on says it.
    let place = Target::S3(S3 {
        endpoint: own.endpoint,
        region: own.region,
        bucket: own.bucket,
        folder: own.prefix,
        is_bucket_in_host: is_in_host,
        key_id: "key_id".to_owned(),
        key: "key".to_owned(),
    });
    let (check, measured) = (target.last_check, old.network.measured);
    let before = Before { name: Some(target.id), check, measured };
    before.keep(paths, &AddonId::cloud_s3(), &place)?;
    save(keep, BUCKET, &bucket)?;
    Ok(true)
}

fn folder(paths: &AppPaths, keep: &Keep) -> io::Result<bool> {
    let id = AddonId::new(SHARE).ok_or(io::ErrorKind::InvalidInput)?;
    let Some(old) = load(paths, &id) else { return Ok(false) };
    let after = old.place.as_ref().map(|own| own.after_upload).unwrap_or_default();
    let rules = rules(old.upload_after, old.kinds, after);
    save(keep, CHOSEN, &Chosen { rules, line: Line::default() })?;
    let Some(own) = old.place else { return Ok(true) };
    let mut folder = Folder { path: own.folder.trim().to_owned(), ..Folder::default() };
    let signs_in = own.access == Access::Saved;
    if signs_in
        && let Some(login) = keep.secrets_before().load_secret(SHARE)?
        && let Some((user, password)) = login.expose().split_once('\n')
    {
        (folder.user, folder.password) = (user.to_owned(), "password".to_owned());
        keep.set_secret("password", password.to_owned())?;
    }
    let share = json!({ "folder": folder.path, "signs_in": signs_in, "user": folder.user });
    let before = Before { check: own.last_check, ..Before::default() };
    before.keep(paths, &id, &Target::Folder(folder))?;
    save(keep, FOLDER, &share)?;
    Ok(true)
}

fn cloud(paths: &AppPaths, keep: &Keep) -> io::Result<bool> {
    let id = AddonId::new("backspin-cloud").ok_or(io::ErrorKind::InvalidInput)?;
    let Some(old) = load(paths, &id) else { return Ok(false) };
    let rules = rules(old.upload_after, old.kinds, old.after_upload);
    save(keep, CHOSEN, &Chosen { rules, line: line(&old.network) })?;
    save(keep, SHARING, &json!({ "quality": Quality::from(old.link_quality) }))?;
    links(paths, &id, keep)?;
    if let Some(account) = old.account.filter(TargetId::is_valid) {
        // What the service said last, so the page and the menus know the plan before its next word.
        let file = paths.addon_dir(&id).join("account.json");
        let seen = json_file::load_json::<Option<serde_json::Value>>(&file).value;
        save(keep, KNOWN, &json!({ "account": account.as_str(), "seen": seen }))?;
        let place = Target::Signed(Signed { account: account.as_str().to_owned() });
        let before = Before { measured: old.network.measured, ..Before::default() };
        before.keep(paths, &id, &place)?;
    }
    if keep.secrets_before().load_secret(SESSION)?.is_some() {
        keep.sign_ins().take_over(&sign_in(), SESSION)?;
    }
    Ok(true)
}

/// The public links (module doc).
fn links(paths: &AppPaths, id: &AddonId, keep: &Keep) -> io::Result<()> {
    let file = paths.addon_dir(id).join("shares.json");
    // An attempt before this one may have got as far as here, and the user made links since.
    if !file.exists() || keep.saved(LINKS).is_some() {
        return Ok(());
    }
    let Shares { links, leftovers } = json_file::load_json::<Shares>(&file).value;
    let mut files: Vec<_> = leftovers.into_iter().map(|own| (own.account, own.object)).collect();
    let mut own = Vec::new();
    for old in links {
        let clip = old.made.as_ref().map(|made| made.clip).or(old.clip);
        let made = old.made.map(|made| {
            files.extend(made.extras.into_iter().map(|object| (old.account.clone(), object)));
            Made { published: made.played.into(), bytes: made.video.size }
        });
        own.push(Link {
            account: old.account.as_str().to_owned(),
            id: old.id,
            url: old.url,
            video: old.object,
            is_blocked: old.is_blocked,
            clip: clip.map(|clip| contract::ClipId(clip.as_u128())),
            made,
        });
    }
    keep_link_files(paths, id, files)?;
    keep.save(LINKS, &Blob(encode(&own)))
}

/// The sign-in the refresh token belongs to, as the add-on names it.
fn sign_in() -> SignIn {
    SignIn {
        secret: ACCOUNT.to_owned(),
        page: format!("{CLOUD}/authorize"),
        tokens: format!("{CLOUD}/token"),
        ends: format!("{CLOUD}/revoke"),
        client: CLIENT.to_owned(),
        scope: "offline_access".to_owned(),
        ..SignIn::default()
    }
}

/// The old settings of the program `id`, when it had any.
fn load(paths: &AppPaths, id: &AddonId) -> Option<Old> {
    let file = paths.addon_dir(id).join("settings.json");
    file.exists().then(|| json_file::load_json::<Old>(&file).value)
}

fn rules(age: UploadAge, kinds: UploadKinds, after: AfterUpload) -> Rules {
    let unit = match age.unit {
        old::AgeUnit::Days => AgeUnit::Days,
        old::AgeUnit::Weeks => AgeUnit::Weeks,
        old::AgeUnit::Months => AgeUnit::Months,
    };
    Rules {
        after: Age { count: age.count, unit },
        auto_clips: kinds.auto_clips,
        own_clips: kinds.manual_clips,
        recordings: kinds.recordings,
        frees_space: after == AfterUpload::Remove,
    }
}

fn line(own: &NetworkLimits) -> Line {
    let bps = |rate: Bitrate| u64::from(rate.as_bps());
    let hours = own.hours.iter().map(|own| Hours {
        days: Days::of((0..7).filter(|day| own.days.contains(*day))),
        from: own.start,
        to: own.end,
    });
    Line {
        most: own.rate_limit.filter(|_| own.by_hand.rate_limit).map(bps),
        speed: own.line.map(bps),
        metered: own.metered,
        hours: hours.collect(),
    }
}

#[cfg(test)]
mod from_main;

#[cfg(test)]
mod tests {
    use backspin_contract::decode;
    use backspin_contract::package::{Package, Setting, SettingKind, Setup};
    use bsp_cloud::KeyStore;
    use bsp_cloud::secret::{S3Keys, Secret};
    use bsp_store::atomic;

    use super::*;
    use crate::scratch::Scratch;
    use crate::world::World;

    fn keep(scratch: &Scratch, id: &str, secrets: &[&str]) -> Keep {
        keep_in(KeyStore::in_memory(), scratch, id, secrets)
    }

    /// The same over the user's `store`.
    pub(super) fn keep_in(store: KeyStore, scratch: &Scratch, id: &str, secrets: &[&str]) -> Keep {
        let secret = |key: &&str| Setting {
            key: (*key).to_owned(),
            kind: SettingKind::Secret { placeholder: String::new() },
            ..Setting::default()
        };
        let setup = Setup { settings: secrets.iter().map(secret).collect(), ..Setup::default() };
        let package = Package { id: id.to_owned(), setup, ..Package::default() };
        Keep::open((&scratch.paths, &World::default()), &package, store)
    }

    fn wrote(scratch: &Scratch, name: &str, settings: &str) {
        let folder = scratch.paths.addon_dir(&AddonId::new(name).unwrap());
        atomic::write(&folder.join("settings.json"), settings.as_bytes()).unwrap();
        let switch = format!(r#"{{"addons":{{"{name}":{{"enabled":true}}}}}}"#);
        atomic::write(&scratch.paths.settings_file(), switch.as_bytes()).unwrap();
    }

    fn saved(keep: &Keep, name: &str) -> Value {
        decode(&keep.saved(name).unwrap().0).unwrap()
    }

    #[derive(Deserialize)]
    struct ReadChosen {
        rules: Rules,
        line: Line,
    }

    fn chosen(keep: &Keep) -> (Rules, Line) {
        let own: ReadChosen = decode(&keep.saved(CHOSEN).unwrap().0).unwrap();
        (own.rules, own.line)
    }

    #[test]
    fn a_bucket_keeps_everything_the_user_set_and_the_old_keys_stay() {
        let scratch = Scratch::new("takeover-bucket");
        let own = keep(&scratch, "s3-storage", &["key_id", "key"]);
        let take = || take_over("s3-storage", &scratch.paths, &own).unwrap();
        assert_eq!(take(), None, "nothing was there before");

        wrote(
            &scratch,
            "cloud-s3",
            r#"{ "upload_after": { "count": 2, "unit": "weeks" },
                 "targets": [{ "id": "main", "name": "My B2", "after_upload": "remove", "kind":
                    { "type": "s3", "provider": "backblaze_b2", "endpoint": "s3.example.com",
                      "region": "eu-1", "bucket": "clips", "addressing": "virtual_host" } }],
                 "playback": { "cache_budget": 1073741824 },
                 "network": { "rate_limit": 30500000, "by_hand": { "rate_limit": true },
                    "line": 48250000, "metered": true,
                    "hours": [{ "days": 31, "start": 1350, "end": 420 },
                              { "days": 96, "start": 0, "end": 0 }] } }"#,
        );
        let (main, store) = (TargetId::new("main").unwrap(), own.secrets_before());
        let keys = S3Keys::new("test-id".to_owned(), "test-key".to_owned()).unwrap();
        store.store(&main, &keys).unwrap();

        assert_eq!(take(), Some(true));
        assert!(is_set_up("s3-storage", &own));
        let bucket = json!({
            "provider": "BackblazeB2", "name": "My B2", "endpoint": "https://s3.example.com",
            "region": "eu-1", "bucket": "clips", "folder": "backspin", "is_in_host": true,
            "cache": 1_073_741_824,
        });
        assert_eq!(saved(&own, BUCKET), bucket);
        let after = Age { count: 2, unit: AgeUnit::Weeks };
        let (rules, line) = chosen(&own);
        assert_eq!(rules, Rules { after, frees_space: true, ..Rules::default() });
        let hours = vec![
            Hours { days: Days::WEEKDAYS, from: 22 * 60 + 30, to: 7 * 60 },
            Hours { days: Days::WEEKENDS, from: 0, to: 0 },
        ];
        let (most, speed) = (Some(30_500_000), Some(48_250_000));
        assert_eq!(line, Line { most, speed, metered: true, hours });
        assert_eq!(own.secret("key").unwrap().unwrap().expose(), "test-key");
        assert_eq!(own.secret("key_id").unwrap().unwrap().expose(), "test-id");
        assert!(store.load(&main).unwrap().is_some(), "the program before it goes on with them");
    }

    /// Older versions wrote what they had measured as the limit.
    #[test]
    fn a_limit_nobody_set_is_none() {
        let own =
            NetworkLimits { rate_limit: Some(Bitrate::from_mbps(30)), ..NetworkLimits::default() };
        assert_eq!(line(&own), Line::default());
    }

    /// A file from before the network limits reads as it did, with the limits at their defaults.
    #[test]
    fn a_file_without_the_limits_reads_as_before() {
        let scratch = Scratch::new("takeover-no-limits");
        let own = keep(&scratch, "backspin-cloud", &[]);
        wrote(
            &scratch,
            "backspin-cloud",
            r#"{ "upload_after": { "count": 3, "unit": "days" },
                "kinds": { "auto_clips": true, "manual_clips": false, "recordings": true },
                "after_upload": "remove", "link_quality": "balanced",
                "account": "account-0123" }"#,
        );
        assert_eq!(take_over("backspin-cloud", &scratch.paths, &own).unwrap(), Some(true));
        let (rules, line) = chosen(&own);
        let after = Age { count: 3, unit: AgeUnit::Days };
        assert_eq!(rules.after, after);
        assert!(rules.recordings && !rules.own_clips && rules.frees_space);
        assert_eq!(line, Line::default());
        assert_eq!(saved(&own, SHARING), json!({ "quality": "Balanced" }));
    }

    #[test]
    fn a_network_share_keeps_its_login() {
        let scratch = Scratch::new("takeover-share");
        let own = keep(&scratch, "network-share", &["password"]);
        wrote(&scratch, SHARE, r#"{ "place": { "folder": "\\\\nas\\clips", "access": "saved" } }"#);
        let (store, login) = (own.secrets_before(), "NAS\\ada\ntest-word");
        store.store_secret(SHARE, &Secret::new(login.to_owned())).unwrap();
        assert_eq!(take_over("network-share", &scratch.paths, &own).unwrap(), Some(true));
        let share = json!({ "folder": r"\\nas\clips", "signs_in": true, "user": r"NAS\ada" });
        assert_eq!(saved(&own, FOLDER), share);
        assert_eq!(own.secret("password").unwrap().unwrap().expose(), "test-word");
        assert_eq!(store.load_secret(SHARE).unwrap().unwrap().expose(), login);
    }

    #[test]
    fn the_collections_are_taken_over_once_and_a_damaged_file_later() {
        let scratch = Scratch::new("takeover-collections");
        let own = keep(&scratch, ORGANISE, &[]);
        let take = || collections(&scratch.paths, ORGANISE, &own);
        let shelf = || own.saved(SHELF).map(|own| decode::<Value>(&own.0).unwrap());
        take().unwrap();
        assert_eq!(shelf(), None, "there was nothing");

        let file = scratch.paths.config_dir().join("collections.json");
        atomic::write(&file, b"{ damaged").unwrap();
        assert!(take().is_err());
        assert_eq!((shelf(), std::fs::read(&file).unwrap()), (None, b"{ damaged".to_vec()));

        let before = r#"{"version":1,"collections":[{"id":"0a","name":"Best"}]}"#;
        atomic::write(&file, before.as_bytes()).unwrap();
        take().unwrap();
        assert_eq!(shelf().unwrap()["tree"]["collections"][0]["name"], "Best");

        own.save(SHELF, &Blob(encode(&json!({ "tree": {} })))).unwrap();
        take().unwrap();
        assert_eq!(shelf(), Some(json!({ "tree": {} })), "what the user did since stays");
    }

    /// A link as the add-on reads it.
    #[derive(Deserialize)]
    struct Read {
        video: String,
        clip: Option<contract::ClipId>,
        made: ReadMade,
    }

    #[derive(Deserialize)]
    struct ReadMade {
        published: Published,
        bytes: u64,
    }

    #[test]
    fn a_sign_in_and_the_links_go_on_without_the_browser() {
        let scratch = Scratch::new("takeover-cloud");
        let own = keep(&scratch, "backspin-cloud", &[]);
        let store = own.secrets_before();
        let settings = r#"{ "account": "account-0123", "link_quality": "everywhere" }"#;
        wrote(&scratch, "backspin-cloud", settings);
        store.store_secret(SESSION, &Secret::new("test-refresh".to_owned())).unwrap();
        let shares = r#"{ "links": [{ "account": "account-0123", "id": "a", "url": "https://a",
            "object": "video", "made": { "clip": "7", "video": { "size": 9, "modified": 1 },
                "overlay": null, "extras": ["video", "strip"], "sent": "",
                "played": { "objectId": "video", "posterId": null, "previewId": "strip",
                    "previewCount": 20, "quality": "everywhere", "lengthMs": 9000, "width": 1920,
                    "height": 1080, "fps": 60.0, "codecs": "avc1.640028" } } }],
            "leftovers": [{ "account": "account-0123", "object": "old" }] }"#;
        let folder = scratch.paths.addon_dir(&AddonId::new("backspin-cloud").unwrap());
        atomic::write(&folder.join("shares.json"), shares.as_bytes()).unwrap();
        assert_eq!(take_over("backspin-cloud", &scratch.paths, &own).unwrap(), Some(true));
        assert_eq!(saved(&own, SHARING), json!({ "quality": "Small" }));
        let links: Vec<Read> = decode(&own.saved(LINKS).unwrap().0).unwrap();
        let [Read { video, clip: Some(contract::ClipId(7)), made }] = &links[..] else { panic!() };
        assert_eq!((&**video, made.bytes, made.published.is_encoded), ("video", 9, true));
        let files = std::fs::read_to_string(folder.join("links.json")).unwrap();
        assert!(["old", "video", "strip"].iter().all(|own| files.contains(own)), "{files}");
        // Were it tried again, what the user did since would stay.
        own.save(LINKS, &Blob(vec![1])).unwrap();
        take_over("backspin-cloud", &scratch.paths, &own).unwrap();
        assert_eq!(own.saved(LINKS), Some(Blob(vec![1])));
        assert!(own.has_secret(ACCOUNT) && own.sign_ins().is_one(ACCOUNT));
        assert!(own.secret(ACCOUNT).unwrap().is_none(), "nobody gets it out");
        // The one token both programs have.
        assert_eq!(store.load_secret(SESSION).unwrap().unwrap().expose(), "test-refresh");
        own.sign_out(ACCOUNT, &|_| Err(backspin_contract::op::Fault::default()));
        assert!(!own.has_secret(ACCOUNT) && store.load_secret(SESSION).unwrap().is_none());
    }
}

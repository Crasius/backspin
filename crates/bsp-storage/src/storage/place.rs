//! The way to an add-on's place ([`Way`]): the target is built when it is needed, from what the
//! add-on said last and the secrets Windows gives at that moment. Building one touches nothing: the
//! first call that needs the place connects, over a connection an earlier target left open
//! ([`Way::lines`]).
//!
//! [`Reached`] is the place for the threads that serve the app: they ask for each clip anew, so a
//! folder the user just changed is the one that is played from.

use std::net::ToSocketAddrs as _;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use backspin_contract::storage as said;
use bsp_cloud::http::Lines;
use bsp_cloud::limit::Limits;
use bsp_cloud::secret::S3Keys;
use bsp_cloud::settings::{Addressing, CloudPlayback, S3Provider, S3Target as S3Settings};
use bsp_cloud::target::s3::endpoint::{region_in_host, with_scheme};
use bsp_cloud::target::s3::{self, S3Target};
use bsp_cloud::target::share::{ShareLogin, ShareTarget};
use bsp_cloud::target::{Guard, Probe, Problem, Proof, Target, TargetError};
use bsp_cloud::verify::{bare_etag, md5_kind};
use bsp_cloud::{CloudCopy, TargetId};
use bsp_i18n::{Kept, Text, text};
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_model::units::ByteSize;
use bsp_store::library::ClipEntry;
use ureq::http::Uri;

use super::desk::Mail;
use super::memory::Standing;
use super::missing::Known;
use super::signed::{Shared, SignedTarget};
use super::{Alive, Ground, Secrets};
use crate::copies::{Files, Kind, Place, Words, run};
use crate::uploads::line::Address;

/// The place by its kind, for one job or one stream.
#[derive(Clone)]
pub(super) enum Reach {
    Bucket(Arc<S3Target>),
    Folder(Arc<ShareTarget>),
    Signed(Arc<SignedTarget>),
}

impl Reach {
    /// Whether an object with `etag` can be held against its bytes: by that, or by the checksum the
    /// place keeps.
    pub(super) fn proves(&self, etag: &str) -> bool {
        md5_kind(&bare_etag(etag))
            || matches!(self, Self::Bucket(bucket) if bucket.keeps_checksums())
    }

    pub(super) fn target(&self) -> &dyn Target {
        match self {
            Self::Bucket(own) => own.as_ref(),
            Self::Folder(own) => own.as_ref(),
            Self::Signed(own) => own.as_ref(),
        }
    }

    fn into_target(self) -> Arc<dyn Target> {
        match self {
            Self::Bucket(own) => own,
            Self::Folder(own) => own,
            Self::Signed(own) => own,
        }
    }
}

/// The way to the place (module doc); cheap to clone.
#[derive(Clone)]
pub(super) struct Way {
    pub(super) id: AddonId,
    pub(super) standing: Arc<Mutex<Standing>>,
    secret: Secrets,
    signed: Shared,
    /// The clips of the place this PC has known.
    pub(super) known: Arc<Known>,
    lines: Arc<Mutex<Option<(said::Target, Lines)>>>,
    /// The user's, on everything that goes over the line.
    pub(super) limits: Limits,
    pub(super) alive: Alive,
}

impl Way {
    pub(super) fn new(
        ground: &Ground,
        own: &run::Ground<Mail>,
        standing: Arc<Mutex<Standing>>,
    ) -> Self {
        let files = Files::new(&ground.paths, &ground.id);
        let notes = (files.journals_dir(), files.speed_test());
        let signs = Arc::clone(&ground.signs);
        let known = Arc::new(Known::load(&ground.paths, &ground.id));
        let post = own.post.clone();
        let gone = Box::new(move || post.own(Mail::Gone));
        let clock = Arc::clone(&own.clock);
        let signed = Shared::new(signs, clock, notes, (Arc::clone(&known), gone));
        let (id, secret) = (ground.id.clone(), Arc::clone(&ground.secret));
        let (limits, alive, lines) = (ground.limits.clone(), ground.alive.clone(), Arc::default());
        let way = Self { id, standing, secret, signed, known, lines, limits, alive };
        way.look_for_secrets();
        way
    }

    pub(super) fn standing(&self) -> MutexGuard<'_, Standing> {
        self.standing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The connections to `target`, kept between its jobs. Another place gets its own, and those to
    /// the one before close.
    fn lines(&self, target: &said::Target) -> Lines {
        let mut held = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((own, lines)) = &*held
            && own == target
        {
            return lines.clone();
        }
        // Whether an address may be plain `http` is decided where it is read (`bsp_cloud`'s
        // `place`, `SignedTarget::checked`): only a test's store on this PC.
        let lines = Lines::new(false, s3::LINES, &self.limits);
        *held = Some((target.clone(), lines.clone()));
        lines
    }

    /// A new secret is a new account: it gets connections of its own, and those of the jobs that
    /// still run go with them.
    pub(super) fn forget_lines(&self) {
        *self.lines.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Asks Windows whether the secrets the place needs are there.
    pub(super) fn look_for_secrets(&self) {
        let target = self.standing().said.target.clone();
        let is_set = |name: &str| matches!((self.secret)(name), Ok(Some(_)));
        let has_secrets = match &target {
            said::Target::S3(own) => is_set(&own.key_id) && is_set(&own.key),
            said::Target::Folder(own) => {
                !own.signs_in() || !own.user.is_empty() && is_set(&own.password)
            }
            said::Target::Signed(_) => true,
        };
        self.standing().has_secrets = has_secrets;
    }

    fn secret(&self, name: &str) -> Result<String, Kept> {
        let read = (self.secret)(name).map_err(|error| {
            let standing = self.standing();
            words_of(&standing.said).not_returned(&standing.said.name, error.to_string())
        })?;
        read.map(|secret| secret.expose().to_owned()).ok_or_else(|| self.no_secret())
    }

    fn no_secret(&self) -> Kept {
        let standing = self.standing();
        words_of(&standing.said).no_secret(&standing.said.name)
    }

    /// The place as a target (module doc); why there is none, in the user's words.
    pub(super) fn target(&self) -> Result<Arc<dyn Target>, Kept> {
        self.reach().map(Reach::into_target)
    }

    /// The same by its kind.
    pub(super) fn reach(&self) -> Result<Reach, Kept> {
        let (target, check, name, since) = {
            let standing = self.standing();
            if let Some(why) = standing.why_not() {
                return Err(why);
            }
            let (said, check) = (&standing.said, standing.memory.check());
            (said.target.clone(), check, said.name.clone(), standing.since())
        };
        Ok(match &target {
            said::Target::S3(own) => {
                let stores = check.is_some_and(|check| check.stores_crc64nvme);
                let proof = check.map_or(Proof::Ahead, |check| check.proof);
                let guard = check.map(|check| check.guard).unwrap_or_default();
                let bucket = self.bucket(own, stores)?.proving(proof).guarded_by(guard);
                Reach::Bucket(Arc::new(bucket.over(&self.lines(&target))))
            }
            said::Target::Folder(own) => {
                Reach::Folder(Arc::new(self.folder(own)?.there_since(since)))
            }
            said::Target::Signed(_) => {
                let lines = self.lines(&target);
                Reach::Signed(Arc::new(SignedTarget::new(self.signed.clone(), name, &lines)))
            }
        })
    }

    fn bucket(&self, own: &said::S3, stores: bool) -> Result<S3Target, Kept> {
        // A key is copied from a page, with a space at its end; no key has one.
        let half = |name| Ok::<_, Kept>(self.secret(name)?.trim().to_owned());
        let keys =
            S3Keys::new(half(&own.key_id)?, half(&own.key)?).ok_or_else(|| self.no_secret())?;
        S3Target::new(&bucket_of(own), &keys, stores).map_err(|error| error.what)
    }

    fn folder(&self, own: &said::Folder) -> Result<ShareTarget, Kept> {
        let folder = ShareTarget::new(&own.path, self.login(own)?).map_err(|error| error.what)?;
        Ok(folder.held_to(&self.limits))
    }

    /// Who signs in to the folder; none for whoever Windows knows.
    fn login(&self, own: &said::Folder) -> Result<Option<ShareLogin>, Kept> {
        if !own.signs_in() {
            return Ok(None);
        }
        // The password as it was typed: a space may be part of it.
        let login = ShareLogin::new(&own.user, self.secret(&own.password)?);
        login.ok_or_else(|| self.no_secret()).map(Some)
    }

    /// Tests the place: whether it takes, returns and gives up a small file, and what is free there.
    pub(super) fn test(&self) -> Result<Found, Kept> {
        let target = self.target()?;
        let probe = target.check().map_err(|error| error.what)?;
        let folder = match &self.standing().said.target {
            said::Target::Folder(own) => Some(own.clone()),
            _ => None,
        };
        // A folder's checksum is read from the file itself.
        let stores_crc64nvme = probe.stores_crc64nvme || folder.is_some();
        let free = folder.and_then(|own| self.folder(&own).ok()?.free_space().ok());
        let Probe { can_delete, proof, guard, .. } = probe;
        Ok(Found { can_delete, stores_crc64nvme, proof, guard, free })
    }

    /// Whether a clip did not fit since this was asked last.
    pub(super) fn had_no_room(&self) -> bool {
        self.signed.had_no_room()
    }

    /// Where the place is, for the route the quiet line watches.
    pub(super) fn address(&self) -> Address {
        let host = match &self.standing().said.target {
            said::Target::S3(own) => with_scheme(&own.endpoint),
            said::Target::Folder(_) => String::new(),
            said::Target::Signed(_) => self.signed.home(),
        };
        Address::Named(Arc::new(move || {
            let uri = host.parse::<Uri>().ok();
            let name = uri.as_ref().and_then(Uri::host).map(ToOwned::to_owned);
            let port = uri.as_ref().and_then(Uri::port_u16).unwrap_or(443);
            let found = name.and_then(|name| (name.as_str(), port).to_socket_addrs().ok()?.next());
            let unknown = || TargetError::new(Problem::Unreachable, text!("storage.no_address"));
            found.map(|address| address.ip()).ok_or_else(unknown)
        }))
    }
}

/// What a test found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Found {
    pub(super) can_delete: bool,
    pub(super) stores_crc64nvme: bool,
    pub(super) proof: Proof,
    pub(super) guard: Guard,
    pub(super) free: Option<ByteSize>,
}

/// The bucket as the target reads it. The region the user left empty is the one the endpoint names.
fn bucket_of(own: &said::S3) -> S3Settings {
    let endpoint = with_scheme(&own.endpoint);
    let host = endpoint.split_once("://").map_or("", |(_, rest)| rest);
    let host = host.split([':', '/']).next().unwrap_or_default().to_ascii_lowercase();
    let region = match own.region.trim() {
        "" if host.ends_with(".r2.cloudflarestorage.com") => "auto".to_owned(),
        "" => region_in_host(&host).unwrap_or_else(|| "us-east-1".to_owned()),
        typed => typed.to_owned(),
    };
    S3Settings {
        provider: S3Provider::Other,
        endpoint,
        region,
        bucket: own.bucket.trim().to_owned(),
        prefix: own.folder.trim().trim_matches('/').to_owned(),
        addressing: if own.is_bucket_in_host { Addressing::VirtualHost } else { Addressing::Path },
    }
}

/// The place for the threads that serve the app (module doc).
pub(super) struct Reached {
    way: Way,
    words: Words,
}

impl Reached {
    pub(super) fn new(way: Way) -> Self {
        let words = words_of(&way.standing().said);
        Self { way, words }
    }

    /// The copy of `entry` where the next one would go.
    fn own_copy(&self, entry: &ClipEntry) -> Option<CloudCopy> {
        let target: TargetId = self.way.standing().target_id();
        CloudCopy::on_addon(&entry.sidecar, self.way.id.as_str(), &target)
    }
}

impl Place for Reached {
    fn addon(&self) -> AddonId {
        self.way.id.clone()
    }

    fn words(&self) -> &Words {
        &self.words
    }

    fn playback(&self) -> CloudPlayback {
        let most = self.way.standing().said.cache.map(ByteSize::from_bytes);
        most.map_or_else(CloudPlayback::default, |cache_budget| CloudPlayback { cache_budget })
            .normalized()
    }

    /// A bucket is named with its place: "Backblaze B2 (backspin)".
    fn takes_clips(&self) -> Option<String> {
        let standing = self.way.standing();
        let name = standing.open()?;
        Some(match &standing.said.target {
            said::Target::S3(own) => format!("{name} ({})", own.bucket.trim()),
            said::Target::Folder(_) | said::Target::Signed(_) => name,
        })
    }

    fn may_delete(&self) -> bool {
        self.way.standing().can_delete() == Some(true)
    }

    /// The copy of the account at hand, or else one of another, which [`Self::reach`] then names.
    fn copy_of(&self, entry: &ClipEntry) -> Option<CloudCopy> {
        let own = self.own_copy(entry);
        if self.words.kind() != Kind::Service {
            return own;
        }
        own.or_else(|| CloudCopy::all_of(&entry.sidecar, self.way.id.as_str()).next())
    }

    fn current_copy(&self, entry: &ClipEntry) -> Result<Option<CloudCopy>, Kept> {
        if let Some(why) = self.way.standing().why_not() {
            return Err(why);
        }
        Ok(self.own_copy(entry))
    }

    fn keeps(&self, entry: &ClipEntry) -> Option<Text> {
        let copy = self.copy_of(entry)?;
        let standing = self.way.standing();
        let is_kept = |object: &String| standing.said.keeps.contains(object);
        let plays = std::iter::once(&copy.object).chain(copy.beside.values()).any(is_kept);
        plays.then_some(text!("links.watched"))
    }

    fn reach(&self, copy: &CloudCopy) -> Result<Arc<dyn Target>, Kept> {
        let label = {
            let standing = self.way.standing();
            if let Some(why) = standing.why_not() {
                return Err(why);
            }
            if self.words.kind() == Kind::Service && copy.target != standing.target_id() {
                return Err(self.words.other_account());
            }
            standing.said.name.clone()
        };
        let reached = self.way.reach().map_err(|error| self.words.unusable(&label, error))?;
        Ok(reached.into_target())
    }

    fn unshare(&self, clip: ClipId, copy: &CloudCopy) -> Result<(), Kept> {
        match self.way.reach()? {
            Reach::Signed(own) => own.unshare(clip, &copy.object),
            Reach::Bucket(_) | Reach::Folder(_) => Ok(()),
        }
    }
}

/// What the place of `said` is called in the sentences of the loop.
pub(super) fn words_of(said: &said::Storage) -> Words {
    let kind = match &said.target {
        said::Target::S3(_) => Kind::Bucket,
        said::Target::Folder(_) => Kind::Folder,
        said::Target::Signed(_) => Kind::Service,
    };
    Words::new(kind, said.name.clone())
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::SyncSender;

    use backspin_contract::Blob;
    use backspin_contract::op::Fault;
    use bsp_cloud::KeyStore;
    use bsp_cloud::secret::Secret;
    use bsp_cloud::settings::TargetCheck;
    use bsp_model::time::{ManualClock, Timestamp, WallTime};
    use bsp_store::AppPaths;

    use super::super::Signs;
    use super::super::memory::Memory;
    use super::*;

    /// For a place that signs nothing.
    struct NoSigns;

    impl Signs for NoSigns {
        fn call(&self, _: &str, _: Blob, _: SyncSender<Result<Blob, Fault>>) {}

        fn may_reach(&self, _: &str) -> bool {
            false
        }

        fn home(&self) -> String {
            String::new()
        }
    }

    /// The way to the folder `own` on a share, with its files under `dir`.
    fn way_to(own: &said::Folder, dir: &std::path::Path) -> Way {
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        let id = AddonId::new("share").unwrap();
        let memory = Memory::load(&paths, &id, &own.clone().into());
        let standing = Standing::new(said::Storage::new("NAS", own.clone()), memory);
        let known = Arc::new(Known::load(&paths, &id));
        let clock = ManualClock::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1));
        let notes = (dir.join("journals"), dir.join("speed-test.json"));
        let gone = (Arc::clone(&known), Box::new(|| {}) as Box<dyn Fn() + Send + Sync>);
        Way {
            id,
            standing: Arc::new(Mutex::new(standing)),
            secret: Arc::new(|_name| Ok(Some(Secret::new(" hush ".to_owned())))),
            signed: Shared::new(Arc::new(NoSigns), Arc::new(clock), notes, gone),
            known,
            lines: Arc::default(),
            limits: Limits::default(),
            alive: std::sync::mpsc::channel().0,
        }
    }

    /// Regression (a share refused the right password): a space at its start or end is part of it.
    #[test]
    fn a_shares_password_is_the_one_the_user_typed() {
        let dir = std::env::temp_dir().join(format!("bsp-login-{}", std::process::id()));
        let (user, password) = ("ada".to_owned(), "password".to_owned());
        let own = said::Folder { path: r"\\nas\clips".to_owned(), user, password };
        let way = way_to(&own, &dir);
        let (keys, share) = (KeyStore::in_memory(), TargetId::new("share").unwrap());
        way.login(&own).unwrap().expect("the user signs in").store(&keys, &share).unwrap();
        assert_eq!(keys.load_secret("share").unwrap().unwrap().expose(), "ada\n hush ");
    }

    /// The target of a folder says since when the folder is this one: a delete that is only due asks it
    /// (`crate::deletes`).
    #[test]
    fn the_target_of_a_folder_says_since_when_it_is_this_one() {
        let dir = std::env::temp_dir().join(format!("bsp-since-{}", std::process::id()));
        let _absent = std::fs::remove_dir_all(&dir);
        let own = said::Folder { path: r"\\nas\clips".to_owned(), ..said::Folder::default() };
        let way = way_to(&own, &dir);
        way.look_for_secrets();
        let since = || way.target().unwrap().since();
        assert_eq!(since(), Some(WallTime::from_unix_millis(i64::MAX)), "not tested yet");
        let at = WallTime::from_unix_millis(7);
        let (proof, guard) = (Proof::Checksum, Guard::Condition);
        let check = TargetCheck { at, can_delete: true, stores_crc64nvme: true, proof, guard };
        way.standing().passed(check);
        assert_eq!(since(), Some(at));
        let _removed = std::fs::remove_dir_all(&dir);
    }

    /// The user copies the endpoint from the provider's page and leaves the region empty.
    #[test]
    fn the_region_is_the_one_the_endpoint_names() {
        let region = |endpoint: &str, region: &str| {
            let (endpoint, region) = (endpoint.to_owned(), region.to_owned());
            bucket_of(&said::S3 { endpoint, region, ..said::S3::default() }).region
        };
        assert_eq!(region("s3.eu-central-003.backblazeb2.com", ""), "eu-central-003");
        assert_eq!(region("https://abc.eu.r2.cloudflarestorage.com/", ""), "auto");
        assert_eq!(region("http://127.0.0.1:9000", ""), "us-east-1");
        assert_eq!(region("https://fsn1.your-objectstorage.com", " fsn1 "), "fsn1");
    }
}

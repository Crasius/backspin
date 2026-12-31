//! Two buckets in programs of their own and a library whose clips are in the first of them, for the
//! carrier's measurements and its crashes (`bsp_cloud::target::s3::hollow`). The clips have a length
//! and no bytes on the disk.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use bsp_cloud::beside::INPUT;
use bsp_cloud::http::Lines;
use bsp_cloud::limit::Limits;
use bsp_cloud::secret::S3Keys;
use bsp_cloud::settings::{Addressing, S3Provider, S3Target as Place};
use bsp_cloud::target::fake::FakeTarget;
use bsp_cloud::target::s3::hollow::{self, Apart, Setup};
use bsp_cloud::target::s3::{self, S3Target};
use bsp_cloud::target::share::ShareTarget;
use bsp_cloud::target::{Recorded, RemoteStat, Target};
use bsp_cloud::wait::{StopSignal, Timing};
use bsp_cloud::{CloudCopy, Objects, TargetId};
use bsp_i18n::Kept;
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_model::scratch::Folder;
use bsp_model::time::{Clock, Timestamp, WallTime};
use bsp_model::units::ByteSize;
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::clip_move::order::{Goes, Order, Pin};
use bsp_store::library::{ClipEntry, CopyPatch, patch_copy};

use super::ends::{End, Takes};
use super::{Board, Told, Tools};
use crate::beside::StaysInUse;
use crate::claims::{Claim, Claims};
use crate::pacing::{Pacing, Steps};

const BUCKET: &str = "clips";
/// Threads that lay the clips.
const LAYERS: usize = 16;
const SIDECAR: &str = r#"{"version":3,"id":"ID","game":"cs2","game_name":"CS2","kind":"auto",
    "created":1,"duration":10,"video":{"codec":"av1","width":1,"height":1,
    "frame_rate":{"num":60,"den":1},"bitrate":1}}"#;

#[test]
#[ignore = "the bucket of the tests beside it; they start it"]
fn serves() {
    hollow::serves();
}

/// Two buckets, and a library whose clips are in the first of them.
pub(super) struct Rig {
    pub(super) dir: Folder,
    pub(super) x: Apart,
    pub(super) y: Apart,
    pub(super) clips: Vec<(ClipId, CloudCopy)>,
}

impl Rig {
    /// Clips of the lengths `lens`, which went to X in parts of `part` bytes.
    pub(super) fn new(name: &str, (x, y): (&Setup, &Setup), (lens, part): (&[u64], u64)) -> Self {
        let (x, y) = [x, y].map(|own| Apart::start("carry::rig::serves", own)).into();
        let dir = Folder::new(&format!("bsp-carry-{name}"));
        fs::create_dir_all(dir.join("clips/cs2")).unwrap();
        let library = library_of(&dir);
        // A bucket behind a long line answers to one call at a time slowly.
        let clips = std::thread::scope(|scope| {
            let (x, library, dir) = (&x, &*library, &*dir);
            let some = |first: usize| {
                let own = lens.iter().enumerate().skip(first).step_by(LAYERS);
                own.map(|(at, len)| (at, lay(x, (library, dir), (at, *len, part))))
                    .collect::<Vec<_>>()
            };
            let threads: Vec<_> = (0..LAYERS).map(|own| scope.spawn(move || some(own))).collect();
            let all = threads.into_iter().flat_map(|own| own.join().unwrap());
            all.collect::<BTreeMap<_, _>>().into_values().collect()
        });
        Self { dir, x, y, clips }
    }

    pub(super) fn video(&self, copy: &CloudCopy) -> PathBuf {
        self.dir.join("clips").join(&copy.object)
    }

    /// All clips from the first bucket to the second.
    pub(super) fn order(&self) -> Order {
        let list = self.clips.iter().map(|(id, copy)| (*id, copy.size.as_bytes())).collect();
        Order::new(addon("x"), Goes::Place(addon("y")), true, list)
    }

    /// X has an input track of every clip, which this PC does not.
    pub(super) fn puts_tracks(&mut self) {
        let library = library_of(&self.dir);
        for (clip, copy) in &mut self.clips {
            let object = copy.object.replace(".mp4", ".bspinput");
            let (etag, version) = self.x.lay(BUCKET, &object, (5_000, 5_000));
            let (size, version) = (ByteSize::from_bytes(5_000), Some(version));
            let stat = RemoteStat { size, etag, version, ..RemoteStat::default() };
            copy.objects.beside.insert(INPUT.to_owned(), Recorded { object, stat });
            let own = CopyPatch::Record(copy.clone().into_copy_of(addon("x"), "x"));
            let video = self.dir.join("clips").join(&copy.object);
            patch_copy(&library, &video.with_extension("json"), *clip, &own).unwrap();
        }
    }

    /// [`tools`] over its buckets.
    pub(super) fn tools(&self, takes_many: bool, how: (Time, Told)) -> Tools {
        tools((&self.dir, takes_many), [self.x.endpoint(), self.y.endpoint()], how)
    }
}

/// Lays the clip `at` of `len` bytes, sent in parts of `part`, in the bucket and in the library in `dir`.
fn lay(
    x: &Apart,
    (library, dir): (&Catalogue, &Path),
    (at, len, part): (usize, u64, u64),
) -> (ClipId, CloudCopy) {
    let id = new_clip();
    let object = format!("cs2/clip {at}.mp4");
    let (etag, version) = x.lay(BUCKET, &object, (len, part));
    let video = dir.join("clips").join(&object);
    fs::write(video.with_extension("json"), sidecar(id)).unwrap();
    fs::write(video.with_extension("jpg"), vec![7; 60_000]).unwrap();
    let beside = [("json", 600), ("jpg", 60_000)].map(|(extension, len)| {
        let object = format!("cs2/clip {at}.{extension}");
        let (etag, version) = x.lay(BUCKET, &object, (len, part.max(len)));
        let (size, version) = (ByteSize::from_bytes(len), Some(version));
        let stat = RemoteStat { size, etag, version, ..RemoteStat::default() };
        (extension.to_owned(), Recorded { object, stat })
    });
    let copy = CloudCopy {
        target: TargetId::new("x").unwrap(),
        object,
        beside: BTreeMap::new(),
        sent: BTreeMap::new(),
        objects: Objects {
            version: Some(version),
            beside: BTreeMap::from(beside),
            ..Objects::default()
        },
        size: ByteSize::from_bytes(len),
        file_modified: WallTime::from_unix_millis(1_794_500_000_000),
        etag,
        crc64nvme: None,
        uploaded: WallTime::from_unix_millis(1_794_500_000_000),
        verified: true,
        left: Vec::new(),
    };
    let own = copy.clone().into_copy_of(addon("x"), "x");
    patch_copy(library, &video.with_extension("json"), id, &CopyPatch::Record(own)).unwrap();
    (id, copy)
}

/// A clock, and how waits follow it.
pub(super) type Time = (Arc<dyn Clock>, Timing);

/// A time in which nothing passes.
pub(super) fn still() -> Time {
    let wall = WallTime::from_unix_millis(1_794_600_000_000);
    let steps = Steps::new(Timestamp::from_hns(1), wall);
    let timing = Pacing::Stepped(Arc::clone(&steps)).timing();
    (steps, timing)
}

/// What a carrier works with over the buckets at `endpoints`, where many objects go with one call or not,
/// and the library in `dir`.
pub(super) fn tools(
    (dir, takes_many): (&Path, bool),
    endpoints: [&str; 2],
    how: (Time, Told),
) -> Tools {
    let [x, y] = endpoints;
    let limits = Limits::default();
    let ends = [("x", x), ("y", y)].map(|own| end((dir, takes_many), own, &limits));
    tools_of(dir, ends, how)
}

/// The bucket at `endpoint`, or the share in that folder, as the end `name` of a move.
pub(super) fn end(
    (dir, takes_many): (&Path, bool),
    (name, endpoint): (&'static str, &str),
    limits: &Limits,
) -> Bucket {
    let reach: Reaches = if endpoint.starts_with("http") {
        let endpoint = endpoint.to_owned();
        let lines = Lines::new(false, s3::LINES, limits);
        Box::new(move || {
            let own = bucket(&endpoint).over(&lines);
            Arc::new(if takes_many { own.deleting_many() } else { own }) as _
        })
    } else {
        let share = Arc::new(ShareTarget::new(endpoint, None).unwrap());
        Box::new(move || Arc::clone(&share) as _)
    };
    Bucket::new(name, dir.join("journals").join(name), reach)
}

/// The library in `dir`.
pub(super) fn library_of(dir: &Path) -> Arc<Catalogue> {
    let (config, local) = (dir.join("config"), dir.join("local"));
    Catalogue::of(&AppPaths::new(config, local, dir.join("clips")))
}

/// [`tools`] over the buckets `ends`.
pub(super) fn tools_of(
    dir: &Path,
    ends: [Bucket; 2],
    ((clock, timing), told): (Time, Told),
) -> Tools {
    let board = Arc::<Board>::default();
    for end in ends {
        board.comes(Arc::new(end));
    }
    Tools {
        library: library_of(dir),
        clock,
        timing,
        board,
        free_space: bsp_store::free_space,
        told,
        changed: Box::new(drop),
        starts_none: Arc::default(),
    }
}

pub(super) fn addon(name: &str) -> AddonId {
    AddonId::new(name).unwrap()
}

/// A clip no other test has: its lock is named by its id and shared by the whole session.
pub(super) fn new_clip() -> ClipId {
    static LAST: AtomicU32 = AtomicU32::new(0);
    let own = u128::from(LAST.fetch_add(1, Ordering::Relaxed)) + 1;
    ClipId::from_u128(u128::from(std::process::id()) << 64 | own)
}

pub(super) fn sidecar(id: ClipId) -> String {
    SIDECAR.replace("ID", &id.to_string())
}

/// The bucket at `endpoint`, which keeps every version as Backblaze B2 does.
pub(super) fn bucket(endpoint: &str) -> S3Target {
    let place = Place {
        provider: S3Provider::Other,
        endpoint: endpoint.to_owned(),
        region: "us-east-1".to_owned(),
        bucket: BUCKET.to_owned(),
        prefix: String::new(),
        addressing: Addressing::Path,
    };
    let keys = S3Keys::new("key".to_owned(), "secret".to_owned()).unwrap();
    S3Target::new(&place, &keys, false).unwrap()
}

type Reaches = Box<dyn Fn() -> Arc<dyn Target> + Send + Sync>;

/// A bucket as an end of a move.
pub(super) struct Bucket {
    name: &'static str,
    reach: Reaches,
    journals: PathBuf,
    claims: Arc<Claims>,
    /// How often a copy stays because somebody watches it.
    pub(super) watched: AtomicU32,
    /// The names of the threads that asked where they may run, and how often.
    pub(super) placed: Arc<Mutex<BTreeMap<String, u32>>>,
    /// Which account it is, or which bucket.
    place: &'static str,
    /// Where the PCs tell each other of their moves.
    words: Option<Arc<dyn Target>>,
    /// What happens before the next copy there goes.
    meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Bucket {
    pub(super) fn new(name: &'static str, journals: PathBuf, reach: Reaches) -> Self {
        let (claims, watched, meanwhile) = (Arc::default(), AtomicU32::new(0), Mutex::default());
        let placed = Arc::default();
        Self { name, reach, journals, claims, watched, placed, place: name, words: None, meanwhile }
    }

    /// The same storage set up for another `place`.
    pub(super) fn at(mut self, place: &'static str) -> Self {
        self.place = place;
        self
    }

    /// The same storage with the words of the user's PCs at `words`.
    pub(super) fn telling(mut self, words: &Arc<FakeTarget>) -> Self {
        self.words = Some(Arc::clone(words) as _);
        self
    }

    /// Has `does` happen before the next copy goes, once the new one is recorded.
    pub(super) fn before_delete(&self, does: impl FnOnce() + Send + 'static) {
        *self.meanwhile.lock().unwrap() = Some(Box::new(does));
    }

    fn id(&self) -> TargetId {
        TargetId::new(self.place).unwrap()
    }
}

impl End for Bucket {
    fn addon(&self) -> AddonId {
        addon(self.name)
    }

    fn name(&self) -> String {
        self.name.to_owned()
    }

    fn gives(&self, _leave: bool) -> Result<(), Kept> {
        Ok(())
    }

    fn pin(&self) -> Result<Pin, Kept> {
        self.takes().map(|own| own.pin())
    }

    fn meets(&self, folder: &Path) -> Result<bool, Kept> {
        (self.reach)().meets(folder).map_err(|error| error.what)
    }

    fn words(&self) -> Option<Arc<dyn Target>> {
        self.words.clone()
    }

    fn takes(&self) -> Result<Takes, Kept> {
        let (target, id) = ((self.reach)(), self.id());
        Ok(Takes { target, id, label: self.name(), checksum: false })
    }

    fn copy_of(&self, entry: &ClipEntry) -> Result<Option<CloudCopy>, Kept> {
        Ok(CloudCopy::on_addon(&entry.sidecar, self.name, &self.id()))
    }

    fn reach(&self, _copy: &CloudCopy) -> Result<Arc<dyn Target>, Kept> {
        Ok((self.reach)())
    }

    fn keeps(&self, _entry: &ClipEntry) -> Option<Kept> {
        let meanwhile = self.meanwhile.lock().unwrap().take();
        if let Some(does) = meanwhile {
            does();
        }
        let less = |left: u32| left.checked_sub(1);
        let is_watched = self.watched.try_update(Ordering::SeqCst, Ordering::SeqCst, less);
        is_watched.is_ok().then(|| "It is watched.".into())
    }

    fn unshare(&self, _clip: ClipId, _copy: &CloudCopy) -> Result<(), Kept> {
        Ok(())
    }

    fn stays_in_use(&self) -> Arc<StaysInUse> {
        Arc::new(|_object| false)
    }

    fn forget(&self, _clip: ClipId) {}

    fn journal(&self, clip: ClipId) -> PathBuf {
        self.journals.join(format!("{clip}.json"))
    }

    fn map(&self, clip: ClipId) -> PathBuf {
        self.journals.join(format!("{clip}-down.json"))
    }

    fn at_once(&self) -> usize {
        let own = std::env::var("BSP_OPEN").ok().and_then(|own| own.parse().ok());
        own.unwrap_or(super::super::storage::TO_A_BUCKET)
    }

    fn place_current(&self) {
        let own = std::thread::current().name().unwrap_or_default().to_owned();
        *self.placed.lock().unwrap().entry(own).or_default() += 1;
    }

    fn claim(&self, clip: ClipId, stop: &StopSignal) -> Option<Claim> {
        self.claims.take(clip, stop)
    }
}

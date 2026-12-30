//! Clips at a place in memory and another place beside it, for the tests of what a move does. The clock is
//! the test's.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

use bsp_cloud::beside::{SIDECAR, digest_of};
use bsp_cloud::target::fake::FakeTarget;
use bsp_cloud::target::{Problem, Recorded, Target as _, TargetError, names};
use bsp_cloud::{CloudCopy, Objects, TargetId};
use bsp_media::test_support::TempDir;
use bsp_model::ids::ClipId;
use bsp_model::time::{Timestamp, WallTime};
use bsp_model::units::ByteSize;
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::clip_move::order::{Goes, Order};
use bsp_store::library::{ClipEntry, CopyPatch, patch_copy, read_listed};

use super::rig::{Bucket, addon, new_clip, sidecar};
use super::{Board, Carrier, Shown, Tools};
use crate::pacing::{Pacing, Steps};

const PART: u64 = 1000;

/// The files of the clips of a [`Town`], for what happens on another thread.
pub(crate) struct Files(Vec<(ClipId, PathBuf)>);

impl Files {
    pub(crate) fn entry(&self, at: usize) -> ClipEntry {
        read_listed(&self.0[at].1).unwrap()
    }

    /// The copy of the clip `at` on the storage `name`, by its files.
    pub(crate) fn copy(&self, at: usize, name: &str) -> Option<CloudCopy> {
        let copies = self.entry(at).sidecar.copies;
        copies.iter().find_map(|own| CloudCopy::of_addon(own, name))
    }
}

/// Clips in a bucket in memory, and another one beside it.
pub(crate) struct Town {
    pub(crate) dir: TempDir,
    pub(crate) paths: AppPaths,
    pub(crate) library: Arc<Catalogue>,
    pub(crate) board: Arc<Board>,
    pub(crate) steps: Arc<Steps>,
    pub(crate) x: Arc<FakeTarget>,
    pub(crate) y: Arc<FakeTarget>,
    pub(crate) clips: Vec<(ClipId, PathBuf)>,
    /// The next clip gets no thread.
    pub(crate) starts_none: Arc<AtomicBool>,
    /// The clips that changed, as they were told together.
    pub(crate) changed: Arc<Mutex<Vec<Vec<ClipId>>>>,
}

impl Town {
    /// `count` clips of one to three parts, only in X. Y is not there yet.
    pub(crate) fn new(name: &str, count: u32) -> Self {
        Self::of(name, count, |_place| {})
    }

    /// The same with places that `set_up` made ready.
    pub(crate) fn of(name: &str, count: u32, set_up: fn(&FakeTarget)) -> Self {
        let dir = TempDir::new(name);
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        let library = Catalogue::of(&paths);
        let (x, y) = (Arc::new(FakeTarget::new()), Arc::new(FakeTarget::new()));
        set_up(&x);
        set_up(&y);
        fs::create_dir_all(paths.clips_dir().join("cs2")).unwrap();
        let clips = (0..count).map(|at| {
            let id = new_clip();
            let video = paths.clips_dir().join(format!("cs2/clip {at}.mp4"));
            fs::write(video.with_extension("json"), sidecar(id)).unwrap();
            let stored = x.put_object(&format!("cs2/clip {at}.mp4"), &bytes(at));
            let copy = CloudCopy {
                target: TargetId::new("x").unwrap(),
                object: stored.object,
                beside: BTreeMap::new(),
                sent: BTreeMap::new(),
                objects: Objects { version: stored.stat.version, ..Objects::default() },
                size: stored.stat.size,
                file_modified: WallTime::from_unix_millis(1_794_500_000_000),
                etag: stored.stat.etag,
                crc64nvme: stored.stat.crc64nvme,
                uploaded: WallTime::from_unix_millis(1_794_500_000_000),
                verified: true,
                left: Vec::new(),
            };
            let own = copy.into_copy_of(addon("x"), "x");
            let own = CopyPatch::Record(own);
            patch_copy(&library, &video.with_extension("json"), id, &own).unwrap();
            (id, video)
        });
        let clips = clips.collect();
        let wall = WallTime::from_unix_millis(1_794_600_000_000);
        let steps = Steps::new(Timestamp::from_hns(1), wall);
        let (board, starts_none, changed) = Default::default();
        let own = Self { dir, paths, library, board, steps, x, y, clips, starts_none, changed };
        own.comes("x", &own.x);
        own
    }

    /// The clip `at` is in Y as well, with these `bytes` and its sidecar, and its files say so.
    pub(crate) fn is_in_both(&self, at: usize, bytes: &[u8]) {
        let copy = self.copy(at, "x").unwrap();
        let stored = self.y.put_object(&copy.object, bytes);
        let told = fs::read(self.clips[at].1.with_extension("json")).unwrap();
        let told = self.y.put_object(&copy.sibling(SIDECAR).unwrap(), &told);
        let beside = BTreeMap::from([(SIDECAR.to_owned(), told)]);
        let objects = Objects { version: stored.stat.version, beside, ..Objects::default() };
        let target = TargetId::new("y").unwrap();
        let (etag, crc64nvme, size) = (stored.stat.etag, stored.stat.crc64nvme, stored.stat.size);
        self.records(at, "y", CloudCopy { target, objects, etag, crc64nvme, size, ..copy });
    }

    /// The copy of the clip `at` on the storage `name`, by its files.
    pub(crate) fn copy(&self, at: usize, name: &str) -> Option<CloudCopy> {
        self.reads().copy(at, name)
    }

    /// The clips' files.
    pub(crate) fn reads(&self) -> Files {
        Files(self.clips.clone())
    }

    /// Writes down that the storage `name` has `copy` of the clip `at`.
    pub(crate) fn records(&self, at: usize, name: &str, copy: CloudCopy) {
        let own = CopyPatch::Record(copy.into_copy_of(addon(name), name));
        let sidecar = self.clips[at].1.with_extension("json");
        patch_copy(&self.library, &sidecar, self.clips[at].0, &own).unwrap();
    }

    /// Puts a file with this `extension` beside the video of the clip `at` in X, as the clip's files say.
    pub(crate) fn puts_beside(&self, at: usize, extension: &str, bytes: &[u8]) -> Recorded {
        let mut copy = self.copy(at, "x").unwrap();
        let is_id = self.x.names_objects();
        let id = format!("{}.{extension}", copy.object);
        let own = if is_id { id } else { copy.sibling(extension).unwrap() };
        let own = self.x.put_object(&own, bytes);
        let sent = digest_of(bytes).unwrap_or(own.stat.size.as_bytes());
        copy.sent.insert(extension.to_owned(), sent);
        if is_id {
            copy.beside.insert(extension.to_owned(), own.object.clone());
        } else {
            copy.objects.beside.insert(extension.to_owned(), own.clone());
        }
        self.records(at, "x", copy);
        own
    }

    /// Another PC with the same clips and the same storages.
    pub(crate) fn other_pc(&self, name: &str) -> Self {
        let dir = TempDir::new(name);
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        fs::create_dir_all(paths.clips_dir().join("cs2")).unwrap();
        let clips = self.clips.iter().map(|(id, video)| {
            let own = paths.clips_dir().join("cs2").join(video.file_name().unwrap());
            fs::copy(video.with_extension("json"), own.with_extension("json")).unwrap();
            (*id, own)
        });
        let (clips, board) = (clips.collect(), Arc::default());
        let (steps, x, y) = (Arc::clone(&self.steps), Arc::clone(&self.x), Arc::clone(&self.y));
        let (starts_none, changed) = Default::default();
        let library = Catalogue::of(&paths);
        let own = Self { dir, paths, library, board, steps, x, y, clips, starts_none, changed };
        own.comes("x", &own.x);
        own.comes("y", &own.y);
        own
    }

    pub(super) fn end(&self, name: &'static str, target: &Arc<FakeTarget>) -> Bucket {
        let target = Arc::clone(target);
        let journals = self.dir.join("journals").join(name);
        Bucket::new(name, journals, Box::new(move || Arc::clone(&target) as _))
    }

    pub(crate) fn comes(&self, name: &'static str, target: &Arc<FakeTarget>) {
        self.board.comes(Arc::new(self.end(name, target)));
    }

    pub(crate) fn carrier(&self) -> (Carrier, Receiver<Option<Shown>>) {
        let (told, hears) = channel();
        let changed = Arc::clone(&self.changed);
        let tools = Tools {
            library: Arc::clone(&self.library),
            clock: Arc::clone(&self.steps) as _,
            timing: Pacing::Stepped(Arc::clone(&self.steps)).timing(),
            board: Arc::clone(&self.board),
            free_space: |_folder| Ok(ByteSize::from_bytes(u64::MAX)),
            told: Box::new(move |shown| drop(told.send(shown))),
            changed: Box::new(move |clips| changed.lock().unwrap().push(clips)),
            starts_none: Arc::clone(&self.starts_none),
        };
        (Carrier::cut_in(tools, ByteSize::from_bytes(PART)), hears)
    }

    pub(crate) fn order(&self, to: Goes) -> Order {
        let list = self.clips.iter().map(|(id, _)| (*id, 1)).collect();
        Order::new(addon("x"), to, true, list)
    }

    pub(crate) fn entry(&self, at: usize) -> ClipEntry {
        read_listed(&self.clips[at].1).unwrap()
    }

    /// The storages that have a checked copy of the clip `at`, by its files.
    pub(crate) fn held(&self, at: usize) -> Vec<String> {
        let copies = self.entry(at).sidecar.copies;
        copies.iter().filter(|own| own.stands_for_video).map(|own| own.addon.to_string()).collect()
    }
}

/// Whether the bytes of the clip `at` are in `target`.
pub(crate) fn is_in(target: &FakeTarget, at: usize) -> bool {
    let name = format!("cs2/clip {at}.mp4");
    let bytes = Some(bytes(u32::try_from(at).unwrap()));
    let mut own = target.objects().into_iter().filter(|own| names::bare(own).ends_with(&name));
    own.any(|own| target.object(&own) == bytes)
}

/// The bytes of the clip `at`: no two alike.
pub(crate) fn bytes(at: u32) -> Vec<u8> {
    let len = usize::try_from(PART).unwrap() * usize::try_from(at % 3).unwrap() + 700;
    (0_u32..).map(|own| (own * 7 + at).to_le_bytes()[0]).take(len).collect()
}

pub(crate) fn y() -> Goes {
    Goes::Place(addon("y"))
}

pub(crate) fn refused() -> TargetError {
    TargetError::new(Problem::KeysRefused, "the key is not valid")
}

/// The next word of the carrier that `is_it`.
pub(crate) fn until(hears: &Receiver<Option<Shown>>, is_it: impl Fn(&Shown) -> bool) -> Shown {
    hears.iter().flatten().find(is_it).unwrap()
}

/// Whether anything of the clip with this `video` is in the library.
pub(crate) fn is_here(video: &Path) -> bool {
    video.exists() || video.with_extension("json").exists()
}

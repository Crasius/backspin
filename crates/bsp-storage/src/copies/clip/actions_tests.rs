//! The actions on a clip's copy in a bucket in memory.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt as _;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bsp_cloud::settings::CloudPlayback;
use bsp_cloud::target::fake::{Call, FakeTarget};
use bsp_cloud::target::{Problem, RemoteRef, RemoteStat, TargetError};
use bsp_cloud::wait::Timing;
use bsp_cloud::{Objects, TargetId};
use bsp_model::addon::AddonId;
use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use bsp_model::scratch::Folder;
use bsp_model::time::{ManualClock, Timestamp, WallTime};
use bsp_store::AppPaths;
use bsp_store::library;
use bsp_store::library::catalogue::Catalogue;

use super::*;
use crate::copies::front::Facts;
use crate::copies::{Kind, Words};
use crate::threads::NetworkThreads;

/// Others may read the file, and nobody may replace it.
const FILE_SHARE_READ: u32 = 1;
const WALL: WallTime = WallTime::from_unix_millis(1_794_500_000_000);
/// The video's object of the tests' copies.
const OBJECT: &str = "backspin/test/clip.mp4";

/// The bucket as it is set up now.
#[derive(Clone)]
struct Settings {
    /// `None` is no bucket set up.
    target: Option<TargetId>,
    /// Its key may delete, by its last connection test.
    can_delete: bool,
    has_keys: bool,
}

/// The place: a bucket in memory.
struct Bucket {
    target: Arc<FakeTarget>,
    words: Words,
    settings: Mutex<Settings>,
}

impl Bucket {
    fn settings(&self) -> MutexGuard<'_, Settings> {
        self.settings.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn on(&self, entry: &ClipEntry, target: &TargetId) -> Option<CloudCopy> {
        CloudCopy::on_addon(&entry.sidecar, self.addon().as_str(), target)
    }
}

impl Place for Bucket {
    fn addon(&self) -> AddonId {
        AddonId::cloud_s3()
    }

    fn words(&self) -> &Words {
        &self.words
    }

    fn playback(&self) -> CloudPlayback {
        CloudPlayback::default()
    }

    fn takes_clips(&self) -> Option<String> {
        self.settings().target.is_some().then(|| "Backblaze B2 (backspin)".to_owned())
    }

    fn may_delete(&self) -> bool {
        self.settings().can_delete
    }

    fn copy_of(&self, entry: &ClipEntry) -> Option<CloudCopy> {
        self.on(entry, &TargetId::new("main")?)
    }

    fn current_copy(&self, entry: &ClipEntry) -> Result<Option<CloudCopy>, Kept> {
        let target = self.settings().target.clone();
        Ok(self.on(entry, &target.ok_or_else(|| self.words.no_place())?))
    }

    fn reach(&self, _copy: &CloudCopy) -> Result<Arc<dyn Target>, Kept> {
        if !self.settings().has_keys {
            return Err(self.words.no_secret("Backblaze B2"));
        }
        Ok(Arc::clone(&self.target) as _)
    }

    fn keeps(&self, _entry: &ClipEntry) -> Option<Text> {
        None
    }

    fn unshare(&self, _clip: ClipId, _copy: &CloudCopy) -> Result<(), Kept> {
        Ok(())
    }
}

/// A clip only on its copy in a bucket in memory: the bucket holds the video, the clip's sidecar,
/// its picture and its input track, the sidecar here names the copy (`verified` or not) and the
/// video is gone from this PC.
struct Away {
    site: Site,
    place: Arc<Bucket>,
    entry: ClipEntry,
    copy: CloudCopy,
    _dir: Folder,
}

/// A library of one clip whose video is here, and a bucket.
fn site_with_clip(name: &str) -> (Site, Arc<Bucket>, ClipEntry, Folder) {
    let dir = Folder::new(&format!("bsp-bucket-{name}"));
    let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
    std::fs::create_dir_all(paths.clips_dir()).unwrap();
    let video = paths.clips_dir().join("clip.mp4");
    std::fs::write(&video, b"video").unwrap();
    let mut sidecar: Sidecar = serde_json::from_str(
        r#"{"version":5,"id":"1","game":"test","game_name":"Test Game","kind":"auto",
        "created":1,"duration":10,"video":{"codec":"av1","width":1,"height":1,
        "frame_rate":{"num":60,"den":1},"bitrate":1}}"#,
    )
    .unwrap();
    // An id of this process: the clip's lock is named by it and shared by the whole session.
    sidecar.id = ClipId::from_u128(u128::from(std::process::id()) << 64);
    let library = Catalogue::of(&paths);
    let entry = library::write_new(&library, &sidecar, &video).unwrap();
    let place = Arc::new(Bucket {
        target: Arc::new(FakeTarget::new()),
        words: Words::new(Kind::Bucket, "Private Cloud"),
        settings: Mutex::new(Settings {
            target: TargetId::new("main"),
            can_delete: true,
            has_keys: true,
        }),
    });
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(1), WALL));
    let own = Arc::clone(&place) as Arc<dyn Place>;
    let site =
        Site::new((paths, library), (clock, Timing::real()), own, Arc::new(Facts::default()));
    (site, place, entry, dir)
}

/// Records a copy of `entry` on the site's target with `etag`; the clip with it.
fn with_copy_as(
    site: &Site,
    entry: &ClipEntry,
    (etag, objects): (&str, Objects),
    verified: bool,
) -> ClipEntry {
    let copy = CloudCopy {
        beside: BTreeMap::new(),
        sent: BTreeMap::new(),
        objects,
        target: TargetId::new("main").unwrap(),
        object: OBJECT.to_owned(),
        size: entry.size,
        file_modified: entry.modified,
        etag: etag.to_owned(),
        crc64nvme: None,
        uploaded: WALL,
        verified,
        left: Vec::new(),
    };
    library::update_sidecar(&site.library, entry, |s| s.copies.push(copy.into_copy("Backblaze B2")))
        .unwrap()
}

/// What the menu of `clip` alone offers.
fn menu(site: &Site, clip: &str) -> Vec<Action> {
    let mut offers = offered(site, &[clip.to_owned()]);
    assert_eq!(offers.len(), 1, "one offer for the one clip asked");
    offers.remove(0).actions
}

impl Away {
    fn new(name: &str, verified: bool) -> Self {
        let (site, place, entry, dir) = site_with_clip(name);
        let bucket = &place.target;
        if !verified {
            bucket.opaque_etags();
        }
        bucket.put_object(OBJECT, &std::fs::read(&entry.video_path).unwrap());
        let sidecar = std::fs::read(&entry.sidecar_path).unwrap();
        let files = [("json", &sidecar[..]), ("jpg", b"picture"), ("bspinput", b"track")];
        let beside = files.map(|(extension, bytes)| {
            let object = format!("backspin/test/clip.{extension}");
            (extension.to_owned(), bucket.put_object(&object, bytes))
        });
        let etag = bucket.stat(&RemoteRef::named(OBJECT.to_owned())).unwrap().etag;
        let objects = Objects { beside: beside.into(), ..Objects::default() };
        let entry = with_copy_as(&site, &entry, (&etag, objects), verified);
        std::fs::remove_file(&entry.video_path).unwrap();
        let copy = place.copy_of(&entry).unwrap();
        Self { site, place, entry, copy, _dir: dir }
    }

    fn bucket(&self) -> &FakeTarget {
        &self.place.target
    }

    /// Runs the Bring back; what it answered and what `told` heard.
    fn bring_back(&self) -> (Ran, Vec<(u64, u64)>) {
        let heard = RefCell::new(Vec::new());
        let told = |done: u64, total: u64| heard.borrow_mut().push((done, total));
        let stop = StopSignal::new();
        let of = (&self.entry, &self.copy);
        let line = Arc::clone(&self.place.target) as Arc<dyn Target>;
        let ran = bring_back(&self.site, of, &line, (&stop, &told));
        (ran, heard.into_inner())
    }

    /// Whether the video is here, the copies the sidecar here names, the objects the bucket holds
    /// and whether the sidecar marks the clip as brought back.
    fn state(&self) -> (bool, usize, usize, bool) {
        let here = self.entry.video_path.exists();
        let found = self.site.entry(&self.entry.id.to_string()).unwrap();
        let (copies, marked) = (found.sidecar.copies.len(), found.sidecar.brought_back);
        (here, copies, self.bucket().objects().len(), marked)
    }
}

/// Regression: Bring back showed no progress and left the clip marked as in the cloud. Bring back
/// says how far the download is, and after the proven download the copy's objects are gone from the
/// bucket, the sidecar here names no copy, the clip is marked as brought back and the app is told to
/// read the clip again.
#[test]
fn bring_back_tells_its_progress_and_moves_the_clip_back() {
    let away = Away::new("back-move", true);
    let clip = away.entry.id.to_string();
    let label = |away: &Away| menu(&away.site, &clip).swap_remove(0).label;
    assert_eq!(label(&away), "Move back to this PC", "the entry says that the copy goes");
    assert_eq!(away.state(), (false, 1, 4, false));
    let (ran, heard) = away.bring_back();
    let changed = Some(FromStorage::ClipChanged { clip });
    let sentence = away.place.words.moved_back();
    assert_eq!(ran, Ok((Outcome::Changed, Some(sentence), changed)));
    assert_eq!((heard.first(), heard.last()), (Some(&(0, 5)), Some(&(5, 5))), "{heard:?}");
    assert_eq!(std::fs::read(&away.entry.video_path).unwrap(), b"video");
    let input = library::input::input_path(&away.entry.video_path);
    assert_eq!(std::fs::read(input).unwrap(), b"track", "all of it comes back");
    assert_eq!(away.state(), (true, 0, 0, true), "here, no copy named, none there, marked");
}

/// The next clip comes over as many connections as this one showed that the line carries.
#[test]
fn a_clip_after_a_fast_one_comes_over_more_connections() {
    let away = Away::new("back-fast", true);
    let video = vec![7; 8 << 20];
    let RemoteStat { size, etag, .. } = away.bucket().put_object(OBJECT, &video).stat;
    let copy = CloudCopy { size, etag, ..away.copy.clone() };
    let next = || away.site.brings.count().now();
    assert_eq!(next(), 16);
    let (dest, stop) = (away.entry.video_path.with_file_name("fast.mp4"), StopSignal::new());
    let bringing = Bringing { copy: &copy, dest: &dest, map: None, held: None };
    away.site.downloads(away.bucket(), bringing, (&stop, &|_, _| {})).unwrap();
    assert_eq!(next(), 48, "all of it came at once");
}

/// Regression: a clip that goes on where a try before it ended brought its last piece in no time, and the next
/// one began with as many connections as if the whole of it had come so.
#[test]
fn a_clip_that_goes_on_teaches_the_next_one_nothing() {
    let away = Away::new("back-goes-on", true);
    let video = vec![7; 8 << 20];
    let RemoteStat { size, etag, .. } = away.bucket().put_object(OBJECT, &video).stat;
    let copy = CloudCopy { size, etag, ..away.copy.clone() };
    let folder = away.site.paths.clips_dir().join("on its way");
    std::fs::create_dir(&folder).unwrap();
    let (dest, map) = (folder.join("clip.mp4"), folder.join("map.json"));
    let bringing = Bringing { copy: &copy, dest: &dest, map: Some(&map), held: None };
    let stop = StopSignal::new();
    let stops = |done, all| {
        if done == all {
            stop.stop();
        }
    };
    away.site.downloads(away.bucket(), bringing, (&stop, &stops)).unwrap_err();
    let files = std::fs::read_dir(&folder).unwrap().map(|own| own.unwrap().path());
    let partial = files.into_iter().find(|own| *own != map).unwrap();
    let mut held = std::fs::read(&partial).unwrap();
    held[0] ^= 1;
    std::fs::write(&partial, held).unwrap();

    away.site.downloads(away.bucket(), bringing, (&StopSignal::new(), &|_, _| {})).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), video);
    assert_eq!(away.site.brings.count().now(), 16);
}

/// The check before another copy goes: the bucket the target names now is asked. The settings of a
/// target may name another bucket than the one the copy went to, under the same id: the clip is not
/// there, and the entry stands for nothing any more, so the plan sends the clip again. Without an
/// answer, and without a target in the settings, nothing is known or changed.
#[test]
fn a_check_asks_the_bucket_of_the_settings_now() {
    let away = Away::new("check", true);
    let clip = away.entry.id.to_string();
    let ask = |bucket: &FakeTarget| {
        check((&away.site.library, bucket), &AddonId::cloud_s3(), (&away.entry, &away.copy))
            .map(|ran| ran.0)
            .map_err(|why| why.source())
    };
    let stands = || {
        let read = std::fs::read(&away.entry.sidecar_path).unwrap();
        let sidecar: Sidecar = serde_json::from_slice(&read).unwrap();
        sidecar.copies[0].stands_for_video
    };
    assert_eq!(ask(away.bucket()), Ok(Outcome::Nothing), "it is there");
    let offline = TargetError::new(Problem::Unreachable, "no answer");
    away.bucket().fail_next(Call::Stat, 1, &offline);
    assert_eq!((ask(away.bucket()), stands()), (Err("no answer.".to_owned()), true));

    let stop = StopSignal::new();
    let run = || run(&away.site, OnCopy::Check, &clip, (&stop, &|_, _| {})).map(|ran| ran.0);
    away.place.settings().has_keys = false;
    assert!(run().expect_err("the test's store holds no keys").source().contains("keys"));
    away.place.settings().target = TargetId::new("another");
    assert_eq!((run(), stands()), (Ok(Outcome::NotThere), true), "no copy on this target");
    away.place.settings().target = None;
    assert!(run().is_err(), "nothing is set up: no answer");

    assert_eq!((ask(&FakeTarget::new()), stands()), (Ok(Outcome::NotThere), false));
}

/// Nothing in the bucket is deleted unless the download was proven: a download that fails (the
/// object was replaced) or is stopped changes nothing anywhere.
#[test]
fn a_failed_or_stopped_bring_back_changes_nothing_anywhere() {
    let away = Away::new("back-failed", true);
    away.bucket().put_object(OBJECT, b"other");
    let (ran, _) = away.bring_back();
    let failed = ran.expect_err("the object is not the copy's").source();
    assert!(failed.starts_with("The clip was not brought back"), "{failed}");
    assert_eq!((away.state(), away.bucket().deleted()), ((false, 1, 4, false), 0));

    let away = Away::new("back-stopped", true);
    let stop = StopSignal::new();
    stop.stop();
    let ran = run(&away.site, OnCopy::BringBack, &away.entry.id.to_string(), (&stop, &|_, _| {}));
    assert_eq!(ran, Err(STOPPED.into()));
    assert_eq!((away.state(), away.bucket().deleted()), ((false, 1, 4, false), 0));
}

/// Regression: a stop once the last byte had come was not heard, and the copy went. Nor did a stop end the
/// call that was on its way: a storage that does not answer held the job until its time ran out.
#[test]
fn a_stop_is_heard_until_the_copy_goes() {
    let stopped = |away: &Away, stop: &StopSignal, told: &dyn Fn(u64, u64)| {
        let ran = run(&away.site, OnCopy::BringBack, &away.entry.id.to_string(), (stop, told));
        assert_eq!(ran, Err(STOPPED.into()));
        assert_eq!((away.state(), away.bucket().deleted()), ((false, 1, 4, false), 0));
        assert_eq!(away.bucket().hang_ups(), 1, "what is on its way ends");
    };
    let (away, stop) = (Away::new("stop-late", true), StopSignal::new());
    let told = |done, all| {
        if done == all {
            stop.stop();
        }
    };
    stopped(&away, &stop, &told);

    // While the picture comes.
    let (away, stop) = (Away::new("stop-early", true), Arc::new(StopSignal::new()));
    let stops = Arc::clone(&stop);
    away.bucket().meanwhile(Call::Read, move |_| stops.stop());
    away.bucket().fail_next(Call::Read, 1, &TargetError::new(Problem::Unreachable, "hung up"));
    stopped(&away, &stop, &|_, _| {});

    // The video is in its place, and the copy goes next: no call is on its way that may end.
    let (away, stop) = (Away::new("stop-last", true), StopSignal::new());
    restore(&away);
    stop.stop();
    let of = (&away.entry, &away.copy);
    let settled = settle(&away.site, of, away.bucket(), (true, None), &stop);
    let (outcome, sentence, _) = settled.expect("the video came back");
    let said = "The clip is on this PC again. Its copy stays in the cloud storage: the download was \
                stopped.";
    assert_eq!((outcome, sentence.unwrap().source().as_str()), (Outcome::ChangedInPart, said));
    assert_eq!((away.state(), away.bucket().deleted()), ((true, 1, 4, true), 0));
}

/// Where the copy cannot go, the video still comes back, the copy and its entry stay and the toast
/// says why: a key that may not delete (no delete is tried), a bucket that refuses the delete (the
/// video there is not reached, so the copy still plays), and a copy that is not verified, whose
/// download is checked by its size only.
#[test]
fn a_copy_that_cannot_be_deleted_stays_with_its_entry_and_the_toast_says_why() {
    let stays = |ran: Ran, why: &str| {
        let (outcome, sentence, changed) = ran.expect("the video came back");
        let sentence = sentence.expect("a sentence says what stayed").source();
        let said = "The clip is on this PC again. Its copy stays in the cloud storage: ";
        assert!(sentence.starts_with(said) && sentence.contains(why), "{sentence}");
        assert_eq!((outcome, changed.is_some()), (Outcome::ChangedInPart, true), "a warning");
    };
    let no_right = Away::new("back-no-right", true);
    no_right.place.settings().can_delete = false;
    let clip = no_right.entry.id.to_string();
    let label = menu(&no_right.site, &clip).swap_remove(0).label;
    assert_eq!(label, "Bring back to this PC", "nothing will go: no move");
    stays(no_right.bring_back().0, "the key of this cloud storage may not delete");
    assert_eq!((no_right.state(), no_right.bucket().deleted()), ((true, 1, 4, true), 0));

    // The user sends that clip away again: the mark goes with the video.
    let here = no_right.site.entry(&clip).unwrap();
    let removed = remove_from_pc(&no_right.site, (&here, &no_right.copy), no_right.bucket());
    assert_eq!(removed.map(|ran| ran.0), Ok(Outcome::Changed));
    assert_eq!(no_right.state(), (false, 1, 4, false), "Remove from this PC clears the mark");

    let refusing = Away::new("back-refused", true);
    let refused = TargetError::new(Problem::KeysRefused, "access denied");
    refusing.bucket().fail_next(Call::Delete, 1, &refused);
    stays(refusing.bring_back().0, "access denied");
    assert_eq!(refusing.state(), (true, 1, 4, true), "the first delete failed: all stay");

    let unverified = Away::new("back-unverified", false);
    // No menu shows such a clip (without its video it is in no library): the words alone.
    assert_eq!(back_label(&unverified.copy, true), "Bring back to this PC");
    stays(unverified.bring_back().0, "the download could not be checked against it");
    assert_eq!((unverified.state(), unverified.bucket().deleted()), ((true, 1, 4, true), 0));
}

/// Regression: a Bring back put the video in its place, and before it marked the clip the limits of this
/// PC took that video, because the copy in the cloud stood for it. The mark was written all the same,
/// into the sidecar that was left, and the copy was deleted: nothing of the clip remained. After the
/// mark the video has to be here, and the one that was fetched.
#[test]
fn a_copy_stays_when_the_video_that_came_back_is_gone_again() {
    let away = Away::new("back-gone", true);
    let (of, stop) = ((&away.entry, &away.copy), StopSignal::new());
    let settled = || settle(&away.site, of, away.bucket(), (true, None), &stop);
    let said = settled().expect_err("no video is here").source();
    assert_eq!(said, "The clip was not brought back: its video did not stay on this PC.");
    assert_eq!((away.state(), away.bucket().deleted()), ((false, 1, 4, false), 0));

    std::fs::write(&away.entry.video_path, b"another video").unwrap();
    settled().expect_err("another video is here");
    assert_eq!((away.state(), away.bucket().deleted()), ((true, 1, 4, false), 0));
}

/// Regression: the input track of a clip was not brought back, and the copy with the only one there is was
/// deleted all the same. It stays until all that lies beside the video is here, and the toast says what did
/// not come and why. A fetch, after which another video takes the place of the copy, ends with that.
#[test]
fn a_copy_stays_while_a_file_beside_its_video_did_not_come_back() {
    let stop = StopSignal::new();
    let cases = [("bspinput", "input data", "it does not read"), ("jpg", "preview picture", "")];
    for (extension, what, why) in cases {
        for is_fetch in [false, true] {
            let away = Away::new("back-lacks", true);
            let path = away.entry.video_path.with_extension(extension);
            if extension == "jpg" {
                // This PC cannot write it.
                away.bucket().meanwhile(Call::Read, move |_| {
                    std::fs::create_dir(&path).unwrap();
                    std::fs::write(path.join("in the way"), b"").unwrap();
                });
            } else {
                std::fs::write(path.with_extension("jpg"), b"own").unwrap();
                let refused = TargetError::new(Problem::Rejected, why);
                away.bucket().fail_next(Call::Read, 1, &refused);
            }
            let clip = away.entry.id.to_string();
            let (said, is_back) = if is_fetch {
                let ran = run(&away.site, OnCopy::Fetch, &clip, (&stop, &|_, _| {}));
                (ran.expect_err("it would lose the file"), false)
            } else {
                let (outcome, sentence, _) = away.bring_back().0.expect("the video came back");
                assert_eq!(outcome, Outcome::ChangedInPart);
                (sentence.expect("a sentence says what stayed"), true)
            };
            let said = said.source();
            assert!(said.contains(what) && said.contains(why), "{said}");
            assert_eq!(said.contains("Its copy stays in the cloud storage"), is_back, "{said}");
            assert_eq!((away.state(), away.bucket().deleted()), ((is_back, 1, 4, is_back), 0));
        }
    }
}

/// Regression: the clip could not be marked as brought back, and the user heard of the input track alone that
/// did not come. Without the mark this PC may take the video again, or send it away. It is said beside
/// whatever else keeps the copy.
#[test]
fn a_clip_that_was_not_marked_is_said_whatever_keeps_the_copy() {
    for is_checked in [true, false] {
        let away = Away::new("back-unmarked", is_checked);
        let reads = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).to_owned();
        let _held = reads.open(&away.entry.sidecar_path).unwrap();
        if is_checked {
            std::fs::write(away.entry.video_path.with_extension("jpg"), b"own").unwrap();
            let refused = TargetError::new(Problem::Rejected, "it does not read");
            away.bucket().fail_next(Call::Read, 1, &refused);
        }
        let (outcome, sentence, _) = away.bring_back().0.expect("the video came back");
        let said = sentence.unwrap().source();
        let other = if is_checked { "input data" } else { "could not be checked" };
        assert!(said.contains(other) && said.contains("could not be marked"), "{said}");
        assert_eq!((outcome, away.state()), (Outcome::ChangedInPart, (true, 1, 4, false)));
    }
}

/// Regression: while the video came, a look at the place found an input track of another PC beside it and wrote
/// it into the copy. It went with the copy, and nobody had brought it here.
#[test]
fn a_copy_stays_when_it_has_a_file_more_by_now() {
    let away = Away::new("back-more", true);
    let records = |copy: CloudCopy| {
        let (own, entry) = (Arc::clone(&away.site.library), away.entry.clone());
        move || {
            let patch = CopyPatch::Record(copy.into_copy("Backblaze B2"));
            library::patch_copy(&own, &entry.sidecar_path, entry.id, &patch).unwrap();
        }
    };
    let mut before = away.copy.clone();
    before.drops("bspinput");
    records(before.clone())();
    let finds = records(away.copy.clone());
    away.bucket().meanwhile(Call::Read, move |_| finds());
    let away = Away { copy: before, ..away };
    let (outcome, sentence, _) = away.bring_back().0.expect("the video came back");
    let said = sentence.unwrap().source();
    assert!(said.contains("the clip's copy there is another one by now"), "{said}");
    assert_eq!((outcome, away.state()), (Outcome::ChangedInPart, (true, 1, 4, true)));
    assert_eq!(away.bucket().deleted(), 0);
}

/// Regression: beside a game the picture and the input track came on any processor, also the game's: the thread
/// asked where it may run only once the video came.
#[test]
fn a_bring_back_beside_a_game_keeps_to_the_recorders_processors() {
    let (away, stop) = (Away::new("back-placed", true), StopSignal::new());
    away.site.facts.set_no_game(false);
    away.bucket().meanwhile(Call::Read, |_| {
        assert_eq!(NetworkThreads::placed_for(), Some(true));
    });
    run(&away.site, OnCopy::BringBack, &away.entry.id.to_string(), (&stop, &|_, _| {})).unwrap();
    assert_eq!(away.state(), (true, 0, 0, true));
}

/// Whether the first copy that the sidecar of `entry` names stands for its video.
fn stands(entry: &ClipEntry) -> Option<bool> {
    let read = std::fs::read(&entry.sidecar_path).unwrap();
    let sidecar: Sidecar = serde_json::from_slice(&read).unwrap();
    sidecar.copies.first().map(|copy| copy.stands_for_video)
}

/// Regression: a copy was deleted at the place first and taken out of the sidecar after it. A program
/// that ended in between left a video whose sidecar named a copy that was gone, and the limits of this
/// PC took the video on its word. While the video is here the sidecar says first that the copy stands
/// for nothing, after a Bring back too, and the user can delete it again. It stands again when nothing
/// was deleted. Without the video here the copy is all there is, and the entry stays as it is until
/// the copy is gone.
#[test]
fn a_copy_stands_for_nothing_before_it_is_deleted() {
    let stop = StopSignal::new();
    for (is_here, is_back) in [(true, false), (false, false), (true, true)] {
        let away = Away::new("stands-first", true);
        let seen = Arc::new(Mutex::new(None));
        let (entry, saw) = (away.entry.clone(), Arc::clone(&seen));
        away.bucket().meanwhile(Call::Delete, move |_| {
            *saw.lock().unwrap() = Some(stands(&entry));
        });
        let clip = away.entry.id.to_string();
        let ran = if is_back {
            away.bring_back().0
        } else {
            if is_here {
                restore(&away);
            }
            run(&away.site, OnCopy::DeleteRemote, &clip, (&stop, &|_, _| {}))
        };
        assert_eq!(ran.unwrap().0, Outcome::Changed);
        assert_eq!(*seen.lock().unwrap(), Some(Some(!is_here)), "here: {is_here}, back: {is_back}");
        assert_eq!((stands(&away.entry), away.bucket().objects().len()), (None, 0));
    }

    let away = Away::new("stands-again", true);
    restore(&away);
    let clip = away.entry.id.to_string();
    let refused = TargetError::new(Problem::KeysRefused, "access denied");
    away.bucket().fail_next(Call::Delete, 1, &refused);
    run(&away.site, OnCopy::DeleteRemote, &clip, (&stop, &|_, _| {})).unwrap_err();
    assert_eq!((stands(&away.entry), away.state()), (Some(true), (true, 1, 4, false)));
}

/// Regression: the place deleted the video and its answer was lost, and the entry stood for the video again:
/// the automatic removal took the one on this PC on its word, and nothing was left. Without an answer the copy
/// may be gone, so the entry stands for nothing until the place says so, and the user can delete it again. A
/// place that does not answer at all was asked for nothing, and the copy stays the one it was.
#[test]
fn a_copy_stands_for_nothing_when_the_answer_to_its_delete_was_lost() {
    let stop = StopSignal::new();
    let delete = |away: &Away| {
        let clip = away.entry.id.to_string();
        run(&away.site, OnCopy::DeleteRemote, &clip, (&stop, &|_, _| {}))
    };
    let away = Away::new("stands-unknown", true);
    restore(&away);
    let offline = TargetError::new(Problem::Unreachable, "no answer");
    away.bucket().fail_next(Call::Stat, 1, &offline);
    delete(&away).unwrap_err();
    assert_eq!((stands(&away.entry), away.bucket().deleted()), (Some(true), 0));

    away.bucket().lose_answer(Call::Delete);
    delete(&away).unwrap_err();
    assert_eq!((stands(&away.entry), away.bucket().object(OBJECT)), (Some(false), None));
    let now = away.site.entry(&away.entry.id.to_string()).unwrap();
    let copy = away.place.copy_of(&now).unwrap();
    let after = (AfterUpload::Remove, &(|_: &ClipEntry| true) as _);
    release_copy((&away.site.library, away.bucket()), &copy, after, &now, "a test").unwrap_err();
    assert_eq!(away.state(), (true, 1, 3, false), "the video stays on this PC");
    assert_eq!(delete(&away).unwrap().0, Outcome::Changed);
    assert_eq!(away.state(), (true, 0, 0, false));
}

/// Regression: a copy was deleted while a cut of its clip went up. The cut was recorded in its place before the
/// answer to the delete came, and then the delete took that record out: nothing knew of the cut any more. The
/// same for a check that found the copy gone. What an own job recorded of the same video meanwhile goes with it.
#[test]
fn a_copy_that_was_recorded_meanwhile_is_not_forgotten() {
    let stop = StopSignal::new();
    let cases = [
        (OnCopy::DeleteRemote, Call::Delete, true),
        (OnCopy::DeleteRemote, Call::Delete, false),
        (OnCopy::Check, Call::Stat, true),
        (OnCopy::Check, Call::Stat, false),
    ];
    for (asked, call, is_cut) in cases {
        let away = Away::new("recorded-meanwhile", true);
        restore(&away);
        if asked == OnCopy::Check {
            away.bucket().delete(&away.copy.video()).unwrap();
        }
        let (entry, target) = (away.entry.clone(), away.copy.target.clone());
        let own = Arc::clone(&away.site.library);
        away.bucket().meanwhile(call, move |_| {
            let now = library::read_listed(&entry.video_path).unwrap();
            let mut copy = CloudCopy::on(&now.sidecar, &target).unwrap();
            copy.sent.insert("jpg".to_owned(), 5);
            if is_cut {
                copy = CloudCopy { object: "the cut.mp4".to_owned(), verified: true, ..copy };
            }
            let patch = CopyPatch::Record(copy.into_copy("Backblaze B2"));
            library::patch_copy(&own, &entry.sidecar_path, entry.id, &patch).unwrap();
        });
        let clip = away.entry.id.to_string();
        run(&away.site, asked, &clip, (&stop, &|_, _| {})).unwrap();
        let now = away.place.copy_of(&away.site.entry(&clip).unwrap());
        match (asked, is_cut) {
            (_, true) => {
                let now = now.unwrap();
                assert_eq!((now.object.as_str(), now.verified), ("the cut.mp4", true));
            }
            (OnCopy::Check, false) => assert!(now.unwrap().objects.gone),
            _ => assert_eq!(now, None),
        }
    }
}

/// The video of the clip is on this PC as its copy records it.
fn restore(away: &Away) {
    let video = std::fs::File::create(&away.entry.video_path).unwrap();
    std::io::Write::write_all(&mut &video, b"video").unwrap();
    let millis = u64::try_from(away.copy.file_modified.as_unix_millis()).unwrap();
    let modified = std::time::UNIX_EPOCH + std::time::Duration::from_millis(millis);
    video.set_modified(modified).unwrap();
}

/// A picture that was sent while the download ran is of the same copy and goes with it; a copy of
/// another video that took its place since stays with its entry.
#[test]
fn a_copy_goes_as_the_sidecar_names_it_now() {
    let renew = |away: &Away, change: &dyn Fn(&mut CloudCopy)| {
        let mut now = away.copy.clone();
        change(&mut now);
        let now = now.into_copy("Backblaze B2");
        let (path, now) = (&away.entry.sidecar_path, CopyPatch::Record(now));
        library::patch_copy(&away.site.library, path, away.entry.id, &now).unwrap();
    };
    let delete = |away: &Away, copy: &CloudCopy| {
        let came_to = delete_there(&away.site, (&away.entry, copy), away.bucket());
        came_to.map_err(|why| why.source())
    };
    let away = Away::new("goes-renewed", true);
    let picture = |bytes: &[u8]| {
        let sent = away.bucket().put_object("backspin/test/clip.jpg", bytes);
        BTreeMap::from([("jpg".to_owned(), sent)])
    };
    let mut at_first = away.copy.clone();
    at_first.objects.beside.extend(picture(b"the first picture"));
    let since = picture(b"the next one");
    renew(&away, &|now| now.objects.beside.extend(since.clone()));
    assert_eq!(delete(&away, &at_first), Ok(Deleted::Whole));
    assert_eq!(away.bucket().objects(), [""; 0]);

    let away = Away::new("goes-another", true);
    renew(&away, &|now| now.etag = "\"another\"".to_owned());
    let said = "the clip's copy there is another one by now".to_owned();
    assert_eq!(delete(&away, &away.copy), Err(said));
    assert_eq!((away.bucket().deleted(), stands(&away.entry)), (0, Some(true)));
}

/// What lies at the place and is not the copy's stays, and the user hears it: another PC's upload in
/// the clip's place, and a file nobody can tell. What the place did not delete stays named by an entry
/// that stands for nothing, so the user can delete it again.
#[test]
fn what_stays_at_the_place_is_said() {
    let stop = StopSignal::new();
    let delete = |away: &Away| {
        let clip = away.entry.id.to_string();
        let ran = run(&away.site, OnCopy::DeleteRemote, &clip, (&stop, &|_, _| {})).unwrap();
        (ran.0, ran.1.expect("a sentence").source())
    };
    let away = Away::new("stays-replaced", true);
    away.bucket().put_object(OBJECT, b"theirs");
    let other = "What lies in the cloud storage now is not the copy that was sent there. It stays.";
    assert_eq!(delete(&away), (Outcome::ChangedInPart, other.to_owned()));
    assert_eq!(away.bucket().objects().len(), 4);

    let away = Away::new("stays-back", true);
    away.bucket().meanwhile(Call::Delete, |place| {
        place.put_object(OBJECT, b"theirs");
    });
    let (outcome, sentence, _) = away.bring_back().0.unwrap();
    assert_eq!(outcome, Outcome::ChangedInPart);
    assert_eq!(sentence.unwrap().source(), format!("The clip is on this PC again. {other}"));
    assert_eq!(away.state(), (true, 0, 4, true));

    let away = Away::new("stays-unknown", true);
    away.bucket().put_object("backspin/test/clip.json", b"{}");
    let unknown = "The clip was deleted in the cloud storage. A file beside it may belong to \
                   something else, so it stays in the cloud storage.";
    assert_eq!(delete(&away), (Outcome::ChangedInPart, unknown.to_owned()));
    assert_eq!(away.bucket().objects(), ["backspin/test/clip.json"]);

    for is_here in [false, true] {
        let away = Away::new("stays-refused", true);
        if is_here {
            std::fs::write(&away.entry.video_path, b"video").unwrap();
        }
        // A move takes it away: the storage is not to send it there again by itself.
        library::update_sidecar(&away.site.library, &away.entry, |own| {
            own.moved_from = vec![AddonId::cloud_s3()];
        })
        .unwrap();
        away.bucket().meanwhile(Call::Delete, |place| {
            place.meanwhile(Call::Delete, |place| {
                let busy = TargetError::new(Problem::Busy, "too much to do");
                place.fail_next(Call::Delete, 2, &busy);
            });
        });
        let (outcome, said) = delete(&away);
        assert_eq!(outcome, Outcome::ChangedInPart);
        assert!(said.contains("too much to do"), "{said}");
        assert_eq!(said.contains("once more"), is_here, "a clip that is nowhere has no menu");
        if is_here {
            assert_eq!(away.state(), (true, 1, 3, false));
            let left = away.site.entry(&away.entry.id.to_string()).unwrap().sidecar.moved_from;
            assert_eq!(left, [AddonId::cloud_s3()], "it still counts as moved away");
            assert_eq!(delete(&away).0, Outcome::Changed);
            assert_eq!(away.state(), (true, 0, 0, false));
        }
    }
}

/// With a multi-selection Bring back is offered as soon as one selected clip is away, and acts on
/// every selected clip. For a clip whose video is here, with a copy or without one, the job is done
/// with nothing to say, not failed, before any key is read (this test's place has none); the front
/// knows it without a scan once the control thread read the library.
#[test]
fn a_bring_back_of_a_clip_that_is_here_is_done_with_nothing_to_say() {
    let (site, place, entry, _dir) = site_with_clip("back-here");
    place.settings().has_keys = false;
    let clip = entry.id.to_string();
    let stop = StopSignal::new();
    let back = || run(&site, OnCopy::BringBack, &clip, (&stop, &|_, _| {}));
    assert_eq!(back(), Ok((Outcome::Nothing, None, None)), "no copy at all");
    with_copy_as(&site, &entry, ("e", Objects::default()), true);
    assert_eq!(back(), Ok((Outcome::Nothing, None, None)), "a copy, and the video here");
    assert!(!is_here(&site, &clip), "before the control thread's first read: not known");
    site.facts.set_clips([(entry.id, entry.video_path.clone())].into());
    assert!(is_here(&site, &clip));
    std::fs::remove_file(&entry.video_path).unwrap();
    assert!(!is_here(&site, &clip), "the video left: a Bring back has its download to make");
}

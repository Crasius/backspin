//! The actions on a clip's copy in a bucket in memory.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bsp_cloud::settings::CloudPlayback;
use bsp_cloud::target::fake::{Call, FakeTarget};
use bsp_cloud::target::{Problem, RemoteRef, TargetError};
use bsp_cloud::wait::Timing;
use bsp_cloud::{Objects, TargetId};
use bsp_model::addon::AddonId;
use bsp_model::clip::Sidecar;
use bsp_model::ids::ClipId;
use bsp_model::time::{ManualClock, Timestamp, WallTime};
use bsp_store::AppPaths;
use bsp_store::library;
use bsp_store::library::catalogue::Catalogue;

use super::*;
use crate::copies::front::Facts;
use crate::copies::{Kind, Words};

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
    dir: PathBuf,
}

/// A library of one clip whose video is here, and a bucket.
fn site_with_clip(name: &str) -> (Site, Arc<Bucket>, ClipEntry, PathBuf) {
    let dir = std::env::temp_dir().join(format!("bsp-bucket-{name}-{}", std::process::id()));
    let _absent = std::fs::remove_dir_all(&dir);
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
        beside: std::collections::BTreeMap::new(),
        sent: std::collections::BTreeMap::new(),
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
        Self { site, place, entry, copy, dir }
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
        let ran = bring_back(&self.site, of, self.bucket(), (&stop, &told));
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

impl Drop for Away {
    fn drop(&mut self) {
        let _cleaned = std::fs::remove_dir_all(&self.dir);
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
    let ran = bring_back(&away.site, (&away.entry, &away.copy), away.bucket(), (&stop, &|_, _| {}));
    assert_eq!(ran, Err(STOPPED.into()));
    assert_eq!((away.state(), away.bucket().deleted()), ((false, 1, 4, false), 0));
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
    let (site, place, entry, dir) = site_with_clip("back-here");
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
    let _cleaned = std::fs::remove_dir_all(&dir);
}

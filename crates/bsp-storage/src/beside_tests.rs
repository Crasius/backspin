use std::collections::BTreeMap;
use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bsp_cloud::target::fake::{Call, FakeTarget};
use bsp_cloud::target::share::ShareTarget;
use bsp_cloud::wait::Timing;
use bsp_model::time::{ManualClock, Timestamp};
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::{self, input};

use super::*;
use crate::uploads::jobs::{Places, Row};

const VIDEO: &str = "old folder/Test/clip.mp4";

/// A clip whose video is only at the place, in a folder of its own, and the place in memory.
struct Shelf {
    dir: PathBuf,
    library: Arc<Catalogue>,
    entry: ClipEntry,
    place: FakeTarget,
    clock: ManualClock,
    addon: AddonId,
    target: TargetId,
}

impl Shelf {
    /// `beside` are the objects of a place that names them itself; empty where names are keys.
    fn new(name: &str, beside: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        bsp_model::scratch::declare();
        let of_run = (std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = std::env::temp_dir().join(format!("bsp-kit-{name}-{}-{}", of_run.0, of_run.1));
        let library =
            Catalogue::of(&AppPaths::new(dir.join("config"), dir.join("local"), dir.clone()));
        let video = dir.join("Test").join("clip.mp4");
        fs::create_dir_all(dir.join("Test")).unwrap();
        fs::write(&video, b"video").unwrap();
        let mut sidecar: bsp_model::clip::Sidecar = serde_json::from_str(
            r#"{"version":7,"id":"1","game":"test","game_name":"Test","kind":"auto","created":1,
            "duration":10,"video":{"codec":"av1","width":1,"height":1,
            "frame_rate":{"num":60,"den":1},"bitrate":1}}"#,
        )
        .unwrap();
        // The clip's lock is named by its id and shared by the whole session.
        let id = u128::from(of_run.0) << 64 | u128::from(of_run.1) << 32;
        sidecar.id = ClipId::from_u128(id);
        library::write_new(&library, &sidecar, &video).unwrap();
        let entry = library::read_entry(&video).unwrap();
        let addon = AddonId::new("shelf").unwrap();
        let target = TargetId::new("main").unwrap();
        let own = |(extension, id): &(&str, &str)| ((*extension).to_owned(), (*id).to_owned());
        let copy = CloudCopy {
            target: target.clone(),
            object: if beside.is_empty() { VIDEO } else { "id-1" }.to_owned(),
            beside: beside.iter().map(own).collect(),
            sent: BTreeMap::new(),
            size: entry.size,
            file_modified: entry.modified,
            etag: "e".to_owned(),
            crc64nvme: None,
            uploaded: WallTime::from_unix_millis(1),
            verified: true,
        };
        let recorded = CopyPatch::Record(copy.into_copy_of(addon.clone(), "Shelf"));
        library::patch_copy(&library, &entry.sidecar_path, entry.id, &recorded).unwrap();
        fs::remove_file(&video).unwrap();
        let entry = library::read_listed(&video).unwrap();
        let clock = ManualClock::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1));
        Self { dir, library, entry, place: FakeTarget::new(), clock, addon, target }
    }

    fn write(&self, extension: &str, bytes: &[u8]) {
        fs::write(self.entry.video_path.with_extension(extension), bytes).unwrap();
    }

    fn copy(&self) -> CloudCopy {
        let entry = library::read_listed(&self.entry.video_path).unwrap();
        CloudCopy::on_addon(&entry.sidecar, "shelf", &self.target).unwrap()
    }

    fn is_behind(&self) -> bool {
        let away = [library::read_listed(&self.entry.video_path).unwrap()];
        let mut list = Behind::default();
        let now = WallTime::from_unix_millis(2);
        list.read((&[], &away), (&self.addon, &self.target), now, |_| false);
        !list.clips().is_empty()
    }

    fn send(&self, stays_in_use: &StaysInUse) -> Result<(), TransferError> {
        self.send_to(&self.place, stays_in_use)
    }

    fn send_to(&self, place: &dyn Target, stays_in_use: &StaysInUse) -> Result<(), TransferError> {
        let seat = Row::new(Places::One).seat(Timing::Speed(1), false);
        let sender = Sender {
            library: &self.library,
            addon: &self.addon,
            target_id: &self.target,
            target: place,
            clock: &self.clock,
            seat: &seat,
            checksum: false,
            stays_in_use,
        };
        send(&sender, &self.entry.video_path)
    }
}

impl Drop for Shelf {
    fn drop(&mut self) {
        // What stays lies in the temp folder.
        let _left_behind = fs::remove_dir_all(&self.dir);
    }
}

/// A copy from before the input track went along gets it once, and a changed title after it;
/// recording either asks for nothing more.
#[test]
fn an_older_copy_is_completed_once_and_then_follows_each_change() {
    let shelf = Shelf::new("once", &[]);
    shelf.write("bspinput", b"track");
    assert!(shelf.is_behind());
    shelf.send(&|_| false).unwrap();
    let names = ["old folder/Test/clip.bspinput", "old folder/Test/clip.json"];
    assert_eq!(shelf.place.objects(), names);
    assert!(!shelf.is_behind(), "recording what was sent is no change");
    shelf.send(&|_| false).unwrap();
    assert_eq!(shelf.place.sent_parts().len(), 2, "nothing goes twice");

    let entry = library::read_listed(&shelf.entry.video_path).unwrap();
    library::update_sidecar(&shelf.library, &entry, |sidecar| {
        sidecar.title = Some("Ace".to_owned());
    })
    .unwrap();
    assert!(shelf.is_behind());
    shelf.send(&|_| false).unwrap();
    assert_eq!(shelf.place.sent_parts().len(), 3, "the sidecar alone");
    let there = shelf.place.object(names[1]).unwrap();
    assert!(String::from_utf8(there).unwrap().contains("Ace") && !shelf.is_behind());
}

/// Where the place names objects, the new one is recorded before the old one goes; an old one that
/// is in use stays, and after a failure the old ones are still the copy's.
#[test]
fn a_replaced_object_goes_once_the_new_one_is_recorded() {
    let shelf = Shelf::new("ids", &[("jpg", "id-2"), ("json", "id-3")]);
    for id in ["id-2", "id-3"] {
        shelf.place.put_object(id, b"old");
    }
    shelf.write("jpg", b"picture");
    let refused = TargetError::new(Problem::Rejected, "no");
    shelf.place.fail_next(Call::Begin, 1, &refused);
    assert!(shelf.send(&|_| false).is_err());
    assert_eq!((shelf.copy().beside["jpg"].as_str(), shelf.place.deleted()), ("id-2", 0));

    shelf.send(&|object| object == "id-2").unwrap();
    let copy = shelf.copy();
    let label = "fake-root/Test/clip.id-1.";
    assert_eq!(copy.beside["jpg"], format!("{label}jpg"));
    assert_eq!(
        shelf.place.objects(),
        [format!("{label}jpg"), format!("{label}json"), "id-2".into()]
    );
}

/// The user deleted the copy while its files went: nothing is recorded again, and what was sent
/// goes too, by its own id or by its name.
#[test]
fn what_was_sent_for_a_copy_that_is_gone_goes_with_it() {
    for beside in [&[("json", "id-3")][..], &[]] {
        let shelf = Shelf::new("gone", beside);
        shelf.write("bspinput", b"track");
        let (was, copy) = (shelf.entry.sidecar.copies[0].clone(), shelf.copy());
        let mut now = copy.clone();
        let object = if beside.is_empty() { "old folder/Test/clip.bspinput" } else { "id-9" };
        shelf.place.put_object(object, b"track");
        now.sent.insert(INPUT.to_owned(), 5);
        if !beside.is_empty() {
            now.beside.insert(INPUT.to_owned(), object.to_owned());
        }
        let gone = CopyPatch::Remove { addon: shelf.addon.clone(), target: "main".to_owned() };
        library::patch_copy(&shelf.library, &shelf.entry.sidecar_path, shelf.entry.id, &gone)
            .unwrap();
        let renewed = now.clone().into_copy_of(shelf.addon.clone(), "Shelf");
        let renew = CopyPatch::Renew { was, now: renewed };
        let (path, id) = (&shelf.entry.sidecar_path, shelf.entry.id);
        assert!(!library::patch_copy(&shelf.library, path, id, &renew).unwrap());
        let seat = Row::new(Places::One).seat(Timing::Speed(1), false);
        let sender = Sender {
            library: &shelf.library,
            addon: &shelf.addon,
            target_id: &shelf.target,
            target: &shelf.place,
            clock: &shelf.clock,
            seat: &seat,
            checksum: false,
            stays_in_use: &|_| false,
        };
        delete_unowned(&sender, &shelf.entry.video_path, (&copy, &now));
        assert_eq!(shelf.place.objects(), Vec::<String>::new());
    }
}

/// Bringing back fills in what is missing and leaves what is here; a file the place does not have
/// fails nothing, a place that does not answer does. A deleted copy leaves nothing there.
#[test]
fn missing_files_come_back_and_a_deleted_copy_takes_all_of_them() {
    let shelf = Shelf::new("bring", &[]);
    let (copy, video) = (shelf.copy(), &shelf.entry.video_path);
    bring(&shelf.place, &copy, &shelf.entry).unwrap();
    assert!(!input::input_path(video).exists(), "the place has none");
    for extension in ["mp4", "jpg", "bspinput", "json", "bsplayout"] {
        let object = format!("old folder/Test/clip.{extension}");
        shelf.place.put_object(&object, extension.as_bytes());
    }
    shelf.write("jpg", b"own");
    let away = TargetError::new(Problem::Unreachable, "away");
    shelf.place.fail_next(Call::Stat, 1, &away);
    assert!(bring(&shelf.place, &copy, &shelf.entry).is_err());
    bring(&shelf.place, &copy, &shelf.entry).unwrap();
    assert_eq!(fs::read(input::input_path(video)).unwrap(), b"bspinput");
    assert_eq!(fs::read(video.with_extension("jpg")).unwrap(), b"own");

    // Another PC's upload took the video's place, and its files the others'.
    let there = shelf.place.objects();
    delete_copy(&shelf.place, shelf.entry.id, &copy).unwrap();
    assert_eq!(shelf.place.objects(), there, "not ours any more");

    let etag = shelf.place.stat(&RemoteRef::named(copy.object.clone())).unwrap().etag;
    let ours = CloudCopy { etag, ..copy };
    delete_copy(&shelf.place, shelf.entry.id, &ours).unwrap();
    assert_eq!(shelf.place.objects(), Vec::<String>::new());
}

/// A trim that left the clip without an input track takes the old one from the place, where the new
/// video took the old one's name; one that cannot go stays named, so it goes later. The same video
/// sent again takes nothing.
#[test]
fn an_input_track_of_the_video_before_goes() {
    let place = Arc::new(FakeTarget::new());
    let shelf = Shelf::new("trim", &[]);
    let object = "old folder/Test/clip.bspinput";
    place.put_object(object, b"track");
    let mut before = shelf.copy();
    before.sent.insert(INPUT.to_owned(), 5);
    let mut same = CloudCopy { sent: BTreeMap::new(), ..before.clone() };
    drop_old_input(&*place, (&shelf.entry, Some(&before)), &mut same);
    drop_old_input(&*place, (&shelf.entry, None), &mut same);
    assert_eq!(place.objects(), [object]);
    let mut trimmed = CloudCopy { file_modified: WallTime::from_unix_millis(9), ..same };
    place.fail_next(Call::Delete, 1, &TargetError::new(Problem::Unreachable, "away"));
    drop_old_input(&*place, (&shelf.entry, Some(&before)), &mut trimmed);
    assert!(trimmed.sent.contains_key(INPUT) && place.deleted() == 0);
    trimmed.sent.clear();
    drop_old_input(&*place, (&shelf.entry, Some(&before)), &mut trimmed);
    assert_eq!((place.deleted(), trimmed.sent.len()), (1, 0));
}

/// Regression: "Remove input data" left the track at the place, and it came back from there. It goes
/// from there with the job that sends the marked sidecar; until it went the copy names it, and
/// nothing brings it back. Where names are keys and where the place names its objects.
#[test]
fn a_removed_input_track_goes_from_the_place_and_never_comes_back() {
    for beside in [&[][..], &[("jpg", "id-2"), ("json", "id-3")]] {
        let shelf = Shelf::new("removed", beside);
        shelf.write("bspinput", b"track");
        shelf.send(&|_| false).unwrap();
        let object = shelf.copy().sibling(INPUT).unwrap();
        assert!(shelf.place.object(&object).is_some() && !shelf.is_behind());

        let entry = input::remove_input(&shelf.library, &shelf.entry).unwrap();
        assert!(shelf.is_behind());
        bring(&shelf.place, &shelf.copy(), &entry).unwrap();
        put(&shelf.entry, INPUT, b"track");
        let track = input::input_path(&entry.video_path);
        assert!(!track.exists(), "though it still lies there");

        // A key that may not delete: this clip waits, the uploads go on, and the mark is up.
        shelf.place.fail_next(Call::Delete, 1, &TargetError::new(Problem::KeysRefused, "no"));
        let refused = shelf.send(&|_| false).unwrap_err();
        assert!(matches!(refused, TransferError::Target(error) if error.is(Problem::Rejected)));
        let copy = shelf.copy();
        let sidecar = shelf.place.object(&copy.sibling(SIDECAR).unwrap()).unwrap();
        assert!(String::from_utf8(sidecar).unwrap().contains("input_removed"));
        assert_eq!(copy.sibling(INPUT).as_ref(), Some(&object));
        assert!(shelf.is_behind(), "it goes with the next job");

        shelf.send(&|_| false).unwrap();
        assert!(shelf.place.object(&object).is_none() && !shelf.copy().sent.contains_key(INPUT));
        assert!(!shelf.copy().beside.contains_key(INPUT) && !shelf.is_behind());
    }
}

/// The same on a network share, whose files the storage keeps through this module alone.
#[test]
fn a_removed_input_track_goes_from_a_share() {
    let shelf = Shelf::new("removed-share", &[]);
    let folder = shelf.dir.join("share");
    fs::create_dir_all(&folder).unwrap();
    let share = ShareTarget::new(&folder.to_string_lossy(), None).unwrap();
    shelf.write("bspinput", b"track");
    shelf.send_to(&share, &|_| false).unwrap();
    let there = input::input_path(&folder.join(VIDEO));
    assert_eq!(fs::read(&there).unwrap(), b"track");

    let entry = input::remove_input(&shelf.library, &shelf.entry).unwrap();
    bring(&share, &shelf.copy(), &entry).unwrap();
    assert!(!input::input_path(&entry.video_path).exists() && there.exists());
    shelf.send_to(&share, &|_| false).unwrap();
    assert!(!there.exists() && there.with_extension("json").exists() && !shelf.is_behind());
}

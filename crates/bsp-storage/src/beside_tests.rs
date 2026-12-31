use std::collections::BTreeMap;
use std::fs;
use std::os::windows::fs::OpenOptionsExt as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bsp_cloud::Objects;
use bsp_cloud::plan::{PlanInput, plan_of};
use bsp_cloud::settings::CloudSettings;
use bsp_cloud::target::fake::{Call, FakeTarget, marked};
use bsp_cloud::target::share::ShareTarget;
use bsp_cloud::transfer::Lanes;
use bsp_cloud::verify::{Crc64Nvme, Md5};
use bsp_cloud::wait::Timing;
use bsp_media::test_support::TempDir;
use bsp_model::time::{ManualClock, Timestamp};
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::{self, input};

use super::*;
use crate::uploads::jobs::{Places, Row};

const VIDEO: &str = "old folder/Test/clip.mp4";

/// A clip whose video is only at the place, in a folder of its own, and the place in memory.
struct Shelf {
    library: Arc<Catalogue>,
    entry: ClipEntry,
    place: FakeTarget,
    clock: ManualClock,
    addon: AddonId,
    target: TargetId,
    /// The last to go: the library has files open in it.
    dir: TempDir,
}

impl Shelf {
    /// `beside` are the objects of a place that names them itself; empty where names are keys.
    fn new(name: &str, beside: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        bsp_model::scratch::declare();
        let of_run = (std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = TempDir::new(&format!("shelf-{name}-{}", of_run.1));
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.path().to_owned());
        let library = Catalogue::of(&paths);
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
            objects: Objects::default(),
            size: entry.size,
            file_modified: entry.modified,
            etag: "e".to_owned(),
            crc64nvme: None,
            uploaded: WallTime::from_unix_millis(1),
            verified: true,
            left: Vec::new(),
        };
        let recorded = CopyPatch::Record(copy.into_copy_of(addon.clone(), "Shelf"));
        library::patch_copy(&library, &entry.sidecar_path, entry.id, &recorded).unwrap();
        fs::remove_file(&video).unwrap();
        let entry = library::read_listed(&video).unwrap();
        let clock = ManualClock::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1));
        let place = FakeTarget::new();
        if !beside.is_empty() {
            place.go_by_id();
        }
        Self { library, entry, place, clock, addon, target, dir }
    }

    /// Its video has a name that was given once.
    fn once(self) -> Self {
        self.record(|copy| copy.object = marked("Test/clip.mp4", 1));
        self
    }

    /// The place is a folder on a share.
    fn in_a_folder(self) -> Self {
        self.place.names_as_a_folder();
        self
    }

    fn write(&self, extension: &str, bytes: &[u8]) {
        fs::write(self.entry.video_path.with_extension(extension), bytes).unwrap();
    }

    fn copy(&self) -> CloudCopy {
        let entry = library::read_listed(&self.entry.video_path).unwrap();
        CloudCopy::on_addon(&entry.sidecar, "shelf", &self.target).unwrap()
    }

    /// The copy once the clip is called `stem`.
    fn copy_at(&self, stem: &str) -> CloudCopy {
        let video = self.entry.video_path.with_file_name(format!("{stem}.mp4"));
        let entry = library::read_listed(&video).unwrap();
        CloudCopy::on_addon(&entry.sidecar, "shelf", &self.target).unwrap()
    }

    fn is_behind(&self) -> bool {
        let away = [library::read_listed(&self.entry.video_path).unwrap()];
        let mut list = Behind::default();
        let now = WallTime::from_unix_millis(2);
        list.read((&[], &away), (&self.addon, &self.target), now, |_| false);
        !list.clips().is_empty()
    }

    /// Whether the plan sends the clip by itself, long after its video was written.
    fn is_due(&self) -> bool {
        let Ok(entry) = library::read_entry(&self.entry.video_path) else { return false };
        let now = WallTime::from_unix_millis(entry.modified.as_unix_millis() + 3_600_000);
        let input = PlanInput {
            entries: &[entry],
            settings: &CloudSettings::default(),
            target: &self.target,
            now,
            asked: &[],
            complete: &[],
            skipped: &[],
        };
        !plan_of(&input, self.addon.as_str()).due.is_empty()
    }

    /// Records the copy as `change` makes it.
    fn record(&self, change: impl FnOnce(&mut CloudCopy)) {
        let mut copy = self.copy();
        change(&mut copy);
        let recorded = CopyPatch::Record(copy.into_copy_of(self.addon.clone(), "Shelf"));
        let (path, id) = (&self.entry.sidecar_path, self.entry.id);
        library::patch_copy(&self.library, path, id, &recorded).unwrap();
    }

    fn send(&self, stays_in_use: &StaysInUse) -> Result<(), TransferError> {
        self.send_to(&self.place, stays_in_use)
    }

    fn send_to(&self, place: &dyn Target, stays_in_use: &StaysInUse) -> Result<(), TransferError> {
        let seat = Row::new(Places::One, Lanes::default()).seat(Timing::Speed(1), false);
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

/// A copy from before the input track went along gets it once, and a changed title after it;
/// recording either asks for nothing more.
#[test]
fn an_older_copy_is_completed_once_and_then_follows_each_change() {
    let shelf = Shelf::new("once", &[]).once();
    shelf.write("bspinput", b"track");
    assert!(shelf.is_behind());
    shelf.send(&|_| false).unwrap();
    let names = ["bspinput", "json"].map(|own| shelf.copy().sibling(own).unwrap());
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
    let there = shelf.place.object(&names[1]).unwrap();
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

/// The user deleted the copy while its files went: nothing is recorded again, and what was sent goes too
/// where that is surely what lies there: as the place's own object, under a name that was given once, or as the
/// very file on a share that tells its files apart.
#[test]
fn what_was_sent_for_a_copy_that_is_gone_goes_with_it() {
    let once = marked("Test/clip.mp4", 1);
    let ids = &[("json", "id-3")][..];
    for (video, beside, keeps_versions, goes) in [
        (VIDEO, ids, false, true),
        (&once, &[], false, true),
        (VIDEO, &[], true, true),
        (VIDEO, &[], false, false),
    ] {
        let mut shelf = Shelf::new("gone", beside);
        if keeps_versions {
            shelf.place.keep_versions();
        }
        if video == VIDEO && beside.is_empty() {
            shelf = shelf.in_a_folder();
        }
        if beside.is_empty() {
            shelf.record(|copy| video.clone_into(&mut copy.object));
        }
        shelf.write("bspinput", b"track");
        let (path, id) = (shelf.entry.sidecar_path.clone(), shelf.entry.id);
        let own = Arc::clone(&shelf.library);
        shelf.place.meanwhile(Call::Send, move |_| {
            let was = library::read_listed(&path.with_extension("mp4")).unwrap().sidecar.copies;
            let gone = CopyPatch::Remove { was: was[0].clone() };
            assert!(library::patch_copy(&own, &path, id, &gone).unwrap());
        });
        let _why = shelf.send(&|_| false);
        assert_eq!(shelf.place.objects().is_empty(), goes, "{:?}", shelf.place.objects());
    }
}

/// Regression: a sidecar that lay at the place already said what the clip's does, so it was only recorded. The
/// clip got another name before that and another clip its old one, so nothing could be recorded, and the
/// sidecar went as if it had just been sent. What was only found there stays, with its video and without.
#[test]
fn a_file_that_was_only_found_there_stays_when_it_cannot_be_recorded() {
    for has_video in [true, false] {
        let shelf = Shelf::new("found", &[]);
        shelf.place.keep_versions();
        if has_video {
            shelf.place.put_object(VIDEO, b"video");
        }
        let object = shelf.copy().sibling(SIDECAR).unwrap();
        let mut as_it_went = shelf.entry.sidecar.clone();
        as_it_went.copies.clear();
        shelf.place.put_object(&object, &serde_json::to_vec(&as_it_went).unwrap());
        shelf.write("bspinput", b"track");
        let (own, entry) = (Arc::clone(&shelf.library), shelf.entry.clone());
        shelf.place.meanwhile(Call::Read, move |_| {
            library::rename(&own, &entry, "clutch").unwrap();
            let theirs = bsp_model::clip::Sidecar { id: ClipId::from_u128(8), ..as_it_went };
            fs::write(&entry.sidecar_path, serde_json::to_vec(&theirs).unwrap()).unwrap();
        });
        shelf.send(&|_| false).unwrap_err();
        assert!(shelf.place.object(&object).is_some());
        assert_eq!(shelf.place.deleted(), 0, "nor does what went just now under a name of others");
    }
}

/// Regression: the clip got another name while its files went. Its copy could not be found under the old
/// one and counted as deleted, and with it went the sidecar that had lain there before and was only looked
/// at. What lies there stays, and the clip records it under its new name.
#[test]
fn what_was_sent_stays_when_its_clip_got_another_name_meanwhile() {
    let shelf = Shelf::new("renamed", &[]).in_a_folder();
    shelf.place.keep_versions();
    shelf.place.put_object(VIDEO, b"video");
    let object = shelf.copy().sibling(SIDECAR).unwrap();
    let sidecar = fs::read(&shelf.entry.sidecar_path).unwrap();
    shelf.place.put_object(&object, &sidecar);
    shelf.write("bspinput", b"track");
    let (own, entry) = (Arc::clone(&shelf.library), shelf.entry.clone());
    let renames = move |_: &FakeTarget| {
        library::rename(&own, &entry, "clutch").unwrap();
    };
    shelf.place.meanwhile(Call::Send, renames);
    shelf.send(&|_| false).unwrap_err();
    let (there, track) = (shelf.place.objects(), shelf.copy_at("clutch").sibling(INPUT).unwrap());
    assert_eq!(there, [track, object, VIDEO.to_owned()]);
}

/// A clip that rests after a failure rests for what failed. Regression: a title that was set after somebody
/// else's picture was found in the place of the clip's waited a day.
#[test]
fn a_clip_rests_until_something_else_of_it_is_to_go() {
    let shelf = Shelf::new("rests", &[]);
    let (now, until) = (WallTime::from_unix_millis(2), WallTime::from_unix_millis(1_000));
    let mut list = Behind::default();
    let read = |list: &mut Behind| {
        let away = [library::read_listed(&shelf.entry.video_path).unwrap()];
        list.read((&[], &away), (&shelf.addon, &shelf.target), now, |_| false);
        (list.clips().len(), list.resting())
    };
    let title = |title: &str| {
        let entry = library::read_listed(&shelf.entry.video_path).unwrap();
        library::update_sidecar(&shelf.library, &entry, |own| own.title = Some(title.to_owned()))
            .unwrap();
    };
    let clip = shelf.entry.id;
    assert_eq!(read(&mut list), (1, 0));
    list.goes(clip);
    list.rests(clip, until, "the first".into());
    assert_eq!((read(&mut list), read(&mut list)), ((0, 1), (0, 1)), "nothing else is to go");
    title("Ace");
    assert_eq!(read(&mut list), (1, 0));
    list.goes(clip);
    // While it is on its way the library is read once more.
    title("Clutch");
    assert_eq!(read(&mut list), (1, 0));
    list.rests(clip, until, "the second".into());
    assert_eq!(list.why().as_deref(), Some("the second"));
    assert_eq!(read(&mut list), (1, 0), "the later title never went");
}

/// Bringing back fills in what is missing and leaves what is here; a file the place does not have
/// fails nothing, a place that does not answer does.
#[test]
fn missing_files_come_back() {
    let shelf = Shelf::new("bring", &[]);
    let (copy, video) = (shelf.copy(), &shelf.entry.video_path);
    bring(&shelf.place, &copy, &shelf.entry).unwrap();
    assert!(!input::input_path(video).exists(), "the place has none");
    for extension in ["mp4", "jpg", "bspinput"] {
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
}

/// Regression: a track that is too long to be read counted as one the place does not have, and an empty file
/// or a folder in its place here as the clip's own. Then the copy went, and with it the only track.
#[test]
fn a_track_that_does_not_come_is_not_taken_for_one_that_is_here() {
    let shelf = Shelf::new("no-track", &[]);
    let (copy, track) = (shelf.copy(), input::input_path(&shelf.entry.video_path));
    let lacks =
        |place: &dyn Target| bring(place, &copy, &shelf.entry).unwrap().map(|why| why.source());
    shelf.place.put_object("old folder/Test/clip.bspinput", b"track");
    fs::write(&track, b"").unwrap();
    assert!(lacks(&shelf.place).is_some_and(|why| why.contains("input data")));
    assert_eq!(fs::read(&track).unwrap(), b"", "what is here stays");
    fs::remove_file(&track).unwrap();
    fs::create_dir(&track).unwrap();
    assert!(lacks(&shelf.place).is_some_and(|why| why.contains("input data")));
    fs::remove_dir(&track).unwrap();

    let folder = shelf.dir.join("share");
    let there = input::input_path(&folder.join(VIDEO));
    fs::create_dir_all(there.parent().unwrap()).unwrap();
    let share = ShareTarget::new(&folder.to_string_lossy(), None).unwrap();
    assert_eq!(lacks(&share), None, "it has none");
    fs::File::create(&there).unwrap().set_len(LARGEST + 1).unwrap();
    assert!(lacks(&share).is_some_and(|why| why.contains("larger than 256 MB")));
    assert_eq!(lacks(&shelf.place), None);
    assert_eq!(fs::read(&track).unwrap(), b"track");
}

/// A copy that came in the place of another one, whose objects could not go right after the upload:
/// they go with a job of their own, which sends nothing, and the copy names the old one no more. One
/// that was not verified keeps the old one, and nothing is behind by it.
#[test]
fn the_copy_another_came_in_the_place_of_goes_later() {
    let shelf = Shelf::new("left", &[]);
    shelf.write("bspinput", b"track");
    shelf.send(&|_| false).unwrap();
    let there = shelf.place.put_object(VIDEO, b"video").stat;
    let sent = shelf.place.objects();
    let put = |object: &str| shelf.place.put_object(object, b"old");
    let once = marked("Test/clip.mp4", 1);
    let (video, track) = (put(&once), put(&once.replace("mp4", "bspinput")));
    let name = |is_verified: bool| {
        let mut before = CloudCopy { object: video.object.clone(), ..shelf.copy() };
        (before.size, before.etag) = (video.stat.size, video.stat.etag.clone());
        before.crc64nvme = video.stat.crc64nvme;
        before.objects.beside = BTreeMap::from([(INPUT.to_owned(), track.clone())]);
        before.left.clear();
        let (etag, crc64nvme) = (there.etag.clone(), there.crc64nvme);
        let left = vec![before];
        let now = CloudCopy { verified: is_verified, etag, crc64nvme, left, ..shelf.copy() };
        let recorded = CopyPatch::Record(now.into_copy_of(shelf.addon.clone(), "Shelf"));
        library::patch_copy(&shelf.library, &shelf.entry.sidecar_path, shelf.entry.id, &recorded)
            .unwrap();
    };
    shelf.write("mp4", b"video");
    name(false);
    assert!(!shelf.is_behind());
    shelf.send(&|_| false).unwrap();
    assert_eq!((shelf.place.deleted(), shelf.copy().left.len()), (0, 1), "it may be all there is");

    name(true);
    fs::remove_file(&shelf.entry.video_path).unwrap();
    assert!(shelf.is_behind());
    let parts = shelf.place.sent_parts().len();
    shelf.place.fail_next(Call::Delete, 1, &TargetError::new(Problem::KeysRefused, "no"));
    let refused = shelf.send(&|_| false).unwrap_err();
    assert!(matches!(refused, TransferError::Target(error) if error.is(Problem::Rejected)));
    assert!(shelf.is_behind(), "it is tried again");
    shelf.send(&|_| false).unwrap();
    assert_eq!((shelf.place.objects(), shelf.copy().left.len()), (sent, 0));
    assert!(!shelf.is_behind() && shelf.place.sent_parts().len() == parts, "nothing was sent");
}

/// Regression: a copy that came in the place of another one and is lost at the place stayed the clip's
/// checked copy, so its video never went up again; then the clip got the one before back, and where that was of
/// the same video it did not either. The copy is noted as gone, and the next plan sends the video. Without the
/// video here, or while nobody can say whether the new one is there, nothing changes; and nothing is said of a
/// copy that somebody else changed meanwhile.
#[test]
fn a_new_copy_that_is_lost_goes_up_once_more() {
    #[derive(PartialEq)]
    enum Case {
        Lost,
        Away,
        NoAnswer,
        Changed,
    }
    for case in [Case::Lost, Case::Away, Case::NoAnswer, Case::Changed] {
        let shelf = Shelf::new("lost", &[]).once();
        let old = shelf.place.put_object(&marked("Test/clip.mp4", 2), b"video");
        let before = CloudCopy { object: old.object, etag: old.stat.etag, ..shelf.copy() };
        if case != Case::Away {
            shelf.write("mp4", b"video");
        }
        let modified = library::read_listed(&shelf.entry.video_path).unwrap().modified;
        shelf.record(|copy| {
            copy.file_modified = modified;
            copy.left =
                vec![CloudCopy { file_modified: modified, verified: false, ..before.clone() }];
        });
        let now = shelf.copy();
        if case == Case::NoAnswer {
            // The look before the old one goes, and the one that asks whether the new one is lost.
            shelf.place.fail_next(Call::Stat, 2, &TargetError::new(Problem::Unreachable, "away"));
        }
        if case == Case::Changed {
            let (entry, copy) = (shelf.entry.clone(), now.clone());
            let (own, label) = (Arc::clone(&shelf.library), (shelf.addon.clone(), "Shelf"));
            // The look that finds it gone, and the one that asks whether it is lost.
            shelf.place.meanwhile(Call::Stat, move |place| {
                place.meanwhile(Call::Stat, move |_| {
                    let copy = CloudCopy { object: "newer.mp4".to_owned(), ..copy };
                    let patch = CopyPatch::Record(copy.into_copy_of(label.0, label.1));
                    library::patch_copy(&own, &entry.sidecar_path, entry.id, &patch).unwrap();
                });
            });
        }
        let said = shelf.send(&|_| false);
        assert_eq!(said.is_ok(), case == Case::Changed);
        let copy = shelf.copy();
        match case {
            Case::Lost => assert_eq!(copy, now.lost()),
            Case::Changed => assert_eq!((copy.object.as_str(), copy.verified), ("newer.mp4", true)),
            // What changed beside the video went all the same.
            Case::Away | Case::NoAnswer => {
                assert_eq!((copy.video(), copy.left, copy.verified), (now.video(), now.left, true));
            }
        }
        assert_eq!(shelf.is_due(), case == Case::Lost);
        assert_eq!(shelf.place.deleted(), 0);
    }
}

/// Regression: "Remove input data" left the track at the place, and it came back from there. It goes
/// from there with the job that sends the marked sidecar; until it went the copy names it, and
/// nothing brings it back. Where names are keys and where the place names its objects.
#[test]
fn a_removed_input_track_goes_from_the_place_and_never_comes_back() {
    for beside in [&[][..], &[("jpg", "id-2"), ("json", "id-3")]] {
        let mut shelf = Shelf::new("removed", beside);
        if beside.is_empty() {
            shelf = shelf.once();
        }
        shelf.write("bspinput", b"track");
        shelf.send(&|_| false).unwrap();
        let object = shelf.copy().sibling(INPUT).unwrap();
        assert!(shelf.place.object(&object).is_some() && !shelf.is_behind());

        let entry = input::remove_input(&shelf.library, &shelf.entry).unwrap();
        assert!(shelf.is_behind());
        bring(&shelf.place, &shelf.copy(), &entry).unwrap();
        put(&shelf.entry, INPUT, b"track").unwrap();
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

/// Regression: a file that went again to a share with the same bytes, because somebody had deleted it there,
/// was deleted right after as the one it took the place of.
#[test]
fn a_file_that_a_share_lost_goes_again_and_stays() {
    let shelf = Shelf::new("again-share", &[]);
    let folder = shelf.dir.join("share");
    fs::create_dir_all(&folder).unwrap();
    let share = ShareTarget::new(&folder.to_string_lossy(), None).unwrap();
    for extension in [PICTURE, INPUT] {
        shelf.write(extension, extension.as_bytes());
    }
    shelf.send_to(&share, &|_| false).unwrap();
    let before = shelf.copy();
    for extension in [PICTURE, INPUT] {
        let there = folder.join(VIDEO).with_extension(extension);
        fs::remove_file(&there).unwrap();
        shelf.record(|copy| {
            copy.sent.remove(extension);
        });
        shelf.send_to(&share, &|_| false).unwrap();
        assert_eq!(fs::read(&there).unwrap(), extension.as_bytes());
        assert_ne!(shelf.copy().stored(extension), before.stored(extension), "it is another file");
    }
}

/// Regression: another program's track in the place of the clip's was told from it once, and the record that
/// said so went. With the next title the sidecar beside it was enough to delete the track. The record stays:
/// the user hears of it once, no later job touches the track, and neither does the delete of the copy.
#[test]
fn a_foreign_input_track_outlives_every_later_job() {
    let shelf = Shelf::new("foreign-track", &[]).in_a_folder();
    shelf.write("bspinput", b"track");
    shelf.send(&|_| false).unwrap();
    let object = shelf.copy().sibling(INPUT).unwrap();
    shelf.place.put_object(&object, b"another program's");
    let entry = input::remove_input(&shelf.library, &shelf.entry).unwrap();
    let said = shelf.send(&|_| false).unwrap_err();
    assert!(matches!(said, TransferError::Target(error) if error.is(Problem::Rejected)));
    assert!(!shelf.is_behind(), "nothing is to be done about it");
    assert!(shelf.copy().stored(INPUT).is_some(), "and the record says why");

    library::update_sidecar(&shelf.library, &entry, |sidecar| {
        sidecar.title = Some("Ace".to_owned());
    })
    .unwrap();
    assert!(shelf.is_behind());
    shelf.send(&|_| false).unwrap();
    let copy = CloudCopy { etag: "gone".to_owned(), ..shelf.copy() };
    let came_to = crate::deletes::delete_copy(&shelf.place, shelf.entry.id, &copy).unwrap();
    assert_eq!(came_to, crate::deletes::Deleted::Video(None));
    assert_eq!(shelf.place.objects(), std::slice::from_ref(&object), "the rest went");
    assert_eq!(shelf.place.object(&object).unwrap(), b"another program's");
}

/// Regression: another program's picture in the place of the clip's was tried again each day, first of all,
/// and no title after it ever reached the place. The user hears of it once; what else changes goes, and the
/// picture is tried again when the clip gets another one.
#[test]
fn a_foreign_picture_is_said_once_and_holds_up_nothing() {
    let shelf = Shelf::new("foreign-picture", &[]).in_a_folder();
    shelf.write("jpg", b"picture");
    shelf.send(&|_| false).unwrap();
    let object = shelf.copy().sibling(PICTURE).unwrap();
    shelf.place.put_object(&object, b"another program's");
    let title = |title: &str| {
        let entry = library::read_listed(&shelf.entry.video_path).unwrap();
        library::update_sidecar(&shelf.library, &entry, |own| own.title = Some(title.to_owned()))
            .unwrap();
        assert!(shelf.is_behind());
    };
    let there = || {
        let sidecar = shelf.place.object(&shelf.copy().sibling(SIDECAR).unwrap()).unwrap();
        String::from_utf8(sidecar).unwrap()
    };
    for (picture, name) in [(&b"another one"[..], "Ace"), (b"and one more", "Clutch")] {
        shelf.write("jpg", picture);
        title(name);
        let said = shelf.send(&|_| false).unwrap_err();
        assert!(matches!(said, TransferError::Target(error) if error.is(Problem::Taken)));
        assert!(there().contains(name) && !shelf.is_behind(), "{name}");
    }
    title("Triple");
    shelf.send(&|_| false).unwrap();
    assert!(there().contains("Triple"));
    assert_eq!(shelf.place.object(&object).unwrap(), b"another program's");
}

/// Regression: a copy that 0.7.3 made on a share is recorded with the MD5s of its video, and nothing beside
/// it is recorded. The video there was asked for without that record, answered with another kind of sum and
/// was taken for somebody else's: the sidecar never went, and each try read the whole video again. While
/// nothing changed here the sidecar alone is looked at and recorded, and a changed one is held against
/// the video's own record, once. The next look at the library asks for nothing.
#[test]
fn an_intact_copy_of_0_7_3_on_a_share_is_completed_once() {
    let shelf = Shelf::new("share-0-7-3", &[]);
    let folder = shelf.dir.join("share");
    let there = folder.join(VIDEO);
    fs::create_dir_all(there.parent().unwrap()).unwrap();
    fs::write(&there, b"video").unwrap();
    let as_it_went = bsp_model::clip::Sidecar { copies: Vec::new(), ..shelf.entry.sidecar.clone() };
    fs::write(there.with_extension("json"), serde_json::to_vec(&as_it_went).unwrap()).unwrap();
    let share = ShareTarget::new(&folder.to_string_lossy(), None).unwrap();
    let (etag, crc) = (Md5::of(b"video").to_string(), Crc64Nvme::of(b"video"));
    let copy = CloudCopy { etag, crc64nvme: Some(crc), ..shelf.copy() };
    let recorded = CopyPatch::Record(copy.into_copy_of(shelf.addon.clone(), "Shelf"));
    library::patch_copy(&shelf.library, &shelf.entry.sidecar_path, shelf.entry.id, &recorded)
        .unwrap();
    let entry = library::read_listed(&shelf.entry.video_path).unwrap();
    let was = shelf.copy();

    assert!(shelf.is_behind());
    // Nobody could read the video now.
    let open = fs::File::options().read(true).share_mode(0).open(&there).unwrap();
    shelf.send_to(&share, &|_| false).unwrap();
    drop(open);
    let own = fs::read(there.with_extension("json")).unwrap();
    assert!(own == serde_json::to_vec(&as_it_went).unwrap() && !shelf.is_behind());
    assert!(shelf.copy().stored(SIDECAR).is_some(), "recorded from now on");

    let recorded = CopyPatch::Record(was.into_copy_of(shelf.addon.clone(), "Shelf"));
    library::patch_copy(&shelf.library, &shelf.entry.sidecar_path, shelf.entry.id, &recorded)
        .unwrap();
    library::update_sidecar(&shelf.library, &entry, |sidecar| {
        sidecar.title = Some("Ace".to_owned());
    })
    .unwrap();
    assert!(shelf.is_behind());
    shelf.send_to(&share, &|_| false).unwrap();
    let sidecar = fs::read_to_string(there.with_extension("json")).unwrap();
    assert!(sidecar.contains("Ace") && !shelf.is_behind());
    assert!(shelf.copy().stored(SIDECAR).is_some(), "recorded from now on");

    // Another cut in its place is somebody else's, and so is the sidecar beside it.
    let mut copy = shelf.copy();
    (copy.objects, copy.sent) = (Objects::default(), BTreeMap::new());
    let recorded = CopyPatch::Record(copy.into_copy_of(shelf.addon.clone(), "Shelf"));
    library::patch_copy(&shelf.library, &shelf.entry.sidecar_path, shelf.entry.id, &recorded)
        .unwrap();
    library::update_sidecar(&shelf.library, &entry, |sidecar| {
        sidecar.title = Some("Clutch".to_owned());
    })
    .unwrap();
    fs::write(&there, b"other").unwrap();
    assert!(shelf.send_to(&share, &|_| false).is_err());
    assert_eq!(fs::read_to_string(there.with_extension("json")).unwrap(), sidecar);
}

//! Deleting a copy at a place where another PC, or anybody with the folder, writes too: before the
//! delete, and in the middle of it.

use std::collections::BTreeMap;

use bsp_cloud::target::RemoteRef;
use bsp_cloud::target::fake::{Call, FakeTarget};
use bsp_cloud::target::share::ShareTarget;
use bsp_cloud::{Objects, TargetId};
use bsp_model::time::WallTime;

use super::*;

const CLIP: ClipId = ClipId::from_u128(7);
const VIDEO: &str = "clips/Test/clip.mp4";
const BESIDE: [&str; 4] = [PICTURE, INPUT, LAYOUT_EXTENSION, SIDECAR];

/// A sidecar of the clip `id` with a title.
fn sidecar(id: u32, title: &str) -> Vec<u8> {
    format!(
        r#"{{"version":7,"id":"{id}","game":"test","game_name":"Test","kind":"auto","created":1,
        "duration":10,"title":"{title}","video":{{"codec":"av1","width":1,"height":1,
        "frame_rate":{{"num":60,"den":1}},"bitrate":1}}}}"#
    )
    .into_bytes()
}

fn beside(extension: &str) -> String {
    VIDEO.replace("mp4", extension)
}

/// One PC sends the clip: a video, what lies beside it, and a sidecar that names the clip `id`.
/// What its copy records.
fn send(place: &FakeTarget, (id, video): (u32, &[u8]), files: &[&str]) -> CloudCopy {
    let own = place.put_object(VIDEO, video);
    let mut objects = Objects { version: own.stat.version.clone(), beside: BTreeMap::new() };
    for extension in files {
        let bytes = match *extension {
            SIDECAR => sidecar(id, "sent"),
            other => [other.as_bytes(), video].concat(),
        };
        let stored = place.put_object(&beside(extension), &bytes);
        objects.beside.insert((*extension).to_owned(), stored);
    }
    CloudCopy {
        target: TargetId::new("main").unwrap(),
        object: VIDEO.to_owned(),
        beside: BTreeMap::new(),
        sent: BTreeMap::new(),
        objects,
        size: own.stat.size,
        file_modified: WallTime::from_unix_millis(1),
        etag: own.stat.etag,
        crc64nvme: own.stat.crc64nvme,
        uploaded: WallTime::from_unix_millis(1),
        verified: true,
        left: Vec::new(),
    }
}

/// The same copy as a build before this one recorded it.
fn of_before(copy: &CloudCopy) -> CloudCopy {
    CloudCopy { objects: Objects::default(), ..copy.clone() }
}

/// Regression: what lay beside the video went by its name before anybody looked, and the video by
/// whatever tag was there. Another PC's upload under the same name stays whole, whenever it came: also
/// between the look and the delete.
#[test]
fn another_pcs_upload_under_the_name_stays_whole() {
    for keeps_versions in [false, true] {
        let place = FakeTarget::new();
        if keeps_versions {
            place.keep_versions();
        }
        let own = send(&place, (7, b"one"), &BESIDE);
        place.meanwhile(Call::Delete, |place| {
            send(place, (7, b"two"), &BESIDE);
        });
        let came_to = delete_copy(&place, CLIP, &own).unwrap();
        // With versions both are there, and each PC has its own.
        let expected = if keeps_versions { Deleted::Whole } else { Deleted::Replaced };
        assert_eq!(came_to, expected);
        assert_eq!(place.object(VIDEO).unwrap(), b"two");
        assert_eq!(place.object(&beside(PICTURE)).unwrap(), b"jpgtwo");
        assert_eq!(place.object(&beside(INPUT)).unwrap(), b"bspinputtwo");
        assert_eq!(place.object(&beside(SIDECAR)).unwrap(), sidecar(7, "sent"));
        assert_eq!(place.objects().len(), 5);
        assert_eq!(place.versions_of(VIDEO), 1, "ours is gone, theirs is there");
    }
}

/// The same for each file beside the video alone, replaced once the video was gone: another clip's
/// stays with its sidecar, and the user hears that something did.
#[test]
fn a_file_replaced_once_the_video_was_gone_stays() {
    for theirs in [PICTURE, INPUT, SIDECAR] {
        let place = FakeTarget::new();
        let own = send(&place, (7, b"one"), &BESIDE);
        // The video's delete is the first, the picture's the second.
        place.meanwhile(Call::Delete, move |place| {
            place.meanwhile(Call::Delete, move |place| {
                place.put_object(&beside(theirs), &sidecar(8, "theirs"));
                place.put_object(&beside(SIDECAR), &sidecar(8, "theirs"));
            });
        });
        assert_eq!(delete_copy(&place, CLIP, &own), Ok(Deleted::Video(None)), "{theirs}");
        assert_eq!(place.object(&beside(theirs)).unwrap(), sidecar(8, "theirs"));
        assert_eq!(place.object(&beside(SIDECAR)).unwrap(), sidecar(8, "theirs"));
        assert!(place.object(VIDEO).is_none());
    }
}

/// A copy of an earlier build has no record of what lies beside its video. The sidecar there says
/// whose it is: this clip's goes, another clip's and what no sidecar names stay.
#[test]
fn an_old_copy_leaves_what_nobody_can_tell() {
    let place = FakeTarget::new();
    let own = of_before(&send(&place, (7, b"one"), &BESIDE));
    assert_eq!(delete_copy(&place, CLIP, &own), Ok(Deleted::Whole));
    assert_eq!(place.objects(), [""; 0]);

    let own = of_before(&send(&place, (8, b"one"), &BESIDE));
    assert_eq!(delete_copy(&place, CLIP, &own), Ok(Deleted::Video(None)));
    assert_eq!(place.objects().len(), 4, "another clip's");

    let place = FakeTarget::new();
    let own = of_before(&send(&place, (7, b"one"), &[PICTURE]));
    assert_eq!(delete_copy(&place, CLIP, &own), Ok(Deleted::Video(None)));
    assert_eq!(place.objects(), [beside(PICTURE)], "no sidecar names it");
}

/// Another PC with the same clip gave it a title and sent its sidecar since. With the video gone it
/// names a clip that is not there: it goes too, and where versions are kept so does what an earlier
/// build of this PC left behind it.
#[test]
fn the_clips_newer_sidecar_goes_with_its_video() {
    let place = FakeTarget::new();
    let own = send(&place, (7, b"one"), &BESIDE);
    place.put_object(&beside(SIDECAR), &sidecar(7, "theirs"));
    assert_eq!(delete_copy(&place, CLIP, &own), Ok(Deleted::Whole));
    assert_eq!(place.objects(), [""; 0]);

    place.keep_versions();
    let own = send(&place, (7, b"one"), &BESIDE);
    for title in ["second", "third"] {
        place.put_object(&beside(SIDECAR), &sidecar(7, title));
    }
    assert_eq!(delete_copy(&place, CLIP, &of_before(&own)), Ok(Deleted::Whole));
    assert_eq!(place.objects(), [""; 0]);
}

/// A place that stops answering once the video is gone, twice: the rest is named, and another delete
/// takes it. Before the video is gone nothing is.
#[test]
fn what_the_place_did_not_delete_goes_with_the_next_try() {
    let place = FakeTarget::new();
    let own = send(&place, (7, b"one"), &BESIDE);
    let away = TargetError::new(Problem::Unreachable, "no answer");
    place.fail_next(Call::Delete, 1, &away);
    assert_eq!(delete_copy(&place, CLIP, &own), Err(away.clone()));
    assert_eq!(place.objects().len(), 5);
    place.meanwhile(Call::Delete, move |place| {
        place.meanwhile(Call::Delete, move |place| place.fail_next(Call::Delete, 2, &away));
    });
    let came_to = delete_copy(&place, CLIP, &own).unwrap();
    assert_eq!(came_to, Deleted::Video(Some("no answer".into())));
    assert_eq!(place.objects().len(), 4);
    assert_eq!(delete_copy(&place, CLIP, &own), Ok(Deleted::Whole));
    assert_eq!(place.objects(), [""; 0]);
}

/// Regression: in a folder the id in the sidecar was all that was asked. A newer cut of the same clip
/// stays though its sidecar names the clip, and a video without a sidecar is somebody else's.
#[test]
fn a_folder_gives_up_the_recorded_files_alone() {
    let dir = bsp_media::test_support::TempDir::new("deletes-folder");
    let folder = dir.join("clips").join("Test");
    std::fs::create_dir_all(&folder).unwrap();
    let share = ShareTarget::new(&dir.path().to_string_lossy(), None).unwrap();
    let write = |extension: &str, bytes: &[u8]| {
        std::fs::write(folder.join(format!("clip.{extension}")), bytes).unwrap();
        let object = beside(extension);
        let stat = share.stat(&RemoteRef::named(object.clone())).unwrap();
        Recorded { object, stat }
    };
    let own = write("mp4", b"one");
    let mut copy = of_before(&send(&FakeTarget::new(), (7, b"one"), &[]));
    (copy.etag, copy.crc64nvme) = (own.stat.etag, own.stat.crc64nvme);
    copy.objects.version = own.stat.version;
    let refused = delete_copy(&share, CLIP, &copy).unwrap_err();
    assert_eq!(refused.problem, Problem::Rejected, "no sidecar names it");

    copy.objects.beside.insert(SIDECAR.to_owned(), write(SIDECAR, &sidecar(7, "sent")));
    write("mp4", b"two");
    assert_eq!(delete_copy(&share, CLIP, &copy), Ok(Deleted::Replaced));
    assert!(folder.join("clip.mp4").exists() && folder.join("clip.json").exists());

    write("mp4", b"one");
    assert_eq!(delete_copy(&share, CLIP, &copy), Ok(Deleted::Whole), "the recorded bytes");
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
}

/// Two copies of one clip, the second under a name of its own. What the second one came in the place
/// of goes by its record once and leaves the second alone; what the place would not delete stays named
/// and goes later; a file of somebody else under the old name stays, and that is said once.
#[test]
fn the_copy_before_goes_by_its_own_record() {
    let away = TargetError::new(Problem::Unreachable, "no answer");
    let place = FakeTarget::new();
    let before = send(&place, (7, b"one"), &BESIDE);
    let video = place.put_object("clips/Test/clip (2).mp4", b"two");
    let sent = place.put_object("clips/Test/clip (2).json", &sidecar(7, "second"));
    let mut now =
        CloudCopy { object: video.object.clone(), etag: video.stat.etag, ..before.clone() };
    now.objects.beside = BTreeMap::from([(SIDECAR.to_owned(), sent)]);
    now.crc64nvme = video.stat.crc64nvme;
    now = now.in_place_of(Some(before.clone()));

    place.fail_next(Call::Delete, 1, &away);
    assert_eq!(delete_left(&place, CLIP, &mut now), Err(away));
    assert_eq!((now.left.len(), place.objects().len()), (1, 7));
    assert_eq!(delete_left(&place, CLIP, &mut now), Ok(()));
    let second = ["clips/Test/clip (2).json", "clips/Test/clip (2).mp4"];
    assert_eq!((now.left.len(), place.objects()), (0, second.map(String::from).to_vec()));

    // Somebody else has the old name by now.
    now.left = vec![before.clone()];
    place.put_object(VIDEO, b"theirs");
    let said = delete_left(&place, CLIP, &mut now).unwrap_err();
    assert_eq!((said.problem, now.left.len()), (Problem::Rejected, 0));
    assert_eq!(place.object(VIDEO).unwrap(), b"theirs");
    assert_eq!(delete_left(&place, CLIP, &mut now), Ok(()), "said once");

    // The name was free again when the new one was sent: what lies there is the new one.
    now.left = vec![CloudCopy { object: now.object.clone(), ..before }];
    assert_eq!(delete_left(&place, CLIP, &mut now), Ok(()));
    assert_eq!((now.left.len(), place.objects().len()), (0, 3));
}

/// The user deletes a copy whose objects before it are still there: they go with it, and while the
/// place does not answer for them the copy stays whole.
#[test]
fn a_copy_takes_what_it_came_in_the_place_of_along() {
    let away = TargetError::new(Problem::Unreachable, "no answer");
    let place = FakeTarget::new();
    let before = send(&place, (7, b"one"), &BESIDE);
    let video = place.put_object("clips/Test/clip (2).mp4", b"two");
    let mut now =
        CloudCopy { object: video.object.clone(), etag: video.stat.etag, ..before.clone() };
    (now.objects.beside, now.crc64nvme) = (BTreeMap::new(), video.stat.crc64nvme);
    now = now.in_place_of(Some(before));
    place.fail_next(Call::Delete, 1, &away);
    assert_eq!(delete_copy(&place, CLIP, &now), Err(away));
    assert!(place.object(&now.object).is_some());
    assert_eq!(delete_copy(&place, CLIP, &now), Ok(Deleted::Whole));
    assert_eq!(place.objects(), [""; 0]);
}

/// The copy `before` and the one that came in its place under a name of its own.
fn sent_again(place: &FakeTarget) -> CloudCopy {
    let before = send(place, (7, b"one"), &BESIDE);
    let video = place.put_object("clips/Test/clip (2).mp4", b"two");
    let mut now =
        CloudCopy { object: video.object.clone(), etag: video.stat.etag, ..before.clone() };
    (now.objects.beside, now.crc64nvme) = (BTreeMap::new(), video.stat.crc64nvme);
    now.objects.version = video.stat.version;
    now.in_place_of(Some(before))
}

/// Regression: the storage was set back to a day when the new copy was not there yet, or lost it
/// otherwise. The old one was deleted all the same, on the word of the record alone, and nothing of the
/// clip was left. Whatever the place says but that the new one is there, the old one stays, and so does
/// its record.
#[test]
fn the_copy_before_stays_until_the_place_says_that_the_new_one_is_there() {
    for keeps_versions in [false, true] {
        let place = FakeTarget::new();
        if keeps_versions {
            place.keep_versions();
        }
        let mut now = sent_again(&place);
        let (whole, own) = (now.clone(), now.video());
        let all = place.objects();

        let away = TargetError::new(Problem::Unreachable, "no answer");
        place.fail_next(Call::Stat, 1, &away);
        assert_eq!(delete_left(&place, CLIP, &mut now), Err(away));
        assert_eq!((&now, place.objects()), (&whole, all.clone()), "no answer");

        place.delete(&own).unwrap();
        let said = delete_left(&place, CLIP, &mut now).unwrap_err();
        assert_eq!((said.problem, &now), (Problem::Rejected, &whole), "it is gone");
        assert_eq!(place.objects().len(), all.len() - 1);

        place.put_object(&now.object, b"another clip");
        assert!(delete_left(&place, CLIP, &mut now).is_err());
        assert_eq!((&now, place.objects()), (&whole, all), "another one has its name");
        assert_eq!(place.object(VIDEO).unwrap(), b"one");

        // The user deletes the clip there: that is another word.
        assert_eq!(
            delete_copy(&place, CLIP, &now),
            Ok(if keeps_versions { Deleted::Whole } else { Deleted::Replaced })
        );
        assert_eq!(place.objects(), [now.object.clone()]);
    }
}

/// Regression: somebody put a picture of their own in the place of the clip's, and the sidecar beside
/// it still named the clip: it went as the clip's with the copy that was replaced. The same for the
/// input track and the layout, and for a clip the user deletes there.
#[test]
fn a_file_that_is_not_the_recorded_one_stays_though_the_sidecar_names_the_clip() {
    for theirs in [PICTURE, INPUT, LAYOUT_EXTENSION] {
        for is_by_hand in [false, true] {
            let place = FakeTarget::new();
            let mut now = sent_again(&place);
            place.put_object(&beside(theirs), b"another program's");
            if is_by_hand {
                assert_eq!(delete_copy(&place, CLIP, &now), Ok(Deleted::Video(None)));
            } else {
                let said = delete_left(&place, CLIP, &mut now).unwrap_err();
                assert_eq!((said.problem, now.left.len()), (Problem::Rejected, 0), "said once");
            }
            assert_eq!(place.object(&beside(theirs)).unwrap(), b"another program's", "{theirs}");
            let left = if is_by_hand { 1 } else { 2 };
            assert_eq!(place.objects().len(), left, "{theirs}: the rest went");
        }
    }
}

/// A clip's files in a folder on a share, sent by one PC, and what its copy records.
fn send_to(share: &ShareTarget, name: &str, video: &[u8]) -> CloudCopy {
    let file = share.root().join("clips").join("Test").join(name);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let write = |extension: &str, bytes: &[u8]| {
        std::fs::write(file.with_extension(extension), bytes).unwrap();
        let object = format!("clips/Test/{name}").replace("mp4", extension);
        let stat = share.stat(&RemoteRef::named(object.clone())).unwrap();
        Recorded { object, stat }
    };
    let own = write("mp4", video);
    let beside = BTreeMap::from([(SIDECAR.to_owned(), write(SIDECAR, &sidecar(7, "sent")))]);
    let objects = Objects { version: own.stat.version, beside };
    let copy = of_before(&send(&FakeTarget::new(), (7, video), &[]));
    let (etag, crc64nvme) = (own.stat.etag, own.stat.crc64nvme);
    CloudCopy { object: own.object, objects, etag, crc64nvme, ..copy }
}

fn names_in(share: &ShareTarget) -> Vec<String> {
    let read = std::fs::read_dir(share.root().join("clips").join("Test")).unwrap();
    let mut names: Vec<String> =
        read.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

/// Regression: the files of `Ace.mp4` went from the share by another hand, the user named the clip
/// `ace` and it was sent again, the same bytes. In a folder both names are one file: the record of the
/// old one read as another copy, its bytes and its clip were right, and the new copy was deleted.
#[test]
fn a_name_in_other_letters_is_the_same_file_on_a_share() {
    let dir = bsp_media::test_support::TempDir::new("deletes-letters");
    let share = ShareTarget::new(&dir.path().to_string_lossy(), None).unwrap();
    let before = send_to(&share, "Ace.mp4", b"one");
    std::fs::remove_dir_all(dir.join("clips")).unwrap();
    let mut now = send_to(&share, "ace.mp4", b"one").in_place_of(Some(before));
    assert_eq!(delete_left(&share, CLIP, &mut now), Ok(()));
    assert_eq!((now.left.len(), names_in(&share)), (0, vec!["ace.json".into(), "ace.mp4".into()]));
}

/// Regression: every folder on a share has one id, so with another folder, a backup of the one before for
/// one, what was only due to go went from there. What was recorded before the folder was this one stays,
/// with what a clip that is sent there again comes in the place of; what was recorded since goes.
#[test]
fn nothing_that_is_due_goes_from_a_folder_the_user_picked_since() {
    let dir = bsp_media::test_support::TempDir::new("deletes-moved");
    let share = ShareTarget::new(&dir.path().to_string_lossy(), None).unwrap();
    let at = |millis| Some(WallTime::from_unix_millis(millis));
    let before = send_to(&share, "clip.mp4", b"one");
    let there = ["clip (2).json", "clip (2).mp4", "clip.json", "clip.mp4"].map(String::from);
    let share = share.there_since(at(2));
    // Both were sent before; and only the old one was.
    for uploaded in [1, 3] {
        let mut now = send_to(&share, "clip (2).mp4", b"two").in_place_of(Some(before.clone()));
        now.uploaded = WallTime::from_unix_millis(uploaded);
        let said = delete_left(&share, CLIP, &mut now).unwrap_err();
        assert_eq!((said.problem, now.left.len()), (Problem::Rejected, 0), "said once");
        assert_eq!(names_in(&share), there);
    }
    let mut now = send_to(&share, "clip (2).mp4", b"two");
    now.left = vec![before.clone()];
    assert_eq!(delete_copy(&share, CLIP, &now), Ok(Deleted::Video(None)), "by hand");
    assert_eq!(names_in(&share), there[2..]);

    let share = share.there_since(at(1));
    let mut now = send_to(&share, "clip (2).mp4", b"two").in_place_of(Some(before));
    assert_eq!(delete_left(&share, CLIP, &mut now), Ok(()));
    assert_eq!(names_in(&share), there[..2]);
}

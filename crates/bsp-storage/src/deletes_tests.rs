//! Deleting a copy at a place where another PC, or anybody with the folder, writes too: before the
//! delete, and in the middle of it.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};

use bsp_cloud::target::fake::{Call, FakeTarget, marked};
use bsp_cloud::target::share::ShareTarget;
use bsp_cloud::target::{
    ByteRange, Hold, ObjectPlan, Piece, PieceDone, Probe, RemoteRef, RemoteStat, Resume, Session,
    TargetTraits, Unfinished,
};
use bsp_cloud::{Objects, TargetId};
use bsp_model::time::WallTime;

use super::*;

const CLIP: ClipId = ClipId::from_u128(7);
const VIDEO: &str = "clips/Test/clip.mp4";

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
fn send(place: &FakeTarget, sent: (u32, &[u8]), files: &[&str]) -> CloudCopy {
    send_as(place, VIDEO, sent, files)
}

/// The same with the video as `object`.
fn send_as(
    place: &FakeTarget,
    object: &str,
    (id, video): (u32, &[u8]),
    files: &[&str],
) -> CloudCopy {
    let own = place.put_object(object, video);
    let mut objects = Objects { version: own.stat.version.clone(), ..Objects::default() };
    for extension in files {
        let bytes = match *extension {
            SIDECAR => sidecar(id, "sent"),
            other => [other.as_bytes(), video].concat(),
        };
        let stored = place.put_object(&object.replace("mp4", extension), &bytes);
        objects.beside.insert((*extension).to_owned(), stored);
    }
    CloudCopy {
        target: TargetId::new("main").unwrap(),
        object: object.to_owned(),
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

/// The same of all files with the video called `name`.
fn send_called(place: &FakeTarget, name: &str, id: u32) -> CloudCopy {
    send_as(place, &VIDEO.replace("clip.", &format!("{name}.")), (id, b"one"), &BESIDE)
}

/// What each of `copies` came to that left in a move; none of them came in the place of another one.
fn leave(place: &FakeTarget, copies: &[(ClipId, CloudCopy)]) -> Vec<Result<Deleted, TargetError>> {
    let each = delete_copies(place, copies).into_iter().map(|own| {
        own.map(|answer| {
            assert_eq!(answer.left, []);
            answer.came_to
        })
    });
    each.collect()
}

/// The same copy as a build before this one recorded it.
fn of_before(copy: &CloudCopy) -> CloudCopy {
    CloudCopy { objects: Objects::default(), ..copy.clone() }
}

/// Under a name that was given once all of it is the clip's, and nobody has to tell: what the copy recorded,
/// what another PC with the same clip put there since, what a build that kept no record sent, and where
/// versions are kept what lay there before. Also with a key that is told nothing of what is not there.
#[test]
fn beside_a_name_that_was_given_once_all_of_it_goes() {
    for (keeps_versions, is_recorded, may_list) in [
        (false, true, true),
        (false, false, true),
        (true, true, true),
        (true, false, true),
        (true, true, false),
    ] {
        let place = FakeTarget::new();
        if keeps_versions {
            place.keep_versions();
        }
        let own = send_as(&place, &marked("Test/clip.mp4", 1), (7, b"one"), &BESIDE);
        let copy = if is_recorded { own.clone() } else { of_before(&own) };
        if may_list {
            for extension in [PICTURE, SIDECAR] {
                let object = own.sibling(extension).unwrap();
                for of in [7, 8] {
                    place.put_object(&object, &sidecar(of, "of another PC"));
                }
            }
        } else {
            let refused = TargetError::new(Problem::KeysRefused, "no list");
            place.fail_next(Call::Stat, BESIDE.len(), &refused);
        }
        let other = send_as(&place, &marked("Test/clip.mp4", 2), (7, b"one"), &BESIDE);
        assert_eq!(delete_copy(&place, CLIP, &copy), Ok(Deleted::Whole));
        assert_eq!(place.objects().len(), 5, "another PC's upload stays whole");
        assert!(place.object(&other.object).is_some() && place.object(&own.object).is_none());
    }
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

/// Regression: a copy of an earlier build has no record of what lies beside its video, and everything
/// there went with it because the sidecar names the clip. That one says whose it is itself and goes, when it
/// is this clip's; of a picture or an input track it says nothing: another program may have put it there.
#[test]
fn an_old_copy_leaves_what_nobody_can_tell() {
    let place = FakeTarget::new();
    let own = of_before(&send(&place, (7, b"one"), &[SIDECAR]));
    assert_eq!(delete_copy(&place, CLIP, &own), Ok(Deleted::Whole));
    assert_eq!(place.objects(), [""; 0]);

    let own = of_before(&send(&place, (7, b"one"), &BESIDE));
    assert_eq!(delete_copy(&place, CLIP, &own), Ok(Deleted::Video(None)));
    assert_eq!(place.objects(), [INPUT, LAYOUT_EXTENSION, PICTURE].map(beside));

    let place = FakeTarget::new();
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
    let own = send(&place, (7, b"one"), &[SIDECAR]);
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

/// Many copies that leave in a move come to what each would come to alone, and to three calls for all that is
/// recorded and as it was: the videos, what lies beside those that are gone, their sidecars. Beside a video
/// that stays, all of it stays, and so does what another PC wrote since.
#[test]
fn many_copies_go_in_three_calls_and_each_comes_to_its_own() {
    let (place, refused) = (FakeTarget::new(), TargetError::new(Problem::KeysRefused, "locked"));
    place.takes_many();
    let copies: Vec<_> =
        (0..5).map(|at| (CLIP, send_called(&place, &format!("{at}"), 7))).collect();
    assert_eq!(leave(&place, &copies), vec![Ok(Deleted::Whole); 5]);
    assert_eq!((place.objects(), place.many()), (Vec::new(), vec![5, 15, 5]));

    let own = |name: &str| (CLIP, send_called(&place, name, 7));
    let theirs = |name: &str, extension: &str| {
        place.put_object(&format!("clips/Test/{name}.{extension}"), &sidecar(8, "theirs"));
    };
    let [stays, whole, video, picture, newer] =
        ["stays", "whole", "video", "picture", "newer"].map(own);
    let old = (CLIP, of_before(&send_called(&place, "old", 7)));
    theirs("video", "mp4");
    theirs("picture", "jpg");
    place.put_object("clips/Test/newer.json", &sidecar(7, "a title of another PC"));
    place.fail_next(Call::Delete, 1, &refused);
    let came_to = leave(&place, &[stays, whole, video, picture, newer, old]);
    let some_stays = || Ok(Deleted::Video(None));
    assert_eq!(
        came_to,
        [
            Err(refused),
            Ok(Deleted::Whole),
            Ok(Deleted::Replaced),
            some_stays(),
            some_stays(),
            some_stays()
        ]
    );
    let left = |name: &str| {
        let own = format!("clips/Test/{name}.");
        place.objects().iter().filter(|there| there.starts_with(&own)).count()
    };
    let names = ["stays", "whole", "video", "picture", "newer", "old"];
    // Of the one from before records only its video is known.
    assert_eq!(names.map(left), [5, 0, 5, 1, 1, 4]);
}

/// Under a name that was given once whatever lies there goes with a delete. In a move that would take the title
/// another PC gave the clip since, which is not at the other place: it stays, and the user hears it.
#[test]
fn a_move_leaves_a_newer_title_beside_a_name_that_was_given_once() {
    for (keeps_versions, many) in [(false, false), (false, true), (true, false), (true, true)] {
        let place = FakeTarget::new();
        if keeps_versions {
            place.keep_versions();
        }
        if many {
            place.takes_many();
        }
        let [own, whole] = [1, 2].map(|nth| {
            (CLIP, send_as(&place, &marked("Test/clip.mp4", nth), (7, b"one"), &BESIDE))
        });
        let (object, theirs) = (own.1.sibling(SIDECAR).unwrap(), sidecar(7, "of another PC"));
        place.put_object(&object, &theirs);
        let came_to = leave(&place, &[own, whole]);
        assert!(place.objects().iter().eq([&object]), "{:?}", place.objects());
        assert_eq!(place.object(&object).unwrap(), theirs);
        // Where versions are kept the one that was sent is gone, and nobody asks for more.
        let left = if keeps_versions { Deleted::Whole } else { Deleted::Video(None) };
        assert_eq!(came_to, [Ok(left), Ok(Deleted::Whole)]);
    }
}

/// Regression: among many a file beside the video that has no version, because the bucket kept none when it was
/// sent, went by its name when the video had one, and with it what another PC had put there since.
#[test]
fn a_file_without_a_version_is_looked_at_also_among_many() {
    for extension in [PICTURE, SIDECAR] {
        let place = FakeTarget::new();
        place.keep_versions();
        place.takes_many();
        let [mut own, whole] = [1, 2].map(|nth| {
            (CLIP, send_as(&place, &marked("Test/clip.mp4", nth), (7, b"one"), &BESIDE))
        });
        let sent = own.1.objects.beside.get_mut(extension).unwrap();
        place.delete(sent).unwrap();
        sent.stat.version = None;
        let (object, theirs) = (sent.object.clone(), sidecar(7, "of another PC"));
        place.put_object(&object, &theirs);
        let came_to = leave(&place, &[own, whole]);
        assert_eq!(came_to, [Ok(Deleted::Video(None)), Ok(Deleted::Whole)], "{extension}");
        assert!(place.objects().iter().eq([&object]), "{extension}: {:?}", place.objects());
        assert_eq!(place.object(&object).unwrap(), theirs, "{extension}");
    }
}

/// Regression: what a copy came in the place of was forgotten when anything else of the copy stayed. Whatever
/// comes of the delete, the one who asked hears which of them are still there, and of no other.
#[test]
fn a_move_hears_of_the_older_copies_that_stay_whatever_comes_of_the_copy() {
    for (replaced, came_to) in [
        (None, Deleted::Video(Some(text!("deletes.left_stays").into()))),
        (Some(PICTURE), Deleted::Video(None)),
        (Some("mp4"), Deleted::Replaced),
    ] {
        let place = FakeTarget::new();
        let theirs = send_called(&place, "theirs", 7);
        let ours = send_as(&place, &marked("Test/ours.mp4", 1), (7, b"one"), &BESIDE);
        let mut copy = send(&place, (7, b"two"), &BESIDE);
        copy.left = vec![theirs.clone(), ours.clone()];
        if let Some(extension) = replaced {
            place.put_object(&beside(extension), b"of another PC");
        }
        let answer = delete_recorded(&place, CLIP, &copy).unwrap();
        assert_eq!(answer.came_to, came_to);
        let left: Vec<_> = answer.left.iter().map(|own| own.object.as_str()).collect();
        assert_eq!(left, [&theirs.object], "{replaced:?}");
        assert!(answer.left[0].objects.stays && place.object(&theirs.object).is_some());
        assert_eq!(place.object(&ours.object), None, "this library sent it: {replaced:?}");
    }
}

/// Regression: an upload whose clip was deleted meanwhile took the picture along that it had only found at a
/// share and counted as sent.
#[test]
fn an_upload_that_is_taken_back_leaves_what_it_only_found() {
    let dir = bsp_media::test_support::TempDir::new("deletes-back");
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
    copy.objects.beside.insert(SIDECAR.to_owned(), write(SIDECAR, &sidecar(7, "sent")));
    let mut found = write(PICTURE, b"of a backup");
    found.stat.version = None;
    copy.objects.beside.insert(PICTURE.to_owned(), found);
    take_back(&share, CLIP, &copy).unwrap();
    let there: Vec<_> =
        std::fs::read_dir(&folder).unwrap().map(|own| own.unwrap().path()).collect();
    assert!(
        !folder.join("clip.mp4").exists() && there.contains(&folder.join("clip.jpg")),
        "{there:?}"
    );
}

/// A copy that was found under a name others may have too is looked at first, also among many: the sidecar there
/// has to name the clip.
#[test]
fn a_found_copy_among_many_goes_only_when_its_sidecar_names_the_clip() {
    let place = FakeTarget::new();
    place.takes_many();
    let found = |name: &str, of| {
        let mut copy = send_called(&place, name, of);
        copy.objects.stays = true;
        (CLIP, copy)
    };
    let came_to = leave(&place, &[found("ours", 7), found("theirs", 8)]);
    assert_eq!(came_to, [Ok(Deleted::Whole), Ok(Deleted::Replaced)]);
    assert_eq!(place.objects().len(), 5, "all of theirs");
}

/// The place stops answering once the videos are gone: what lies beside them is asked for once more, all of
/// it with one call, and what is still there is named. The sidecar stays with it: it says whose that is.
#[test]
fn what_many_copies_leave_is_asked_for_twice_and_named() {
    let (place, away) = (FakeTarget::new(), TargetError::new(Problem::Unreachable, "no answer"));
    place.takes_many();
    let copies = ["one", "two"].map(|name| (CLIP, send_called(&place, name, 7)));
    for _video in &copies {
        place.meanwhile(Call::Delete, |_place| {});
    }
    // The picture of the first one twice, and the five others once.
    place.meanwhile(Call::Delete, {
        let away = away.clone();
        move |place| place.fail_next(Call::Delete, 7, &away)
    });
    let came_to = leave(&place, &copies);
    assert_eq!(came_to, [Ok(Deleted::Video(Some(away.what))), Ok(Deleted::Whole)]);
    let stays = ["clips/Test/one.jpg", "clips/Test/one.json"].map(str::to_owned).to_vec();
    assert_eq!((place.many(), place.objects()), (vec![2, 6, 6, 1], stays));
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

/// Two copies of one clip. What the second one came in the place of goes once and leaves the second alone;
/// what the place would not delete stays named and goes later. One under a name from before names were given
/// once stays, and one that was found there: nothing is asked for them, and they are named and marked for the
/// day the user deletes the clip.
#[test]
fn the_copy_before_goes_when_it_was_sent_from_here_under_a_name_of_its_own() {
    let away = TargetError::new(Problem::Unreachable, "no answer");
    let place = FakeTarget::new();
    let before = send_as(&place, &marked("Test/clip.mp4", 1), (7, b"one"), &BESIDE);
    let second = send_as(&place, &marked("Test/clip.mp4", 2), (7, b"two"), &[SIDECAR]);
    let there = [second.sibling(SIDECAR).unwrap(), second.object.clone()];
    let mut now = second.in_place_of(Some(before));

    place.fail_next(Call::Delete, 1, &away);
    assert_eq!(delete_left(&place, CLIP, &mut now), Err(away));
    assert_eq!((now.left.len(), place.objects().len()), (1, 7));
    assert_eq!(delete_left(&place, CLIP, &mut now), Ok(()));
    assert_eq!((now.left.len(), place.objects()), (0, there.to_vec()));

    let old = send(&place, (7, b"one"), &BESIDE);
    let mut found = send_as(&place, &marked("Test/clip.mp4", 3), (7, b"one"), &BESIDE);
    found.objects.stays = true;
    now.left = vec![old, found];
    place.fail_next(Call::Stat, 1, &TargetError::new(Problem::Unreachable, "nobody asks"));
    assert_eq!(delete_left(&place, CLIP, &mut now), Ok(()));
    assert!(now.left.len() == 2 && now.left.iter().all(|own| own.objects.stays));
    assert_eq!((place.objects().len(), place.deleted()), (12, 5));
    place.stat(&RemoteRef::named(now.object.clone())).unwrap_err();
    assert_eq!(delete_copy(&place, CLIP, &now), Ok(Deleted::Whole));
    assert_eq!(place.objects(), [""; 0]);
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

/// The copy under the name `before` and the one that came in its place.
fn sent_again(place: &FakeTarget, before: &str) -> CloudCopy {
    let before = send_as(place, before, (7, b"one"), &BESIDE);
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
        let before = marked("Test/clip.mp4", 1);
        let mut now = sent_again(&place, &before);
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
        assert_eq!(place.object(&before).unwrap(), b"one");

        // The user deletes the clip there: that is another word.
        assert_eq!(
            delete_copy(&place, CLIP, &now),
            Ok(if keeps_versions { Deleted::Whole } else { Deleted::Replaced })
        );
        assert_eq!(place.objects(), [now.object.clone()]);
    }
}

/// Regression: somebody put a picture of their own in the place of the clip's, and the sidecar beside
/// it still named the clip: it went as the clip's when the user deleted that. The same for the input track
/// and the layout.
#[test]
fn a_file_that_is_not_the_recorded_one_stays_though_the_sidecar_names_the_clip() {
    for theirs in [PICTURE, INPUT, LAYOUT_EXTENSION] {
        let place = FakeTarget::new();
        let now = sent_again(&place, VIDEO);
        place.put_object(&beside(theirs), b"another program's");
        assert_eq!(delete_copy(&place, CLIP, &now), Ok(Deleted::Video(None)));
        assert_eq!(place.object(&beside(theirs)).unwrap(), b"another program's", "{theirs}");
        assert_eq!(place.objects().len(), 1, "{theirs}: the rest went");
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
    let objects = Objects { version: own.stat.version, beside, ..Objects::default() };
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

/// The share at a folder of its own under `dir`.
fn share_at(dir: &std::path::Path, name: &str) -> ShareTarget {
    std::fs::create_dir_all(dir.join(name).join("clips").join("Test")).unwrap();
    ShareTarget::new(&dir.join(name).to_string_lossy(), None).unwrap()
}

/// Regression: every folder on a share has one id, so with another folder or drive, a backup of the one
/// before for one, what was only due to go went from there, by its bytes. By itself a file goes only as the
/// very one that was recorded, and the old copy stays there whole: with its video, with the sidecar alone,
/// and with a record of an earlier build, which names no file. The user reads it once. At the place it was
/// sent to it goes.
#[test]
fn an_old_copy_on_a_share_goes_by_itself_only_as_the_files_that_were_recorded() {
    let dir = bsp_media::test_support::TempDir::new("deletes-moved");
    let nas = share_at(dir.path(), "nas");
    let before = send_to(&nas, "clip.mp4", b"one");
    let there = ["clip (2).json", "clip (2).mp4", "clip.json", "clip.mp4"].map(String::from);
    for has_video in [true, false] {
        let backup = share_at(dir.path(), if has_video { "backup" } else { "half a backup" });
        for name in
            ["clip.mp4", "clip.json"].iter().filter(|name| has_video || **name != "clip.mp4")
        {
            let of = |share: &ShareTarget| share.root().join("clips").join("Test").join(name);
            std::fs::copy(of(&nas), of(&backup)).unwrap();
        }
        let expected = &there[..if has_video { 4 } else { 3 }];
        let mut now = send_to(&backup, "clip (2).mp4", b"two").in_place_of(Some(before.clone()));
        let whole = now.clone();
        let said = delete_left(&backup, CLIP, &mut now).unwrap_err();
        assert_eq!((said.problem, now.left.len()), (Problem::Rejected, 0), "said once");
        assert_eq!(names_in(&backup), expected);
        assert_eq!(delete_copy(&backup, CLIP, &whole), Ok(Deleted::Video(None)), "by hand");
        assert_eq!(names_in(&backup), expected[2..]);
    }

    let mut now = send_to(&nas, "clip (2).mp4", b"two");
    now.left = vec![of_before(&before)];
    let said = delete_left(&nas, CLIP, &mut now).unwrap_err();
    assert_eq!((said.problem, now.left.len()), (Problem::Rejected, 0), "an earlier build's");
    assert_eq!(names_in(&nas), there);

    now.left = vec![before];
    assert_eq!(delete_left(&nas, CLIP, &mut now), Ok(()));
    assert_eq!(names_in(&nas), there[..2]);
}

/// Regression: a long name of Windows has a short one too, and a record under that one named the new copy:
/// its clip and its bytes were right, and it was deleted as the old one. A volume that makes no short names
/// gets a hard link of that name.
#[test]
fn a_second_name_of_the_new_copy_is_not_the_old_one() {
    let dir = bsp_media::test_support::TempDir::new("deletes-second-name");
    let share = share_at(dir.path(), "nas");
    let now = send_to(&share, "Longfilename.mp4", b"one");
    let folder = share.root().join("clips").join("Test");
    let short = folder.join("LONGFI~1.mp4");
    if !short.exists() {
        std::fs::hard_link(folder.join("Longfilename.mp4"), &short).unwrap();
    }
    std::fs::copy(folder.join("Longfilename.json"), short.with_extension("json")).unwrap();
    let object = "clips/Test/LONGFI~1.mp4".to_owned();
    let mut now = now.clone().in_place_of(Some(CloudCopy { object, ..now }));
    let there = names_in(&share);
    assert_eq!(delete_left(&share, CLIP, &mut now), Ok(()));
    assert_eq!((now.left.len(), names_in(&share)), (0, there));
}

/// A share with a look at what happens right before a file goes by itself.
struct Looked<'a> {
    share: &'a ShareTarget,
    look: &'a (dyn Fn() + Sync),
}

impl Target for Looked<'_> {
    fn traits(&self) -> TargetTraits {
        self.share.traits()
    }
    fn check(&self) -> Result<Probe, TargetError> {
        self.share.check()
    }
    fn begin(&self, object: &ObjectPlan, resume: Option<&Resume>) -> Result<Session, TargetError> {
        self.share.begin(object, resume)
    }
    fn send(&self, session: &Session, piece: Piece<'_>) -> Result<PieceDone, TargetError> {
        self.share.send(session, piece)
    }
    fn finish(
        &self,
        session: &Session,
        pieces: &[PieceDone],
        crc64nvme: Option<u64>,
    ) -> Result<RemoteRef, TargetError> {
        self.share.finish(session, pieces, crc64nvme)
    }
    fn abort(&self, session: &Session) -> Result<(), TargetError> {
        self.share.abort(session)
    }
    fn unfinished(&self, object: Option<&str>) -> Result<Vec<Unfinished>, TargetError> {
        self.share.unfinished(object)
    }
    fn stat(&self, remote: &RemoteRef) -> Result<RemoteStat, TargetError> {
        self.share.stat(remote)
    }
    fn read(&self, own: &RemoteRef, at: ByteRange, into: &mut [u8]) -> Result<usize, TargetError> {
        self.share.read(own, at, into)
    }
    fn free_name(&self, name: &str) -> Result<String, TargetError> {
        self.share.free_name(name)
    }
    fn is_one(&self, one: &str, other: &str) -> Result<bool, TargetError> {
        self.share.is_one(one, other)
    }
    fn hold(&self, own: &Recorded) -> Result<Option<Hold>, TargetError> {
        self.share.hold(own)
    }
    fn delete(&self, own: &Recorded) -> Result<(), TargetError> {
        self.share.delete(own)
    }
    fn retires(&self, object: &str) -> bool {
        self.share.retires(object)
    }
    fn retire(&self, own: &Recorded) -> Result<(), TargetError> {
        (self.look)();
        self.share.retire(own)
    }
    fn hang_up(&self) {
        self.share.hang_up();
    }
}

/// Regression: the new copy was looked at, and nothing kept it while the old one was read back and deleted:
/// a restore of the folder took the new one away in between, and then the old one went. From before the
/// first file of the old copy goes to after its last nobody can take the new one.
#[test]
fn the_new_copy_on_a_share_is_held_while_the_old_one_goes() {
    let dir = bsp_media::test_support::TempDir::new("deletes-held");
    let share = share_at(dir.path(), "nas");
    let before = send_to(&share, "clip.mp4", b"one");
    let mut now = send_to(&share, "clip (2).mp4", b"two").in_place_of(Some(before));
    let new = share.root().join("clips").join("Test").join("clip (2).mp4");
    let looks = AtomicU32::new(0);
    let look = || {
        looks.fetch_add(1, Ordering::Relaxed);
        assert!(std::fs::remove_file(&new).is_err(), "held");
    };
    let looked = Looked { share: &share, look: &look };
    assert_eq!(delete_left(&looked, CLIP, &mut now), Ok(()));
    assert_eq!(looks.into_inner(), 2, "the video and its sidecar");
    assert_eq!(names_in(&share), ["clip (2).json", "clip (2).mp4"]);
    std::fs::remove_file(&new).unwrap();
}

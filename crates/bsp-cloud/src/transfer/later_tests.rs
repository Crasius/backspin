use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use bsp_model::clip::{SIDECAR_VERSION, Sidecar};

use super::*;
use crate::beside::{INPUT, PICTURE, SIDECAR};
use crate::target::fake::{Call, FakeTarget};
use crate::target::{RemoteRef, Target as _};
use crate::transfer::ClipUpload;
use crate::transfer::test_support::Bench;

/// Where a name may have others: in a folder on a share, and in a bucket under one an earlier build gave.
fn with_old_names(test: impl Fn(&FakeTarget, fn(&FakeTarget))) {
    test(&FakeTarget::new(), |_folder| {});
    test(&FakeTarget::new(), FakeTarget::names_as_a_bucket);
}

/// A clip on the target and what of it changed since: a new picture and an input track.
fn clip(bench: &Bench, target: &FakeTarget) -> (CloudCopy, Vec<(&'static str, PathBuf)>) {
    let copy = bench.upload_to(target, &bench.file("cs2/clip.mp4", 1500));
    // The user renamed the clip here since.
    let sidecar = bench.path("cs2/Ace.json");
    fs::write(&sidecar, Bench::sidecar().replace("\"kind\"", "\"title\":\"Ace\",\"kind\""))
        .unwrap();
    let files = vec![
        (PICTURE, bench.file("cs2/Ace.jpg", 30)),
        (INPUT, bench.file("cs2/Ace.bspinput", 2500)),
        (SIDECAR, sidecar),
    ];
    (copy, files)
}

/// The extensions of `files`.
fn named(files: &[(&'static str, PathBuf)]) -> Vec<&'static str> {
    files.iter().map(|(extension, _path)| *extension).collect()
}

/// The changed files take the names of the video's object, whatever the clip is called here and
/// wherever new clips go, in parts where they are longer than one; the video
/// stays as it is.
#[test]
fn changed_files_follow_under_the_name_of_the_video() {
    with_old_names(|target, then| {
        target.names_as_a_folder();
        follow_under_the_name_of_the_video(target, then);
    });
    follow_under_the_name_of_the_video(&FakeTarget::new(), |_bucket| {});
}

/// The same for the names `target` gives now and what it is `then`.
fn follow_under_the_name_of_the_video(target: &FakeTarget, then: fn(&FakeTarget)) {
    let bench = Bench::new("later-names");
    let (mut copy, files) = clip(&bench, target);
    then(target);
    // The settings name another folder by now.
    for object in target.objects() {
        let moved = object.replace("fake-root", "old folder");
        let moved = target.put_object(&moved, &target.object(&object).unwrap());
        if object == copy.object {
            copy.etag = moved.stat.etag;
        } else if let Some(own) = copy.objects.beside.values_mut().find(|own| own.object == object)
        {
            *own = moved;
        }
    }
    copy.object = copy.object.replace("fake-root", "old folder");
    let before = (target.sent_parts().len(), target.object(&copy.object));
    let video = bench.path("cs2/Ace.mp4");
    let upload = BesideUpload {
        clip: Bench::clip(),
        copy: &copy,
        video: &video,
        files: &named(&files),
        checksum: true,
    };
    let sent = bench.progress.sent();
    let (now, ended) = bench.with(target, |transfer| transfer.upload_beside(&upload));
    ended.unwrap();
    assert_eq!(target.sent_parts().len(), before.0 + 1 + 3 + 1, "the track in three parts");
    assert_eq!(target.object(&copy.object), before.1);
    for (extension, path) in &files {
        let there = target.object(&copy.sibling(extension).unwrap());
        assert_eq!(there, Some(fs::read(path).unwrap()), "{extension}");
    }
    let all: u64 = files.iter().map(|(_, path)| fs::metadata(path).unwrap().len()).sum();
    assert_eq!(bench.progress.sent() - sent, all, "the quiet line knows them as our own bytes");
    assert_eq!(bench.progress.bytes(), (all, all));
    assert_eq!((now.sent[PICTURE], now.sent[INPUT]), (30, 2500));
    assert_ne!(now.sent[SIDECAR], copy.sent[SIDECAR]);
    for (extension, _) in &files {
        let own = now.stored(extension).unwrap();
        let there = target.stat(&RemoteRef::named(own.object.clone())).unwrap();
        assert!(own.stat.matches(&there), "{extension}: what is recorded is what is there");
    }
    let (sent, objects) = (copy.sent.clone(), copy.objects.clone());
    assert_eq!(CloudCopy { sent, objects, ..now }, copy, "nothing else changed");
}

/// Where the target names objects, each becomes a new one under a label that names its video, and
/// what did not go after a failure is as it was; a file that went meanwhile is passed over.
#[test]
fn a_target_with_names_of_its_own_gets_new_objects() {
    let bench = Bench::new("later-labels");
    let target = FakeTarget::new();
    let (copy, mut files) = clip(&bench, &target);
    let beside = BTreeMap::from([(SIDECAR.to_owned(), "id-2".to_owned())]);
    let copy = CloudCopy { object: "id-1".to_owned(), beside, ..copy };
    fs::remove_file(&files[0].1).unwrap();
    let video = bench.path("cs2/Ace.mp4");
    let refused = TargetError::new(Problem::Rejected, "no");
    // The track's begin passes, the sidecar's does not.
    let send = |files: &[(&'static str, PathBuf)]| {
        let upload = BesideUpload {
            clip: Bench::clip(),
            copy: &copy,
            video: &video,
            files: &named(files),
            checksum: false,
        };
        bench.with(&target, |transfer| transfer.upload_beside(&upload))
    };
    let (now, ended) = send(&files[..2]);
    ended.unwrap();
    assert_eq!(now.beside[INPUT], "fake-root/cs2/Ace.id-1.bspinput");
    assert_eq!((&now.beside[SIDECAR], now.sent.get(PICTURE)), (&"id-2".to_owned(), None));
    files.remove(0);
    files.remove(0);
    target.fail_next(Call::Begin, 1, &refused);
    let (now, ended) = send(&files);
    assert!(matches!(ended, Err(TransferError::Target(error)) if error.is(Problem::Rejected)));
    assert_eq!(now, copy);
}

/// What the copy says of a file there holds, and else what lies there: the sidecar of the clip beside
/// its own video, for a copy from before it was recorded and for a file that another PC with the same
/// clip replaced since. Regression: anything else under the name was written over, also another clip's.
#[test]
fn a_file_takes_the_place_of_the_clips_own_and_of_no_other() {
    type Bend = fn(&FakeTarget, &mut CloudCopy);
    let sidecar = "fake-root/cs2/clip.json";
    let cases: [(&str, bool, Bend); 6] = [
        ("as it was recorded", true, |_, _| {}),
        ("from before it was recorded", true, |_, copy| copy.objects.beside.clear()),
        ("replaced by another PC with the clip", true, |target, _| {
            let own = Bench::sidecar().replace("\"kind\"", "\"title\":\"There\",\"kind\"");
            target.put_object("fake-root/cs2/clip.json", own.as_bytes());
        }),
        ("another clip's", false, |target, _| {
            let theirs = Bench::theirs();
            target.put_object("fake-root/cs2/clip.json", theirs.as_bytes());
        }),
        ("one that does not read", false, |target, copy| {
            target.put_object("fake-root/cs2/clip.json", b"{");
            copy.objects.beside.clear();
        }),
        ("beside another video", false, |target, copy| {
            target.put_object("fake-root/cs2/clip.mp4", b"a newer cut of another PC");
            copy.objects.beside.clear();
        }),
    ];
    for (name, goes, bend) in cases {
        with_old_names(|target, then| {
            let bench = Bench::new("later-whose");
            target.names_as_a_folder();
            let (mut copy, files) = clip(&bench, target);
            then(target);
            bend(target, &mut copy);
            let before = target.object(sidecar);
            let (now, ended) = send(&bench, target, (&copy, &files[2..]));
            let there = target.object(sidecar);
            if goes {
                ended.unwrap();
                assert_eq!(there, Some(fs::read(&files[2].1).unwrap()), "{name}");
                let stat = target.stat(&RemoteRef::named(sidecar.to_owned())).unwrap();
                let own = now.stored(SIDECAR).unwrap().stat;
                assert_eq!(own, RemoteStat { crc64nvme: None, ..stat }, "{name}");
            } else {
                assert!(is_taken(&ended), "{name}: {ended:?}");
                assert_eq!((there, &now.objects), (before, &copy.objects), "{name}");
            }
        });
    }
}

/// Sends `files`, which changed beside the video of `copy`.
fn send(
    bench: &Bench,
    target: &FakeTarget,
    (copy, files): (&CloudCopy, &[(&'static str, PathBuf)]),
) -> (CloudCopy, Result<(), TransferError>) {
    let video = bench.path("cs2/Ace.mp4");
    let files = &named(files);
    let upload = BesideUpload { clip: Bench::clip(), copy, video: &video, files, checksum: true };
    bench.with(target, |transfer| transfer.upload_beside(&upload))
}

fn is_taken(ended: &Result<(), TransferError>) -> bool {
    matches!(ended, Err(TransferError::Target(error)) if error.is(Problem::Taken))
}

/// Regression: another program put its own picture in the place of the clip's, and the sidecar beside it
/// still names the clip: the next picture of the clip was written over it. What the copy recorded is
/// gone, and what lies there is somebody else's; the same for an input track. Nothing there is another
/// matter: the file goes there again.
#[test]
fn a_file_that_is_not_the_recorded_one_is_not_written_over() {
    for (at, extension) in [(0, PICTURE), (1, INPUT)] {
        with_old_names(|target, then| {
            let bench = Bench::new("later-foreign");
            target.names_as_a_folder();
            let (copy, files) = clip(&bench, target);
            then(target);
            let send = |copy: &CloudCopy| send(&bench, target, (copy, &files[at..=at]));
            let (copy, ended) = send(&copy);
            ended.unwrap();
            let object = copy.sibling(extension).unwrap();
            let own = target.object(&object).unwrap();
            target.put_object(&object, b"a picture of another program");
            fs::write(&files[at].1, b"the clip's next one").unwrap();
            let (now, ended) = send(&copy);
            assert!(is_taken(&ended), "{ended:?}");
            assert_eq!(target.object(&object), Some(b"a picture of another program".to_vec()));
            // Its own record stays, and what is here counts as sent: nothing is to be done.
            assert_eq!((now.sent[extension], &now.objects), (19, &copy.objects));

            let theirs = target.stat(&RemoteRef::named(object.clone())).unwrap();
            target.delete(&Recorded { object: object.clone(), stat: theirs }).unwrap();
            send(&copy).1.unwrap();
            assert_eq!(target.object(&object), Some(b"the clip's next one".to_vec()));
            assert_ne!(target.object(&object), Some(own));
        });
    }
}

/// Another PC writes the sidecar between the look and the write: what it wrote is looked at too.
#[test]
fn a_file_another_pc_wrote_in_between_is_looked_at_again() {
    with_old_names(|target, then| {
        let bench = Bench::new("later-between");
        target.names_as_a_folder();
        let (copy, files) = clip(&bench, target);
        then(target);
        let theirs = Bench::theirs().into_bytes();
        let there = theirs.clone();
        target.meanwhile(Call::Send, move |target| {
            target.put_object("fake-root/cs2/clip.json", &there);
        });
        let (now, ended) = send(&bench, target, (&copy, &files[2..]));
        assert!(ended.is_err() && now.objects == copy.objects);
        assert_eq!(target.object("fake-root/cs2/clip.json"), Some(theirs));
    });
}

/// Regression: another program's picture in the place of the clip's held up all that came after it, so a
/// new title never reached the place. Each file goes for itself, and none is written over that the copy has
/// no record of: a sidecar that names the clip says nothing about a picture beside it. One that holds the
/// very bytes counts as sent, but not as made by this upload: its record has no version.
#[test]
fn somebody_elses_file_holds_up_no_other() {
    with_old_names(|target, then| {
        let bench = Bench::new("later-each");
        target.keep_versions();
        target.names_as_a_folder();
        let (copy, files) = clip(&bench, target);
        then(target);
        let there = |extension: &str| target.object(&copy.sibling(extension).unwrap());
        target.put_object(&copy.sibling(PICTURE).unwrap(), b"theirs");
        target.put_object(&copy.sibling(INPUT).unwrap(), &fs::read(&files[1].1).unwrap());
        let (now, ended) = send(&bench, target, (&copy, &files));
        assert!(is_taken(&ended), "{ended:?}");
        assert_eq!(there(PICTURE), Some(b"theirs".to_vec()));
        assert_eq!(there(SIDECAR), Some(fs::read(&files[2].1).unwrap()));
        assert_eq!(now.stored(PICTURE), None);
        assert_eq!(now.stored(INPUT).unwrap().stat.version, None, "it was only found there");
        assert_eq!((now.sent[PICTURE], now.sent[INPUT]), (30, 2500));
    });
}

/// Beside a video an earlier build sent to a bucket a file that is missing goes only while the video is the
/// clip's: not beside another one, not without the sidecar that says whose it is, and not where a file came
/// meanwhile. The others count as sent, and nobody hears of them. In a folder on a share, where a file
/// replaces none, they go.
#[test]
fn a_missing_file_goes_beside_an_old_video_only_when_that_is_the_clips() {
    type Bend = fn(&FakeTarget);
    let cases: [(&str, bool, Bend); 4] = [
        ("the clip's", true, |_| {}),
        ("another video", false, |target| {
            target.put_object("fake-root/cs2/clip.mp4", b"of another PC");
        }),
        ("another clip's sidecar", false, |target| {
            let theirs = Bench::theirs();
            target.put_object("fake-root/cs2/clip.json", theirs.as_bytes());
        }),
        ("no sidecar", false, |target| {
            let sidecar = "fake-root/cs2/clip.json".to_owned();
            let stat = target.stat(&RemoteRef::named(sidecar.clone())).unwrap();
            target.delete(&Recorded { object: sidecar, stat }).unwrap();
        }),
    ];
    for (name, goes, bend) in cases {
        with_old_names(|target, then| {
            let bench = Bench::new("later-missing");
            target.names_as_a_folder();
            let (copy, files) = clip(&bench, target);
            then(target);
            bend(target);
            let is_folder = target.may_go_on(&copy.object);
            let (now, ended) = send(&bench, target, (&copy, &files[..2]));
            ended.unwrap();
            for (extension, len) in [(PICTURE, 30), (INPUT, 2500)] {
                let there = target.object(&copy.sibling(extension).unwrap()).is_some();
                assert_eq!((there, now.sent[extension]), (goes || is_folder, len), "{name}");
                assert_eq!(there, now.stored(extension).is_some(), "{name}");
            }
        });
    }
}

/// Under a name that was given once whatever lies beside the video is the copy's: another PC with the same
/// copy wrote it, or a try whose answer was lost. The new file goes in its place without a look.
#[test]
fn beside_a_name_that_was_given_once_nothing_is_looked_at() {
    let bench = Bench::new("later-once");
    let target = FakeTarget::new();
    let (copy, files) = clip(&bench, &target);
    let looks = |target: &FakeTarget| {
        let refused = TargetError::new(Problem::Rejected, "nobody asks");
        target.fail_next(Call::Stat, 1, &refused);
    };
    target.put_object(&copy.sibling(PICTURE).unwrap(), b"a picture of the other PC");
    target.put_object(&copy.sibling(SIDECAR).unwrap(), b"{");
    looks(&target);
    let (now, ended) = send(&bench, &target, (&copy, &files));
    ended.unwrap();
    for (extension, path) in &files {
        let own = now.stored(extension).unwrap();
        assert_eq!(target.object(&own.object), Some(fs::read(path).unwrap()), "{extension}");
    }
}

/// Whatever version wrote a clip's sidecar here, the one that goes says that it is sent again when it
/// changes, with the video and after it: another PC reads from that which title is the newer one
/// (`crate::beside`, Which version sent a sidecar).
#[test]
fn no_sidecar_goes_that_says_an_older_version() {
    let (bench, target) = (Bench::new("later-version"), FakeTarget::new());
    let video = bench.file("cs2/Ace.mp4", 1500);
    let sidecar = video.with_extension(SIDECAR);
    let here = Bench::sidecar().replace("\"version\":8", "\"version\":3");
    fs::write(&sidecar, &here).unwrap();
    let (id, journal) = (Bench::target_id(), bench.journal());
    let upload = ClipUpload {
        clip: Bench::clip(),
        target: &id,
        video: &video,
        recording: false,
        journal: &journal,
        checksum: true,
    };
    let copy = bench.with(&target, |transfer| transfer.upload_clip(&upload)).unwrap();
    let says = |copy: &CloudCopy| {
        let there = target.object(&copy.sibling(SIDECAR).unwrap()).unwrap();
        serde_json::from_slice::<Sidecar>(&there).unwrap().version
    };
    assert_eq!(
        (says(&copy), fs::read_to_string(&sidecar).unwrap()),
        (SIDECAR_VERSION, here.clone())
    );
    fs::write(&sidecar, here.replace("\"kind\"", "\"title\":\"Ace\",\"kind\"")).unwrap();
    let (now, ended) = send(&bench, &target, (&copy, &[(SIDECAR, sidecar)]));
    ended.unwrap();
    assert_ne!(now.sent[SIDECAR], copy.sent[SIDECAR]);
    assert_eq!(says(&now), SIDECAR_VERSION);
}

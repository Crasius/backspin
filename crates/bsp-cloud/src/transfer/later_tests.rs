use std::collections::BTreeMap;
use std::fs;

use super::*;
use crate::beside::{INPUT, PICTURE, SIDECAR};
use crate::target::fake::{Call, FakeTarget};
use crate::target::{RemoteRef, Target as _};
use crate::transfer::test_support::Bench;

/// A clip on the target and what of it changed since: a new picture and an input track.
fn clip(bench: &Bench, target: &FakeTarget) -> (CloudCopy, Vec<(&'static str, PathBuf)>) {
    let copy = bench.upload_to(target, &bench.file("cs2/clip.mp4", 1500));
    // The user renamed the clip here since.
    let sidecar = bench.path("cs2/Ace.json");
    fs::write(&sidecar, Bench::SIDECAR.replace("\"kind\"", "\"title\":\"Ace\",\"kind\"")).unwrap();
    let files = vec![
        (PICTURE, bench.file("cs2/Ace.jpg", 30)),
        (INPUT, bench.file("cs2/Ace.bspinput", 2500)),
        (SIDECAR, sidecar),
    ];
    (copy, files)
}

/// The changed files take the names of the video's object, whatever the clip is called here and
/// wherever new clips go, in parts where they are longer than one; the video
/// stays as it is.
#[test]
fn changed_files_follow_under_the_name_of_the_video() {
    let bench = Bench::new("later-names");
    let target = FakeTarget::new();
    let (mut copy, files) = clip(&bench, &target);
    // The settings name another folder by now.
    for object in target.objects() {
        let moved = object.replace("fake-root", "old folder");
        target.put_object(&moved, &target.object(&object).unwrap());
    }
    copy.object = "old folder/cs2/clip.mp4".to_owned();
    let before = (target.sent_parts().len(), target.object(&copy.object));
    let video = bench.path("cs2/Ace.mp4");
    let upload = BesideUpload {
        clip: Bench::CLIP,
        copy: &copy,
        video: &video,
        files: &files,
        checksum: true,
    };
    let sent = bench.progress.sent();
    let (now, ended) = bench.with(&target, |transfer| transfer.upload_beside(&upload));
    ended.unwrap();
    assert_eq!(target.sent_parts().len(), before.0 + 1 + 3 + 1, "the track in three parts");
    assert_eq!(target.object(&copy.object), before.1);
    for (extension, path) in &files {
        let there = target.object(&format!("old folder/cs2/clip.{extension}"));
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
        let upload =
            BesideUpload { clip: Bench::CLIP, copy: &copy, video: &video, files, checksum: false };
        bench.with(&target, |transfer| transfer.upload_beside(&upload))
    };
    let (now, ended) = send(&files[..2]);
    ended.unwrap();
    let track = "fake-root/cs2/Ace.id-1.bspinput".to_owned();
    assert_eq!(now.beside[INPUT], track);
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
            let own = Bench::SIDECAR.replace("\"kind\"", "\"title\":\"There\",\"kind\"");
            target.put_object("fake-root/cs2/clip.json", own.as_bytes());
        }),
        ("another clip's", false, |target, _| {
            let theirs = Bench::SIDECAR.replace(r#""id":"7""#, r#""id":"8""#);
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
        let bench = Bench::new("later-whose");
        let target = FakeTarget::new();
        let (mut copy, files) = clip(&bench, &target);
        bend(&target, &mut copy);
        let before = target.object(sidecar);
        let video = bench.path("cs2/Ace.mp4");
        let files = &files[2..];
        let upload =
            BesideUpload { clip: Bench::CLIP, copy: &copy, video: &video, files, checksum: true };
        let (now, ended) = bench.with(&target, |transfer| transfer.upload_beside(&upload));
        let there = target.object(sidecar);
        if goes {
            ended.unwrap();
            assert_eq!(there, Some(fs::read(&files[0].1).unwrap()), "{name}");
            let stat = target.stat(&RemoteRef::named(sidecar.to_owned())).unwrap();
            assert_eq!(now.stored(SIDECAR).unwrap().stat, RemoteStat { crc64nvme: None, ..stat });
        } else {
            let is_taken = |error: &TargetError| error.is(Problem::Taken);
            assert!(matches!(&ended, Err(TransferError::Target(e)) if is_taken(e)), "{ended:?}");
            assert_eq!((there, &now.objects), (before, &copy.objects), "{name}");
        }
    }
}

/// Regression: another program put its own picture in the place of the clip's, and the sidecar beside it
/// still names the clip: the next picture of the clip was written over it. What the copy recorded is
/// gone, and what lies there is somebody else's; the same for an input track. Nothing there is another
/// matter: the file goes there again.
#[test]
fn a_file_that_is_not_the_recorded_one_is_not_written_over() {
    for (at, extension) in [(0, PICTURE), (1, INPUT)] {
        let bench = Bench::new("later-foreign");
        let target = FakeTarget::new();
        let (copy, files) = clip(&bench, &target);
        let video = bench.path("cs2/Ace.mp4");
        let send = |copy: &CloudCopy| {
            let files = &files[at..=at];
            let (clip, video) = (Bench::CLIP, video.as_path());
            let upload = BesideUpload { clip, copy, video, files, checksum: true };
            bench.with(&target, |transfer| transfer.upload_beside(&upload))
        };
        let (copy, ended) = send(&copy);
        ended.unwrap();
        let object = copy.sibling(extension).unwrap();
        let own = target.object(&object).unwrap();
        target.put_object(&object, b"a picture of another program");
        fs::write(&files[at].1, b"the clip's next one").unwrap();
        let (now, ended) = send(&copy);
        let is_taken = |error: &TargetError| error.is(Problem::Taken);
        assert!(matches!(&ended, Err(TransferError::Target(e)) if is_taken(e)), "{ended:?}");
        assert_eq!(target.object(&object), Some(b"a picture of another program".to_vec()));
        // Its own record stays, and what is here counts as sent: nothing is to be done.
        assert_eq!((now.sent[extension], &now.objects), (19, &copy.objects));

        let theirs = target.stat(&RemoteRef::named(object.clone())).unwrap();
        target.delete(&crate::target::Recorded { object: object.clone(), stat: theirs }).unwrap();
        send(&copy).1.unwrap();
        assert_eq!(target.object(&object), Some(b"the clip's next one".to_vec()));
        assert_ne!(target.object(&object), Some(own));
    }
}

/// Another PC writes the sidecar between the look and the write: what it wrote is looked at too.
#[test]
fn a_file_another_pc_wrote_in_between_is_looked_at_again() {
    let bench = Bench::new("later-between");
    let target = FakeTarget::new();
    let (copy, files) = clip(&bench, &target);
    let theirs = Bench::SIDECAR.replace(r#""id":"7""#, r#""id":"8""#).into_bytes();
    let there = theirs.clone();
    target.meanwhile(Call::Send, move |target| {
        target.put_object("fake-root/cs2/clip.json", &there);
    });
    let video = bench.path("cs2/Ace.mp4");
    let files = &files[2..];
    let upload =
        BesideUpload { clip: Bench::CLIP, copy: &copy, video: &video, files, checksum: true };
    let (now, ended) = bench.with(&target, |transfer| transfer.upload_beside(&upload));
    assert!(ended.is_err() && now.objects == copy.objects);
    assert_eq!(target.object("fake-root/cs2/clip.json"), Some(theirs));
}

/// Regression: another program's picture in the place of the clip's held up all that came after it, so a
/// new title never reached the place. Each file goes for itself, and none is written over that the copy has
/// no record of: a sidecar that names the clip says nothing about a picture beside it. One that holds the
/// very bytes is the clip's.
#[test]
fn somebody_elses_file_holds_up_no_other() {
    let bench = Bench::new("later-each");
    let target = FakeTarget::new();
    let (copy, files) = clip(&bench, &target);
    let there = |extension: &str| target.object(&copy.sibling(extension).unwrap());
    target.put_object(&copy.sibling(PICTURE).unwrap(), b"theirs");
    target.put_object(&copy.sibling(INPUT).unwrap(), &fs::read(&files[1].1).unwrap());
    let video = bench.path("cs2/Ace.mp4");
    let (clip, files) = (Bench::CLIP, files.as_slice());
    let upload = BesideUpload { clip, copy: &copy, video: &video, files, checksum: true };
    let (now, ended) = bench.with(&target, |transfer| transfer.upload_beside(&upload));
    let is_taken = |error: &TargetError| error.is(Problem::Taken);
    assert!(matches!(&ended, Err(TransferError::Target(e)) if is_taken(e)), "{ended:?}");
    assert_eq!(there(PICTURE), Some(b"theirs".to_vec()));
    assert_eq!(there(SIDECAR), Some(fs::read(&files[2].1).unwrap()));
    assert_eq!((now.stored(PICTURE), now.stored(INPUT).is_some()), (None, true));
    assert_eq!((now.sent[PICTURE], now.sent[INPUT]), (30, 2500));
}

//! Clips on their way to one bucket from two PCs, after a lost answer and after an earlier build: what is
//! asked of the bucket, and what lies there then.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier, Mutex};

use super::*;
use crate::journal::upload_ids;
use crate::secret::S3Keys;
use crate::settings::S3Target as S3Settings;
use crate::target::names::is_once;
use crate::target::s3::S3Target;
use crate::target::s3::store::{Act, Asked, Reply, Store, Ways};
use crate::target::{Piece, Proof, Recorded, Target as _};
use crate::transfer::file::Source;
use crate::transfer::test_support::{Bench, bytes};
use crate::transfer::{BesideUpload, Bringing, sweep_leftovers};
use crate::verify::Md5;

/// The name every build before this one gave the clip.
const PLAIN: &str = "clips/cs2/Ace.mp4";

/// One PC's way to `store`.
fn way(store: &Store) -> S3Target {
    way_with(store, false)
}

/// The same to one whose connection test showed whether it stores checksums.
fn way_with(store: &Store, stores_crc64nvme: bool) -> S3Target {
    let place = S3Settings {
        endpoint: store.endpoint(),
        bucket: "bucket".to_owned(),
        prefix: "clips".to_owned(),
        ..S3Settings::default()
    };
    let keys = S3Keys::new("test-access".to_owned(), "test-secret-0001".to_owned()).unwrap();
    S3Target::new(&place, &keys, stores_crc64nvme).unwrap()
}

/// A bucket that keeps versions, as Backblaze B2 does, or keeps none.
fn bucket(keeps_versions: bool) -> Store {
    let store = Store::start(Ways::Md5);
    if keeps_versions {
        store.keep_versions();
    }
    store
}

/// A PC with a clip `Ace` of `len` bytes.
fn pc(name: &str, len: usize) -> (Bench, PathBuf) {
    let bench = Bench::new(name);
    let video = bench.file("cs2/Ace.mp4", len);
    (bench, video)
}

/// The clip of `copy` lies in `store` as it lies at `video`, each file once.
fn assert_whole(store: &Store, copy: &CloudCopy, video: &Path) {
    assert!(is_once(&copy.object) && copy.verified, "{}", copy.object);
    let sidecar = copy.sibling(SIDECAR).unwrap();
    let files = [(&copy.object, video.to_owned()), (&sidecar, video.with_extension(SIDECAR))];
    for (object, file) in files {
        assert_eq!(*store.object(object).unwrap(), fs::read(file).unwrap(), "{object}");
        assert!(store.versions(object).len() <= 1, "{object} went once");
    }
}

/// The calls so far, each as its method and what it was for.
fn calls(store: &Store) -> Vec<String> {
    let of = |asked: Asked| {
        let extension = asked.object.rsplit('.').next().unwrap_or_default().to_owned();
        format!("{} {extension}", asked.method)
    };
    store.asked().into_iter().map(of).collect()
}

/// Regression: a name could have first this and then that video, so an upload looked for a free one, asked for
/// conditions where the service knows them and looked at what it covered where it does not, and still another
/// PC's clip got lost in between. Two PCs send a clip of one name, the second while the first one's video is
/// on its way: both are there whole. Nothing is listed, no condition is asked for, and a clip takes three
/// calls.
#[test]
fn two_pcs_with_a_clip_of_one_name_never_meet() {
    for keeps_versions in [false, true] {
        for theirs in [700, 900, 3500] {
            let store = bucket(keeps_versions);
            let ((first, own), (second, other)) = (pc("once-one", 700), pc("once-two", theirs));
            let between = Arc::new(Mutex::new(None));
            let (came, there) = (Arc::clone(&between), store.clone());
            let second = Arc::new(second);
            let (their_pc, their_video) = (Arc::clone(&second), other.clone());
            let sends = move || {
                let copy = their_pc.upload_to(&way(&there), &their_video);
                *came.lock().unwrap() = Some(copy);
            };
            store.at_first(|asked| asked.method == "PUT", sends);
            let ours = first.upload_to(&way(&store), &own);
            let theirs = between.lock().unwrap().take().unwrap();
            assert_whole(&store, &ours, &own);
            assert_whole(&store, &theirs, &other);
            let asked = store.asked();
            let is_condition = |own: &Asked| own.headers.keys().any(|own| own.starts_with("if-"));
            assert!(!asked.iter().any(is_condition));
        }
    }
    let store = bucket(true);
    let (bench, video) = pc("once-calls", 700);
    bench.upload_to(&way(&store), &video);
    assert_eq!(calls(&store), ["PUT mp4", "HEAD mp4", "PUT json"]);
}

/// The picture and the input track are on their way at the same moment: the bucket answers neither before the
/// other one is there. The sidecar goes after both.
#[test]
fn what_lies_beside_the_video_goes_together_and_the_sidecar_last() {
    let store = bucket(false);
    let (bench, video) = pc("beside-together", 700);
    let bench = bench.lanes(2);
    let files = [PICTURE, INPUT].map(|own| bench.file(&format!("cs2/Ace.{own}"), 500));
    let both = Barrier::new(2);
    store.meets(move |asked| {
        if [PICTURE, INPUT].iter().any(|own| asked.object.ends_with(own)) {
            both.wait();
        }
        Act::Serve
    });
    let copy = bench.upload_to(&way(&store), &video);
    assert_whole(&store, &copy, &video);
    for (extension, file) in [PICTURE, INPUT].iter().zip(files) {
        let Recorded { object, stat } = copy.stored(extension).unwrap();
        assert_eq!(*store.object(&object).unwrap(), fs::read(file).unwrap());
        assert_eq!((stat.size.as_bytes(), copy.sent.get(*extension)), (500, Some(&500)));
    }
    let mut asked = calls(&store);
    asked[2..4].sort();
    assert_eq!(asked, ["PUT mp4", "HEAD mp4", "PUT bspinput", "PUT jpg", "PUT json"]);
}

/// A picture that does not go keeps the sidecar here, and nothing else: the input track went, and the next try
/// sends what is missing alone.
#[test]
fn a_file_that_does_not_go_leaves_the_others_where_they_are() {
    for refused in [PICTURE, INPUT] {
        let store = bucket(false);
        let (bench, video) = pc("beside-refused", 700);
        let bench = bench.lanes(2);
        for own in [PICTURE, INPUT] {
            bench.file(&format!("cs2/Ace.{own}"), 500);
        }
        store.meets(move |asked| {
            if asked.method != "PUT" || !asked.object.ends_with(refused) {
                return Act::Serve;
            }
            Act::Answer(Reply::error("403 Forbidden", "AccessDenied"))
        });
        let error = bench.upload_clip(&way(&store), &video).unwrap_err();
        assert!(
            matches!(&error, TransferError::Target(error) if error.is(Problem::KeysRefused)),
            "{error}"
        );
        assert!(!calls(&store).contains(&"PUT json".to_owned()), "{:?}", calls(&store));
        store.meets(|_| Act::Serve);
        let before = calls(&store).len();
        let copy = bench.upload_to(&way(&store), &video);
        assert_whole(&store, &copy, &video);
        assert!([PICTURE, INPUT].iter().all(|own| copy.stored(own).is_some()));
        let mut puts = calls(&store).split_off(before);
        puts.retain(|own| own.starts_with("PUT"));
        assert_eq!(puts, [format!("PUT {refused}"), "PUT json".to_owned()]);
    }
}

/// The answer to a write is lost, or the write itself: the name is the upload's, so what lies there is its own
/// and nothing goes twice, and what is not there goes again. For the video in one piece and in parts, and for
/// the sidecar; also where a key that may not list is told nothing of what is not there.
#[test]
fn a_write_without_an_answer_is_asked_for_under_its_own_name() {
    for (len, extension) in [(700, "mp4"), (3500, "mp4"), (700, "json")] {
        for (is_done, may_list) in [(true, true), (false, true), (false, false)] {
            let store = bucket(true);
            let (bench, video) = pc("once-lost", len);
            let (is_first, there) = (AtomicBool::new(true), store.clone());
            store.meets(move |asked| {
                let is_there = there.object(&asked.object).is_some();
                if asked.method == "HEAD" && !may_list && !is_there {
                    return Act::Answer(Reply::error("403 Forbidden", "AccessDenied"));
                }
                let makes = asked.finishes() || asked.method == "PUT" && asked.part().is_none();
                let is_meant = makes && asked.object.ends_with(extension);
                if !is_meant || !is_first.swap(false, Ordering::SeqCst) {
                    return Act::Serve;
                }
                if is_done { Act::ServeAndHangUp } else { Act::HangUp }
            });
            let copy = bench.upload_to(&way(&store), &video);
            assert_whole(&store, &copy, &video);
            assert_eq!(store.unfinished(), 0, "{len} {extension} {is_done} {may_list}");
        }
    }
}

/// The journal of the build before this one, as it wrote it, of an upload to [`PLAIN`].
fn journal_before(bench: &Bench, video: &Path, upload_id: Option<&str>, version: Option<&str>) {
    let stamp = Source::open(video).unwrap().stamp().unwrap();
    let whole = fs::read(video).unwrap();
    let part = &whole[..whole.len().min(1000)];
    let mut done = serde_json::json!({
        "number": 1, "len": part.len(), "md5": Md5::of(part), "etag": format!("\"{}\"", Md5::of(part)),
    });
    if let Some(version) = version {
        done["version"] = version.into();
    }
    let journal = serde_json::json!({
        "version": 2, "clip": Bench::clip(), "target": Bench::target_id(), "name": "cs2/Ace.mp4",
        "object": PLAIN, "upload_id": upload_id, "part_size": 1000,
        "file_size": stamp.size, "file_modified": stamp.modified,
        "started": 1_794_499_940_000_i64, "checksum": false, "proof": "ahead",
        "parts": [done], "stalled": 0,
    });
    fs::create_dir_all(bench.journal().parent().unwrap()).unwrap();
    fs::write(bench.journal(), journal.to_string()).unwrap();
    assert!(Journal::load(&bench.journal()).is_some(), "it is read");
}

/// Regression: the build before this one took another PC's object with the same bytes for the answer to its
/// own send and wrote its version into the journal. This build recorded that object as the clip's copy, and
/// with the next cut the other PC's only copy went. An upload under a name others may have is not finished,
/// whatever its journal says: what lies there stays, and the clip goes up under a name of its own.
#[test]
fn a_journal_of_the_build_before_gives_nobody_elses_object_away() {
    let store = bucket(true);
    let (bench, video) = pc("once-before", 700);
    store.put(PLAIN, bytes(700));
    let theirs = store.versions(PLAIN);
    journal_before(&bench, &video, None, Some(&theirs[0]));
    let target = way(&store);
    let copy = bench.upload_to(&target, &video);
    assert_whole(&store, &copy, &video);
    assert_ne!(copy.objects.version.as_ref(), theirs.first());
    // The clip is cut, and what was sent goes.
    target.retire(&copy.video()).unwrap();
    assert!(store.object(&copy.object).is_none());
    assert_eq!((store.versions(PLAIN), store.object(PLAIN).unwrap().len()), (theirs, 700));
}

/// The same of an upload in parts: what the target holds of it is given up, and all of it goes again. Also
/// where the key may not give one up. Regression: the clip never went up then, and the sweep that came upon
/// that upload when it was a week old stopped every other one.
#[test]
fn an_upload_in_parts_of_the_build_before_is_given_up_and_begins_again() {
    for may_abort in [true, false] {
        gives_up_the_one_before(may_abort);
    }
}

fn gives_up_the_one_before(may_abort: bool) {
    let store = bucket(false);
    store.meets(move |asked| {
        if may_abort || asked.method != "DELETE" {
            return Act::Serve;
        }
        Act::Answer(Reply::error("403 Forbidden", "AccessDenied"))
    });
    let (bench, video) = pc("once-parts", 3500);
    let target = way(&store);
    let plan = crate::target::ObjectPlan {
        name: PLAIN.to_owned(),
        is_full_name: true,
        size: bsp_model::units::ByteSize::from_bytes(3500),
        part_size: bsp_model::units::ByteSize::from_bytes(1000),
        checksum: false,
        over: None,
    };
    let begun = target.begin(&plan, None).unwrap();
    let first = &fs::read(&video).unwrap()[..1000];
    let (md5, mut body) = (Some(Md5::of(first)), first);
    target
        .send(
            &begun,
            Piece { number: 1, len: 1000, md5, crc64nvme: None, body: &mut body, cut: None },
        )
        .unwrap();
    store.put(PLAIN, b"another PC's".to_vec());
    journal_before(&bench, &video, begun.upload_id.as_deref(), None);
    let copy = bench.upload_to(&target, &video);
    assert_whole(&store, &copy, &video);
    assert_eq!(store.unfinished() == 0, may_abort, "what the build before had begun is given up");
    assert_eq!(*store.object(PLAIN).unwrap(), b"another PC's");
    let parts = store.asked().iter().filter(|asked| asked.part().is_some()).count();
    assert_eq!(parts, 1 + 4, "each part once more");

    let elsewhere = bench.path("another PC");
    fs::create_dir_all(&elsewhere).unwrap();
    let later = bsp_model::time::Clock::wall_now(&bench.clock).as_unix_millis() + 9 * 86_400_000;
    let sweep =
        || sweep_leftovers(&target, &elsewhere, bsp_model::time::WallTime::from_unix_millis(later));
    assert_eq!(sweep(), Ok(0));
    store.meets(|_| Act::Serve);
    assert_eq!((sweep(), store.unfinished()), (Ok(u32::from(!may_abort)), 0));
}

/// Regression: a delete that was on its way for long took the clip another PC had put under the free name
/// meanwhile, with other bytes too. Nobody ever has the name of a deleted clip again.
#[test]
fn a_delete_that_arrives_late_takes_nothing_of_another_pc() {
    for keeps_versions in [false, true] {
        let store = bucket(keeps_versions);
        let ((first, own), (second, other)) = (pc("once-late", 700), pc("once-new", 700));
        let ours = first.upload_to(&way(&store), &own);
        let (second, sent) = (Arc::new(second), Arc::new(Mutex::new(None)));
        let (came, there) = (Arc::clone(&sent), store.clone());
        let (their_pc, their_video) = (Arc::clone(&second), other.clone());
        let sends = move || {
            *came.lock().unwrap() = Some(their_pc.upload_to(&way(&there), &their_video));
        };
        store.at_first(|asked| asked.method == "DELETE", sends);
        way(&store).retire(&ours.video()).unwrap();
        let theirs = sent.lock().unwrap().take().unwrap();
        assert!(store.object(&ours.object).is_none());
        assert_eq!(theirs.etag, ours.etag, "the same bytes");
        assert_whole(&store, &theirs, &other);
        // A program that died before it noted the delete asks for it again.
        let again = way(&store).retire(&ours.video());
        assert!(again.is_ok() || again.is_err_and(|error| error.is(Problem::Missing)));
        assert_whole(&store, &theirs, &other);
    }
}

/// What lies beside the video goes in the place of the one before without a look, in parts too, and is
/// recorded as what this upload made.
#[test]
fn a_changed_file_goes_over_the_one_before_without_a_look() {
    let store = bucket(true);
    let (bench, video) = pc("once-beside", 700);
    let target = way(&store);
    let copy = bench.upload_to(&target, &video);
    let track = bench.file("cs2/Ace.bspinput", 2500);
    fs::write(
        video.with_extension(SIDECAR),
        Bench::sidecar().replace("\"kind\"", "\"title\":\"A\",\"kind\""),
    )
    .unwrap();
    let files = [(INPUT, track), (SIDECAR, video.with_extension(SIDECAR))];
    let upload = BesideUpload {
        clip: Bench::clip(),
        copy: &copy,
        video: &video,
        files: &[INPUT, SIDECAR],
        checksum: false,
    };
    let before = store.asked().len();
    let (now, ended) = bench.with(&target, |transfer| transfer.upload_beside(&upload));
    ended.unwrap();
    let asked = store.asked().split_off(before);
    assert!(asked.iter().all(|own| own.method != "HEAD" && own.method != "GET"));
    for (extension, file) in &files {
        let Recorded { object, stat } = now.stored(extension).unwrap();
        assert_eq!(*store.object(&object).unwrap(), fs::read(file).unwrap());
        assert_eq!(stat.version.as_ref(), store.versions(&object).last());
    }
}

/// Regression: a `200` with the text of an error in the place of the video, as a service or a proxy before it
/// may answer, became the first bytes of a clip that nothing else proves. The read is tried again.
#[test]
fn an_error_in_the_place_of_the_video_never_becomes_a_file() {
    let store = bucket(false);
    let (bench, video) = pc("read-error", 3500);
    let target = way(&store);
    let copy = CloudCopy { verified: false, ..bench.upload_to(&target, &video) };
    let is_first = AtomicBool::new(true);
    store.meets(move |asked| {
        if asked.method == "GET" && is_first.swap(false, Ordering::SeqCst) {
            return Act::Answer(Reply::error("200 OK", "InternalError"));
        }
        Act::Serve
    });
    let back = bench.path("back/Ace.mp4");
    let bringing = Bringing { copy: &copy, dest: &back, map: None, held: None };
    bench.with(&target, |transfer| transfer.download(bringing, &|_, _| {})).unwrap();
    assert_eq!(fs::read(&back).unwrap(), bytes(3500));
}

/// The sweep leaves an upload under a name of this build alone that another PC has on its way.
#[test]
fn a_sweep_leaves_what_is_on_its_way_alone() {
    let store = bucket(false);
    let (bench, video) = pc("once-sweep", 3500);
    let target = way(&store);
    store.meets(|asked| if asked.finishes() { Act::HangUp } else { Act::Serve });
    let (id, journal) = (Bench::target_id(), bench.journal());
    let upload = FileUpload {
        clip: Bench::clip(),
        target: &id,
        path: &video,
        name: "cs2/Ace.mp4",
        journal: &journal,
        checksum: false,
    };
    bench.with(&target, |transfer| transfer.upload_file(&upload)).unwrap_err();
    let elsewhere = bench.path("another PC");
    fs::create_dir_all(&elsewhere).unwrap();
    let now = bsp_model::time::Clock::wall_now(&bench.clock);
    assert_eq!(sweep_leftovers(&target, &elsewhere, now), Ok(0));
    assert_eq!((store.unfinished(), upload_ids(journal.parent().unwrap()).len()), (1, 1));
    store.meets(|_| Act::Serve);
    let copy = bench.upload_to(&target, &video);
    assert_whole(&store, &copy, &video);
    let parts = store.asked().iter().filter(|asked| asked.part().is_some()).count();
    assert_eq!((parts, store.unfinished()), (4, 0), "it went on");
}

/// One try to send the clip at `video` as it lies there.
fn a_try(bench: &Bench, store: &Store, video: &Path) -> Result<CloudCopy, TransferError> {
    let (id, journal) = (Bench::target_id(), bench.journal());
    let upload = ClipUpload {
        clip: Bench::clip(),
        target: &id,
        video,
        recording: false,
        journal: &journal,
        checksum: false,
    };
    bench.with(&way(store), |transfer| transfer.upload_clip(&upload))
}

/// Regression: a bucket with a KMS key as its default encryption did not pass the connection test, and would
/// have refused every clip as damaged: under such a key an `ETag` has the form of an MD5 and is none. A clip
/// goes there from here and from another bucket, and comes back.
#[test]
fn a_bucket_that_seals_what_it_keeps_is_set_up_and_proves_a_clip_by_its_checksum() {
    for len in [700, 3500] {
        let sealed = Store::start(Ways::Keys);
        let found = way(&sealed).check().unwrap();
        assert_eq!((found.stores_crc64nvme, found.proof), (true, Proof::Checksum));
        let target = way_with(&sealed, found.stores_crc64nvme).proving(found.proof);
        let (bench, video) = pc("sealed", len);
        fs::write(video.with_extension(SIDECAR), Bench::sidecar()).unwrap();
        let (id, journal) = (Bench::target_id(), bench.journal());
        let upload = ClipUpload {
            clip: Bench::clip(),
            target: &id,
            video: &video,
            recording: false,
            journal: &journal,
            checksum: found.stores_crc64nvme,
        };
        let copy = bench.with(&target, |transfer| transfer.upload_clip(&upload)).unwrap();
        assert_whole(&sealed, &copy, &video);

        let dest = bench.path("back/Ace.mp4");
        let bringing = Bringing { copy: &copy, dest: &dest, map: None, held: None };
        let came = bench.with(&target, |transfer| transfer.download(bringing, &|_, _| {}));
        assert!(came.unwrap().proven, "{len}");
        assert_eq!(fs::read(&dest).unwrap(), bytes(len));

        let open = bucket(false);
        fs::remove_file(&journal).unwrap();
        let there = bench.upload_to(&way(&open), &video);
        let from = way(&open);
        // Of a clip that is also here, and of one that is not. Then back.
        let moves = |to: &S3Target, like: &CloudCopy, stored: Option<Stored<'_>>| {
            fs::remove_file(&journal).unwrap();
            let moved = bench.with(to, |transfer| {
                let lanes = Arc::clone(&transfer.lanes);
                Transfer { lanes, stored, like: Some(like), ..*transfer }.upload_clip(&upload)
            });
            moved.unwrap()
        };
        assert_whole(&sealed, &moves(&target, &there, None), &video);
        let stored = Some(Stored { at: &from, copy: &there });
        assert_whole(&sealed, &moves(&target, &there, stored), &video);
        let stored = Some(Stored { at: &target, copy: &copy });
        assert_whole(&open, &moves(&from, &copy, stored), &video);
    }
}

/// Nothing but its checksum proves a part in such a bucket, so a test that did not see that is no pass.
#[test]
fn a_bucket_that_seals_what_it_keeps_has_to_prove_an_upload_in_parts() {
    let sealed = Store::start(Ways::Keys);
    sealed.meets(|asked| {
        let begins = asked.method == "POST" && asked.query.contains_key("uploads");
        let refused = || Reply::error("503 Service Unavailable", "ServiceUnavailable");
        if begins { Act::Answer(refused()) } else { Act::Serve }
    });
    let failed = way(&sealed).check().unwrap_err();
    assert!(failed.is(Problem::Busy), "{failed}");
}

/// Regression, seen at Backblaze: a move was stopped while a picture was on its way. The picture was there,
/// nobody had heard so, and the upload that went on sent it once more without a look: the bucket had it
/// twice, and a delete of the recorded one left the other. For each file beside the video, as it was, changed
/// or removed meanwhile.
#[test]
fn what_a_stopped_try_never_heard_of_is_not_there_twice() {
    type Change = fn(&Path);
    let same = |_: &Path| {};
    let other = |file: &Path| fs::write(file, b"changed meanwhile").unwrap();
    let gone = |file: &Path| fs::remove_file(file).unwrap();
    let cases: [(&str, Change); 6] = [
        (PICTURE, same),
        (PICTURE, other),
        (INPUT, same),
        (INPUT, other),
        (INPUT, gone),
        (SIDECAR, same),
    ];
    for (at, (extension, change)) in cases.into_iter().enumerate() {
        let store = bucket(true);
        let (bench, video) = pc("once-unheard", 700);
        fs::write(video.with_extension(PICTURE), b"picture").unwrap();
        fs::write(video.with_extension(SIDECAR), Bench::sidecar()).unwrap();
        bench.file("cs2/Ace.bspinput", 2500);
        let is_over = AtomicBool::new(false);
        store.meets(move |asked| {
            if is_over.load(Ordering::SeqCst) {
                return Act::HangUp;
            }
            let makes = asked.finishes() || asked.method == "PUT" && asked.part().is_none();
            if !makes || !asked.object.ends_with(extension) {
                return Act::Serve;
            }
            is_over.store(true, Ordering::SeqCst);
            Act::ServeAndHangUp
        });
        a_try(&bench, &store, &video).unwrap_err();
        let noted = Journal::load(&bench.journal()).unwrap().objects;
        assert!(!noted.contains_key(extension), "{at}: nobody heard that it went");

        change(&video.with_extension(extension));
        store.meets(|_| Act::Serve);
        let copy = a_try(&bench, &store, &video).unwrap();
        assert_whole(&store, &copy, &video);
        for extension in [PICTURE, INPUT, SIDECAR] {
            let object = copy.sibling(extension).unwrap();
            let here = fs::read(video.with_extension(extension)).ok();
            let there = store.object(&object).map(|own| own.to_vec());
            assert_eq!(there, here, "{at}: {extension} as it is here");
            let count = usize::from(here.is_some());
            assert_eq!(store.versions(&object).len(), count, "{at}: {extension} once");
        }
        assert_eq!(store.unfinished(), 0, "{at}");
    }
}

/// Regression: what the journal named beside the video counted as there. A picture that somebody deleted
/// between two tries of one upload was recorded in a copy that did not have it.
#[test]
fn a_file_that_went_between_two_tries_goes_again() {
    let store = bucket(true);
    let (bench, video) = pc("once-between", 700);
    fs::write(video.with_extension(PICTURE), b"picture").unwrap();
    fs::write(video.with_extension(SIDECAR), Bench::sidecar()).unwrap();
    store.meets(|asked| {
        let is_sidecar = asked.method == "PUT" && asked.object.ends_with(SIDECAR);
        let refused = || Act::Answer(Reply::error("403 Forbidden", "AccessDenied"));
        if is_sidecar { refused() } else { Act::Serve }
    });
    a_try(&bench, &store, &video).unwrap_err();
    let noted = Journal::load(&bench.journal()).unwrap().objects;
    let picture = noted.keys().next().expect("the picture is noted").clone();
    assert_eq!((noted.len(), picture.as_str()), (1, PICTURE));
    let is_picture = |asked: &Asked| asked.method == "PUT" && asked.object.ends_with(PICTURE);
    let sent = store.asked().into_iter().find(is_picture).unwrap().object;
    store.remove(&sent);

    store.meets(|_| Act::Serve);
    let copy = bench.upload_to(&way(&store), &video);
    assert_whole(&store, &copy, &video);
    let stored = copy.stored(PICTURE).expect("the copy names its picture");
    let there = store.object(&stored.object);
    assert_eq!(there.as_deref().map(Vec::as_slice), Some(&b"picture"[..]), "and has it");
}

//! Two PCs that send a clip of one name to one bucket, over every kind of guard.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::super::store::{Act, Asked, Store, Ways};
use super::*;
use crate::secret::S3Keys;
use crate::settings::S3Target as S3Settings;
use crate::transfer::test_support::{Bench, bytes};

const THEIRS: &[u8] = b"the clip of another PC";
const CLIP: &str = "clips/cs2/clip.mp4";

fn place(endpoint: &str) -> S3Settings {
    S3Settings {
        endpoint: endpoint.to_owned(),
        bucket: "bucket".to_owned(),
        prefix: "clips".to_owned(),
        ..S3Settings::default()
    }
}

fn target(endpoint: &str) -> S3Target {
    let keys = S3Keys::new("test-access".to_owned(), "test-secret-0001".to_owned()).unwrap();
    S3Target::new(&place(endpoint), &keys, false).unwrap()
}

#[test]
fn a_service_is_trusted_with_what_it_documents() {
    let of = |endpoint: &str, found: Guard| target(endpoint).guarded_by(found).guard;
    for found in [Guard::OwnName, Guard::Versions, Guard::Condition] {
        assert_eq!(of("https://s3.eu-central-1.amazonaws.com", found), Guard::Condition);
        assert_eq!(of("https://account.r2.cloudflarestorage.com", found), Guard::Condition);
        assert_eq!(of("https://s3.eu-central-003.backblazeb2.com", found), Guard::Versions);
        assert_eq!(of("https://nas.example:9000", found), found);
    }
    assert_eq!(target("https://nas.example:9000").guard, Guard::OwnName, "not tested yet");
}

/// What replaces an object says which one, where the service documents that and nowhere else.
#[test]
fn a_write_names_the_object_it_replaces_where_that_is_documented() {
    let own = RemoteStat { etag: "\"tag\"".to_owned(), ..RemoteStat::default() };
    for (endpoint, takes_it) in [
        ("https://s3.eu-central-1.amazonaws.com", true),
        ("https://account.r2.cloudflarestorage.com", true),
        ("https://s3.eu-central-003.backblazeb2.com", false),
        ("https://nas.example:9000", false),
    ] {
        let target = target(endpoint).guarded_by(Guard::Condition);
        let expected = takes_it.then_some(("if-match", "\"tag\""));
        assert_eq!(condition(&target, Some(&own)), expected, "{endpoint}");
    }
}

/// The connection test tries what a service does that documents nothing, and leaves nothing there.
#[test]
fn the_connection_test_finds_what_guards_an_object() {
    let of = |bend: fn(&Store)| {
        let store = Store::start(Ways::Md5);
        bend(&store);
        let found = target(&store.endpoint()).check().unwrap().guard;
        let left = target(&store.endpoint()).objects().unwrap();
        assert_eq!((left.len(), store.unfinished()), (0, 0), "{found:?}");
        found
    };
    assert_eq!(of(|_| {}), Guard::Condition);
    assert_eq!(of(Store::keep_versions), Guard::Condition);
    assert_eq!(of(Store::takes_no_condition), Guard::OwnName);
    let keeps = |store: &Store| {
        store.keep_versions();
        store.takes_no_condition();
    };
    assert_eq!(of(keeps), Guard::Versions);
}

/// Regression: a `PutObject` and the end of an upload in parts put an object in the place of whatever
/// had the name, a clip of another PC for one, before anything of the new one was proven. What is there
/// stays, whether it was there before or comes right before the write.
#[test]
fn a_clip_of_another_pc_stays_whatever_guards_it() {
    for guard in [Guard::OwnName, Guard::Versions, Guard::Condition] {
        for (len, comes_between) in [(800, false), (800, true), (3500, false), (3500, true)] {
            let store = Store::start(Ways::Md5);
            if guard == Guard::Versions {
                store.keep_versions();
            }
            if guard != Guard::Condition {
                store.takes_no_condition();
            }
            let name = format!("{guard:?}, {len} bytes, in between: {comes_between}");
            let came = AtomicBool::new(!comes_between);
            if !comes_between {
                store.put(CLIP, THEIRS.to_vec());
            }
            let other = store.clone();
            store.meets(move |asked| {
                // What a look right before the write sees, where there is one.
                let is_write = asked.method == "PUT" || asked.finishes();
                let is_look = asked.method == "HEAD" && asked.object == CLIP;
                let is_whole = asked.finishes() || !asked.query.contains_key("uploadId");
                let is_moment = if guard == Guard::Condition { is_write } else { is_look };
                if is_moment && is_whole && !came.swap(true, Ordering::SeqCst) {
                    other.put(CLIP, THEIRS.to_vec());
                }
                Act::Serve
            });
            let bench = Bench::new("guarded");
            let copy = bench.upload_to(
                &target(&store.endpoint()).guarded_by(guard),
                &bench.file("cs2/clip.mp4", len),
            );
            assert!(copy.verified, "{name}");
            let is_free = guard == Guard::OwnName && comes_between;
            let theirs = store.object(CLIP).map(|own| own.to_vec());
            assert_eq!(theirs, (!is_free).then(|| THEIRS.to_vec()), "{name}");
            let own = store.object(&copy.object).unwrap();
            assert!(*own == bytes(len), "{name}: {}", copy.object);
            let expected =
                if guard == Guard::OwnName { "clips/cs2/clip (" } else { "clips/cs2/clip (2)" };
            assert!(copy.object.starts_with(expected), "{name}: {}", copy.object);
            assert_eq!(store.unfinished(), 0, "{name}");
            let asked = store.asked();
            let has = |header: &str| asked.iter().any(|own: &Asked| own.header(header).is_some());
            assert_eq!(has("if-none-match"), guard == Guard::Condition, "{name}");
            // Seen before anything was written over it, not taken back after.
            let writes =
                |own: &Asked| own.finishes() || own.method == "PUT" && own.part().is_none();
            let over_it = asked.iter().any(|own| own.object == CLIP && writes(own));
            assert!(guard != Guard::Versions || !over_it, "{name}");
        }
    }
}

/// Regression: between the last look at a name and the write another PC can take it. A service without
/// conditions hides its video behind the new one, and one that keeps the last version only deletes it a day
/// later. The new one is seen to lie over it and goes again, by its version alone, and the clip gets the next
/// name. Versions that were deleted before are nobody's.
#[test]
fn a_video_that_lies_over_somebody_elses_is_taken_back() {
    for (len, was_deleted) in [(800, false), (3500, false), (800, true), (3500, true)] {
        let store = Store::start(Ways::Md5);
        store.keep_versions();
        store.takes_no_condition();
        let target = target(&store.endpoint()).guarded_by(Guard::Versions);
        if was_deleted {
            store.put(CLIP, THEIRS.to_vec());
            store.hide(CLIP);
        }
        let (came, other) = (AtomicBool::new(was_deleted), store.clone());
        store.meets(move |asked| {
            let is_write = asked.finishes() || asked.method == "PUT" && asked.part().is_none();
            if is_write && asked.object == CLIP && !came.swap(true, Ordering::SeqCst) {
                other.put(CLIP, THEIRS.to_vec());
            }
            Act::Serve
        });
        let bench = Bench::new("covered");
        let copy = bench.upload_to(&target, &bench.file("cs2/clip.mp4", len));
        let name = format!("{len} bytes, deleted before: {was_deleted}");
        assert!(copy.verified, "{name}");
        if was_deleted {
            assert_eq!((copy.object.as_str(), store.versions(CLIP).len()), (CLIP, 3), "{name}");
            continue;
        }
        assert_eq!(copy.object, "clips/cs2/clip (2).mp4", "{name}");
        assert!(*store.object(&copy.object).unwrap() == bytes(len), "{name}");
        assert_eq!(*store.object(CLIP).unwrap(), *THEIRS, "{name}: it has its name again");
        assert_eq!(store.versions(CLIP).len(), 1, "{name}: and nothing lies over it");
    }
}

/// An upload of an earlier build goes on under the name it had, which anybody may give: what came
/// there meanwhile stays, also at a service where a new one gets a name of its own.
#[test]
fn an_upload_that_goes_on_replaces_nothing() {
    for guard in [Guard::OwnName, Guard::Versions, Guard::Condition] {
        let store = Store::start(Ways::Md5);
        if guard != Guard::Condition {
            store.takes_no_condition();
        }
        let is_refused = AtomicBool::new(false);
        store.meets(move |asked| {
            if asked.part() == Some(3) && !is_refused.swap(true, Ordering::SeqCst) {
                let refused = super::super::store::Reply::error("403 Forbidden", "AccessDenied");
                return Act::Answer(refused);
            }
            Act::Serve
        });
        let bench = Bench::new("goes-on-guarded");
        let video = bench.file("cs2/clip.mp4", 3500);
        let of = |guard: Guard| target(&store.endpoint()).guarded_by(guard);
        // A name without a mark, as before.
        assert!(bench.upload(&of(Guard::Versions), &video, false).is_err(), "{guard:?}");
        assert_eq!(store.unfinished(), 1, "{guard:?}");
        store.put(CLIP, THEIRS.to_vec());
        let copy = bench.upload_to(&of(guard), &video);
        assert_eq!(*store.object(CLIP).unwrap(), *THEIRS, "{guard:?}");
        assert!(*store.object(&copy.object).unwrap() == bytes(3500), "{guard:?}");
        assert_eq!(store.unfinished(), 0, "{guard:?}");
    }
}

/// Regression: a file beside a video went up without a look at its name, however long the video took. What
/// another program put there meanwhile was hidden behind it, and a bucket that keeps the last version
/// only deletes that a day later. It is seen before anything is written, and the clip goes under
/// another name as a whole.
#[test]
fn a_file_beside_a_video_covers_nothing_that_came_while_the_video_went() {
    for guard in [Guard::Versions, Guard::Condition] {
        let store = Store::start(Ways::Md5);
        store.keep_versions();
        if guard == Guard::Versions {
            store.takes_no_condition();
        }
        let sidecar = CLIP.replace("mp4", "json");
        let (there, other) = (sidecar.clone(), store.clone());
        let came = AtomicBool::new(false);
        store.meets(move |asked| {
            if asked.part() == Some(2) && !came.swap(true, Ordering::SeqCst) {
                other.put(&there, THEIRS.to_vec());
            }
            Act::Serve
        });
        let bench = Bench::new("beside-guarded");
        let video = bench.file("cs2/clip.mp4", 3500);
        let copy = bench.upload_to(&target(&store.endpoint()).guarded_by(guard), &video);
        assert_eq!((copy.object.as_str(), copy.verified), ("clips/cs2/clip (2).mp4", true));
        assert_eq!(*store.object(&sidecar).unwrap(), *THEIRS, "{guard:?}");
        let written = |own: &Asked| {
            own.object == sidecar && own.method == "PUT" && own.header("if-none-match").is_none()
        };
        assert!(!store.asked().iter().any(written), "{guard:?}: nothing went over it");
    }
}

/// Regression: Amazon S3 says so when somebody else writes the name at the very moment, and the parts are
/// of no use to it any more. The clip was put aside as one it does not take. It goes up once more, from
/// its first part, and whoever has the name by then keeps it.
#[test]
fn a_clip_whose_name_is_written_at_this_very_moment_begins_again() {
    for (len, has_come) in [(800, false), (800, true), (3500, false), (3500, true)] {
        let store = Store::start(Ways::Md5);
        let is_told = AtomicBool::new(false);
        let other = store.clone();
        store.meets(move |asked| {
            let is_write = asked.finishes() || asked.method == "PUT" && asked.part().is_none();
            if !is_write || is_told.swap(true, Ordering::SeqCst) {
                return Act::Serve;
            }
            if has_come {
                other.put(CLIP, THEIRS.to_vec());
            }
            let conflict =
                super::super::store::Reply::error("409 Conflict", "ConditionalRequestConflict");
            Act::Answer(conflict)
        });
        let bench = Bench::new("conflict");
        let video = bench.file("cs2/clip.mp4", len);
        let copy = bench.upload_to(&target(&store.endpoint()).guarded_by(Guard::Condition), &video);
        let name = if has_come { "clips/cs2/clip (2).mp4" } else { CLIP };
        assert_eq!((copy.object.as_str(), copy.verified), (name, true), "{len} bytes");
        assert!(*store.object(name).unwrap() == bytes(len), "{len} bytes");
        assert_eq!(store.unfinished(), 0, "{len} bytes");
        assert!(!has_come || *store.object(CLIP).unwrap() == *THEIRS, "{len} bytes");
    }
}

/// The answer to a write was lost. Whose the video is that lies there now nobody can tell, so it stays and
/// the clip goes up once more under the next name. A file beside it that holds the very bytes is the clip's
/// and does not go again, also where a service that only keeps versions would take it.
#[test]
fn a_video_that_was_not_answered_goes_once_more_beside_the_one_there() {
    for guard in [Guard::Versions, Guard::Condition] {
        let store = Store::start(Ways::Md5);
        if guard == Guard::Versions {
            store.keep_versions();
            store.takes_no_condition();
        }
        let (finishes, is_told) = (AtomicUsize::new(0), AtomicBool::new(false));
        store.meets(move |asked| {
            let is_sidecar =
                asked.method == "PUT" && asked.object.rsplit('.').next() == Some("json");
            let before = if asked.finishes() { finishes.fetch_add(1, Ordering::SeqCst) } else { 9 };
            if before == 1 && guard == Guard::Condition {
                let taken = super::super::store::Reply::error("412 Precondition Failed", "Taken");
                return Act::Answer(taken);
            }
            let is_lost = before == 0 || is_sidecar && !is_told.swap(true, Ordering::SeqCst);
            if is_lost { Act::ServeAndHangUp } else { Act::Serve }
        });
        let bench = Bench::new("unanswered");
        let target = target(&store.endpoint()).guarded_by(guard);
        let copy = bench.upload_to(&target, &bench.file("cs2/clip.mp4", 3500));
        let next = "clips/cs2/clip (2).mp4";
        assert_eq!((copy.object.as_str(), copy.verified), (next, true), "{guard:?}");
        assert!([CLIP, next].iter().all(|own| *store.object(own).unwrap() == bytes(3500)));
        let sidecars = store.asked();
        let sidecars = sidecars.iter().filter(|own| own.method == "PUT" && own.part().is_none());
        assert_eq!(sidecars.count(), 1, "{guard:?}: it does not go again");
        assert_eq!(target.objects().unwrap().len(), 3, "{guard:?}");
    }
}

/// A key that may not list the bucket still uploads, under a name nobody else gives.
#[test]
fn a_key_that_may_not_list_gets_a_name_of_its_own() {
    let store = Store::start(Ways::Md5);
    store.meets(|asked| {
        let lists = asked.query.contains_key("list-type");
        let refused = super::super::store::Reply::error("403 Forbidden", "AccessDenied");
        if lists { Act::Answer(refused) } else { Act::Serve }
    });
    let target = target(&store.endpoint()).guarded_by(Guard::Condition);
    let name = target.free_name("cs2/clip.mp4").unwrap();
    assert!(name.starts_with("clips/cs2/clip (") && name.ends_with(").mp4"), "{name}");
}

/// What a file replaces is told with the write where the service documents that, and else looked at
/// right before.
#[test]
fn a_file_goes_in_the_place_of_the_one_that_is_meant() {
    for guard in [Guard::OwnName, Guard::Versions, Guard::Condition] {
        let store = Store::start(Ways::Md5);
        let target = target(&store.endpoint()).guarded_by(guard);
        let put = |bytes: &[u8], over: Option<&Recorded>| {
            let plan = ObjectPlan {
                name: "clips/cs2/clip.json".to_owned(),
                is_full_name: true,
                size: ByteSize::from_bytes(bytes.len() as u64),
                part_size: ByteSize::from_bytes(1000),
                checksum: false,
                over: over.map(|own| own.stat.clone()),
            };
            let session = target.begin(&plan, None).unwrap();
            let mut body = bytes;
            let (len, md5) = (bytes.len() as u64, Some(Md5::of(bytes)));
            let piece = Piece { number: 1, len, md5, crc64nvme: None, body: &mut body };
            let sent = target.send(&session, piece)?;
            let stat = RemoteStat { size: plan.size, etag: sent.etag, ..RemoteStat::default() };
            Ok::<_, TargetError>(Recorded { object: plan.name, stat })
        };
        let first = put(b"one", None).unwrap();
        let second = put(b"two", Some(&first)).unwrap();
        assert_eq!(put(b"three", Some(&first)).unwrap_err().problem, Problem::Taken, "{guard:?}");
        assert_eq!(*store.object("clips/cs2/clip.json").unwrap(), b"two");
        store.meets(|_| Act::Serve);
        target.delete(&second).unwrap();
        assert_eq!(put(b"three", Some(&second)).unwrap_err().problem, Problem::Missing);
    }
}

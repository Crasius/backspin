//! What a delete takes from a bucket two PCs write to, with versions and without.

use super::super::store::{Act, Store, Ways};
use super::*;
use crate::secret::S3Keys;
use crate::settings::S3Target as S3Settings;
use crate::target::{Problem, RemoteRef, RemoteStat, Target as _};

const CLIP: &str = "clips/cs2/a.mp4";

/// A bucket, and one PC's way to it.
fn bucket(keeps_versions: bool) -> (Store, S3Target) {
    let store = Store::start(Ways::Md5);
    if keeps_versions {
        store.keep_versions();
    }
    let place = S3Settings {
        endpoint: store.endpoint(),
        bucket: "bucket".to_owned(),
        prefix: "clips".to_owned(),
        ..S3Settings::default()
    };
    let keys = S3Keys::new("test-access".to_owned(), "test-secret-0001".to_owned()).unwrap();
    let target = S3Target::new(&place, &keys, false).unwrap();
    (store, target)
}

/// Puts `bytes` under the clip's name, as any PC does; what its copy records.
fn sent(store: &Store, target: &S3Target, bytes: &[u8]) -> Recorded {
    store.put(CLIP, bytes.to_vec());
    let stat = target.stat(&RemoteRef::named(CLIP.to_owned())).unwrap();
    Recorded { object: CLIP.to_owned(), stat }
}

fn delete(target: &S3Target, own: &Recorded) -> Result<(), TargetError> {
    target.delete(own)
}

fn deletes(store: &Store) -> usize {
    store.asked().iter().filter(|asked| asked.method == "DELETE").count()
}

/// Regression: a delete took the recorded version and all before it, and the markers. Of two PCs
/// that wrote under one name each takes its own, whoever wrote or deletes first, also when both
/// wrote the same bytes.
#[test]
fn a_delete_takes_the_recorded_version_and_leaves_every_other_one() {
    let (store, target) = bucket(true);
    let first = sent(&store, &target, b"one");
    let theirs = sent(&store, &target, b"two");
    let newest = sent(&store, &target, b"three");
    delete(&target, &newest).unwrap();
    assert_eq!(store.versions(CLIP), ["v1", "v2"], "what came before is another PC's");
    assert_eq!(target.stat(&RemoteRef::named(CLIP.to_owned())).unwrap(), theirs.stat);
    delete(&target, &first).unwrap();
    assert_eq!(store.versions(CLIP), ["v2"], "what came after too");

    let same = sent(&store, &target, b"two");
    assert_eq!(same.stat.etag, theirs.stat.etag);
    delete(&target, &theirs).unwrap();
    assert_eq!(store.versions(CLIP), ["v4"], "the same bytes, and still not the same object");
}

/// Another PC deleted by name since: its marker stays, and the bytes behind it are gone.
#[test]
fn a_delete_marker_stays_where_it_is() {
    let (store, target) = bucket(true);
    let own = sent(&store, &target, b"one");
    delete_one(&target, CLIP, &By::Name).unwrap();
    assert_eq!(store.versions(CLIP), ["v1", "v2"]);
    delete(&target, &own).unwrap();
    assert_eq!(store.versions(CLIP), ["v2"]);
}

/// A record from before versions were noted: what is there now goes when it is the recorded object,
/// as the version it is, and else nothing does.
#[test]
fn a_record_without_a_version_is_held_against_what_is_there() {
    let (store, target) = bucket(true);
    let mut own = sent(&store, &target, b"one");
    own.stat.version = None;
    let theirs = sent(&store, &target, b"two");
    assert_eq!(delete(&target, &own).unwrap_err().problem, Problem::Replaced);
    assert_eq!((store.versions(CLIP), deletes(&store)), (vec!["v1".into(), "v2".into()], 0));
    delete(&target, &theirs).unwrap();
    delete(&target, &own).unwrap();
    assert_eq!(store.versions(CLIP), [""; 0], "and no marker is left");
}

/// Without versions the object has to be the recorded one in everything the bucket says of it, and
/// one that is gone is not asked to go.
#[test]
fn a_bucket_without_versions_gives_up_the_recorded_object_alone() {
    let (store, target) = bucket(false);
    let own = sent(&store, &target, b"one");
    let mut longer = own.clone();
    longer.stat.size = bsp_model::units::ByteSize::from_bytes(4);
    assert_eq!(delete(&target, &longer).unwrap_err().problem, Problem::Replaced);
    let theirs = sent(&store, &target, b"two");
    assert_eq!(delete(&target, &own).unwrap_err().problem, Problem::Replaced);
    assert_eq!((store.object(CLIP).unwrap().as_slice(), deletes(&store)), (&b"two"[..], 0));
    delete(&target, &theirs).unwrap();
    assert!(store.object(CLIP).is_none());
    assert_eq!(delete(&target, &theirs).unwrap_err().problem, Problem::Missing);
    assert_eq!(deletes(&store), 1, "nothing is asked for what is not there");
}

/// Where the service takes the `ETag` as a condition, an object that comes between the look and the
/// delete stays.
#[test]
fn an_object_that_comes_after_the_look_is_refused_by_its_tag() {
    let (store, target) = bucket(false);
    let own = sent(&store, &target, b"one");
    store.meets({
        let store = store.clone();
        move |asked| {
            if asked.method == "DELETE" {
                store.put(CLIP, b"two".to_vec());
            }
            Act::Serve
        }
    });
    let refused = delete_one(&target, CLIP, &By::Tag(&own.stat.etag)).unwrap_err();
    assert_eq!(refused.problem, Problem::Replaced);
    assert_eq!(store.object(CLIP).unwrap().as_slice(), b"two");
}

/// Under a name that was given once whatever lies there is the upload's: the object goes though its record
/// says other sums or no version, and by its version where there is one. What has another name stays until
/// the user deletes it.
#[test]
fn under_a_name_that_was_given_once_nothing_is_compared() {
    const ONCE: &str = "clips/cs2/a (x0123456789abcdef).mp4";
    for keeps_versions in [false, true] {
        for by_itself in [false, true] {
            let (store, target) = bucket(keeps_versions);
            store.put(ONCE, b"one".to_vec());
            let etag = "\"what another service said\"".to_owned();
            let stat = RemoteStat { etag, ..RemoteStat::default() };
            let own = Recorded { object: ONCE.to_owned(), stat };
            assert!(target.retires(ONCE) && !target.retires(CLIP));
            if by_itself { target.retire(&own) } else { target.delete(&own) }.unwrap();
            assert_eq!((store.object(ONCE), store.versions(ONCE)), (None, Vec::new()));
            assert_eq!(target.delete(&own).unwrap_err().problem, Problem::Missing);
            assert_eq!(deletes(&store), 1);
        }
    }
}

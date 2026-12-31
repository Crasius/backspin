//! What a move of clips relies on about names and versions, held against the bucket of the live check
//! (`super`): a name that is given once has one object, ever, and a copy that somebody hid or laid another
//! one over is not taken for the recorded one.

use bsp_cloud::journal;
use bsp_cloud::target::s3::S3Target;
use bsp_cloud::target::{Recorded, RemoteRef, Target as _};

use super::Watched;
use super::raw::Version;
use super::rig::Rig;

const SOUND: &str = "the test's own files and names are sound";
const PART: u64 = 5 << 20;

/// Uploads `len` bytes as the clip `name` and says what a sidecar would record of it.
fn sent(rig: &Rig, target: &S3Target, name: &str, len: usize) -> Recorded {
    let video = rig.file(&format!("cs2/{name}.mp4"), len);
    let metered = Watched::new(target);
    let uploaded = rig.live.hold("an upload", rig.upload(&metered, &video, PART));
    journal::remove(&rig.journal(name)).expect(SOUND);
    let stat = rig.live.hold("HeadObject", metered.stat(&uploaded.remote));
    Recorded { object: uploaded.remote.object, stat }
}

fn versions(rig: &Rig, object: &str) -> Vec<Version> {
    rig.live.hold("listing the versions", rig.live.raw().versions(object))
}

/// Two uploads of a clip of one name, as from two PCs, get two names, and each has one object.
#[test]
#[ignore = "net: b2 live"]
fn net_b2_2_a_name_that_is_given_once_has_one_object() {
    let rig = Rig::new("once");
    let target = rig.target();
    let own = [sent(&rig, &target, "twice", 100_000), sent(&rig, &target, "twice", 100_000)];
    let marked = own.iter().filter(|own| target.is_once(&own.object)).count();
    let one_each = own.iter().all(|own| {
        let there = versions(&rig, &own.object);
        there.len() == 1 && !there[0].marker && Some(&there[0].id) == own.stat.version.as_ref()
    });
    rig.say(format!(
        "two uploads of a clip of one name: {marked} of 2 names are given once, they differ: {}, each \
         has one version and it is the recorded one: {one_each}",
        own[0].object != own[1].object
    ));
    rig.end();
    assert!(marked == 2 && own[0].object != own[1].object && one_each);
}

/// A copy counts only while it is the newest of its name: not under a delete marker, not under another
/// object, and again once the marker is gone. A delete takes the recorded version and leaves the other one.
#[test]
#[ignore = "net: b2 live"]
fn net_b2_3_a_hidden_version_is_recognised() {
    let rig = Rig::new("hidden");
    let (live, target, raw) = (rig.live, rig.target(), rig.live.raw());
    let own = sent(&rig, &target, "hidden", 100_000);
    let is_held = |when: &str| {
        let held = live.hold(when, target.hold(&own)).is_some();
        rig.say(format!("{when}: the recorded copy counts: {held}"));
        held
    };
    let before = is_held("after the upload");

    let hidden = raw.hide(&own.object);
    rig.say(format!("DeleteObject without a version: {}", hidden.outcome()));
    let under_a_marker = is_held("under a delete marker");
    let there = versions(&rig, &own.object);
    let markers: Vec<_> = there.iter().filter(|own| own.marker).collect();
    let gone = markers.iter().all(|marker| raw.delete_version(&marker.key, &marker.id).ok());
    let after = is_held("once the marker is gone");

    let other = rig.file("cs2/other.mp4", 60_000);
    rig.replace(&Watched::new(&target), &own.object, &other);
    let under_another = is_held("under another object");
    live.hold("deleting the recorded version", target.delete(&own));
    let left = versions(&rig, &own.object);
    let is_other = left.len() == 1 && !left[0].marker && left[0].size == 60_000;
    let now = live.seen("HeadObject", target.stat(&RemoteRef::named(own.object.clone())));
    rig.say(format!(
        "{} marker(s) of {} versions, taken away again: {gone}; after the delete of the recorded \
         version the other object alone is left: {is_other}, and it is what the name shows: {}",
        markers.len(),
        there.len(),
        now.is_some_and(|now| now.size.as_bytes() == 60_000)
    ));
    rig.end();
    assert!(before && after, "it counts while it is the newest");
    assert!(!under_a_marker && !under_another, "and under nothing else");
    assert!(is_other, "a delete takes the version it names alone");
}

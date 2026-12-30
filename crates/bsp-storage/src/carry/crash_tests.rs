//! A move whose program ends at any point (`super::way`, The order of a clip): no clip is lost, the next
//! program goes on, and nothing is sent twice but what was open.
//!
//! A program of its own carries 48 clips at once between two buckets. One of the buckets holds the answer
//! to a request the test names, and the program is ended right then, so every other clip is wherever it
//! is at that moment.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::{Command, Stdio};

use bsp_cloud::CloudCopy;
use bsp_cloud::target::names;
use bsp_cloud::target::s3::hollow::{Hold, Setup};
use bsp_cloud::verify::bare_etag;
use bsp_model::units::ByteSize;
use bsp_store::library::clip_move::on_the_way;
use bsp_store::library::clip_move::order::Stand;
use bsp_store::library::read_listed;

use super::rig::{Rig, addon, bucket, still, tools};
use super::{Carrier, count};

/// What the program carries: `<folder>|<bucket X>|<bucket Y>|<how X deletes, "many" or "one">`.
const CARRIES: &str = "BSP_CARRY";
const PART: u64 = 64 << 10;
const CLIPS: u64 = 48;

/// The length of the clip `at`: of one piece to six.
const fn len_of(at: u64) -> u64 {
    PART / 2 + PART * (at % 6) + at
}

#[test]
#[ignore = "the program that is ended in the test beside it; it starts it"]
fn carries_until_it_is_ended() {
    let Ok(what) = std::env::var(CARRIES) else { return };
    let own: Vec<&str> = what.split('|').collect();
    let [dir, x, y, deletes] = *own else { panic!("{what}") };
    let how = (still(), Box::new(|_shown| {}) as _);
    let tools = tools((Path::new(dir), deletes == "many"), [x, y], how);
    Carrier::cut_in(tools, ByteSize::from_bytes(PART)).rest();
}

/// Files of somebody else at both places: under the names of the clip 3 and of what it once left beside
/// its video, and one with a name like those a move gives.
const THEIRS: [&str; 4] = [
    "cs2/clip 3.leaving",
    "cs2/clip 3.txt",
    "cs2/clip 300.mp4",
    "cs2/clip 4 (x00000000000000ff).mp4",
];

/// The objects of the bucket at `endpoint` but [`THEIRS`], each with its length and the sum of its bytes.
/// Theirs are all there, as they were.
fn there(endpoint: &str) -> BTreeMap<String, (u64, String)> {
    let objects = bucket(endpoint).objects().unwrap();
    let all =
        objects.into_iter().map(|own| (own.object, (own.size.as_bytes(), bare_etag(&own.etag))));
    let (theirs, own): (BTreeMap<_, _>, _) = all.partition(|(name, _)| THEIRS.contains(&&**name));
    let lens: Vec<_> = theirs.iter().map(|(name, (len, _))| (name.as_str(), *len)).collect();
    let as_laid: Vec<_> = (0..).zip(THEIRS).map(|(at, name)| (name, their_len(at))).collect();
    assert_eq!(lens, as_laid, "what is not the move's own stays");
    own
}

/// The length of [`THEIRS`]' file `at`.
const fn their_len(at: u64) -> u64 {
    100 + at
}

/// Ends the program at the request `hold` of the bucket X or Y, which deletes `many` objects with one
/// call or not, and has the next one go on.
fn crashes(name: &str, many: bool, (is_x, hold): (bool, Hold)) {
    let holds = Setup { holds: Some(hold), ..Setup::default() };
    let usual = Setup::default();
    let setups = if is_x { (&holds, &usual) } else { (&usual, &holds) };
    let lens: Vec<u64> = (0..CLIPS).map(len_of).collect();
    let rig = Rig::new(name, setups, (&lens, PART));
    let how = || (still(), Box::new(|_shown| {}) as _);
    for place in [&rig.x, &rig.y] {
        for (at, name) in (0..).zip(THEIRS) {
            place.lay("clips", name, (their_len(at), PART));
        }
    }
    let file = rig.tools(many, how()).paths.clip_move_file();
    bsp_store::library::clip_move::order::save(&file, Some(&rig.order())).unwrap();
    let mut program = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "carry::crash_tests::carries_until_it_is_ended"])
        .env(
            CARRIES,
            [
                rig.dir.display().to_string().as_str(),
                rig.x.endpoint(),
                rig.y.endpoint(),
                if many { "many" } else { "one" },
            ]
            .join("|"),
        )
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let one = if is_x { &rig.x } else { &rig.y };
    one.holds();
    program.kill().unwrap();
    program.wait().unwrap();

    let (x, y) = (there(rig.x.endpoint()), there(rig.y.endpoint()));
    for (_, copy) in &rig.clips {
        // X's cut goes on in Y, so the same bytes have the same sum there.
        let video = (copy.size.as_bytes(), bare_etag(&copy.etag));
        let is_whole = x.get(&copy.object) == Some(&video) || y.values().any(|own| *own == video);
        assert!(is_whole, "{name}: {} is lost", copy.object);
    }
    assert!(!on_the_way(&file).is_empty(), "{name}: the move is not over");

    let carrier = Carrier::cut_in(rig.tools(many, how()), ByteSize::from_bytes(PART));
    carrier.rest();
    let shown = carrier.shown().unwrap();
    assert_eq!(
        (shown.done, shown.failed.as_slice(), shown.stand),
        (CLIPS, [].as_slice(), Stand::Ended),
        "{name}"
    );
    is_moved(&rig, name);
}

/// Every clip is in Y alone and once, and little was sent twice.
fn is_moved(rig: &Rig, name: &str) {
    let (x, y) = (there(rig.x.endpoint()), there(rig.y.endpoint()));
    assert_eq!(x.len(), 0, "{name}: {x:?}");
    let own: BTreeSet<String> = rig
        .clips
        .iter()
        .flat_map(|(_, copy)| {
            let stem = copy.object.trim_end_matches(".mp4");
            ["jpg", "json", "mp4"].map(|extension| format!("{stem}.{extension}"))
        })
        .collect();
    assert_eq!(y.len(), own.len(), "{name}: {y:?}");
    assert_eq!(y.keys().map(|own| names::bare(own)).collect::<BTreeSet<_>>(), own, "{name}");
    for (id, copy) in &rig.clips {
        let sidecar = read_listed(&rig.video(copy)).unwrap().sidecar;
        let new = sidecar.copies.iter().find_map(|own| CloudCopy::of_addon(own, "y")).unwrap();
        let video = (copy.size.as_bytes(), bare_etag(&copy.etag));
        assert_eq!(y.get(&new.object), Some(&video), "{name}: {id}");
        assert_eq!(bare_etag(&new.etag), video.1, "{name}: {id}");
        let held: Vec<_> =
            sidecar.copies.iter().map(|own| (own.addon.as_str(), own.stands_for_video)).collect();
        assert_eq!(held, [("y", true)], "{name}: {id}");
        assert_eq!(sidecar.moved_from, [addon("x")], "{name}: {id}");
    }
    let journals = std::fs::read_dir(rig.dir.join("journals/y")).unwrap();
    // A write that the end of the program cut off leaves a file nobody reads.
    let journals = journals.flatten().map(|own| own.file_name().to_string_lossy().into_owned());
    let journals: Vec<_> = journals.filter(|own| !own.starts_with('.')).collect();
    assert_eq!(journals.len(), 0, "{name}: {journals:?}");
    let counts = rig.y.counts();
    let (parts, open) = (counts.requests["part"], u64::try_from(count::FIRST).unwrap());
    let needed: u64 = (0..CLIPS).map(|at| len_of(at).div_ceil(PART)).filter(|own| *own > 1).sum();
    assert!((needed..=needed + open).contains(&parts), "{name}: {parts} parts for {needed}");
    let needed = CLIPS * 2 + (0..CLIPS).map(|at| u64::from(len_of(at) <= PART)).sum::<u64>();
    let puts = counts.requests["put"];
    assert!((needed..=needed + CLIPS).contains(&puts), "{name}: {puts} small ones for {needed}");
    assert!(counts.unfinished <= CLIPS, "{name}: {} are left", counts.unfinished);
}

#[test]
fn a_program_that_ends_at_any_point_loses_no_clip_and_sends_little_twice() {
    let hold = |kind: &str, name: &str, at: u64, is_done: bool| {
        let (kind, name) = (kind.to_owned(), name.to_owned());
        Hold { kind, name, at, is_done }
    };
    let deletes = [
        ("before a delete", (true, hold("delete", "", 20, false))),
        ("a video that left", (true, hold("delete", ".mp4", 10, true))),
        ("a picture that left", (true, hold("delete", ".jpg", 10, true))),
        ("a sidecar that left", (true, hold("delete", ".json", 10, true))),
    ];
    for (name, point) in deletes {
        crashes(name, false, point);
    }
    let points = [
        ("begun", (false, hold("begin", "", 20, true))),
        ("a part", (false, hold("part", "", 70, true))),
        ("a whole video", (false, hold("put", ".mp4", 5, true))),
        ("finished", (false, hold("finish", "", 20, true))),
        ("a picture", (false, hold("put", ".jpg", 24, true))),
        ("the sidecar", (false, hold("put", ".json", 24, true))),
        // The first clip leaves alone, with one call for its video and one for the rest.
        ("before the first delete", (true, hold("deletes", "", 1, false))),
        ("before the delete of many", (true, hold("deletes", "", 3, false))),
        ("the delete of many", (true, hold("deletes", "", 3, true))),
        ("what lies beside them", (true, hold("deletes", "", 4, true))),
    ];
    for (name, point) in points {
        crashes(name, true, point);
    }
}

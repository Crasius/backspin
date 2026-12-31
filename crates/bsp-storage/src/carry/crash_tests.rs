//! A move whose program ends at any point (`super::way`, The order of a clip): no clip is lost, the next
//! program goes on, and nothing is sent twice but what was open.
//!
//! A program of its own carries 48 clips at once between two buckets, or from one to a share. One of the
//! buckets holds the answer to a request the test names, and the program is ended right then, so every other
//! clip is wherever it is at that moment. What only the journal of an upload knows then, and the places that
//! name their objects, are `super::whole_tests`'.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::{Command, Stdio};

use bsp_cloud::CloudCopy;
use bsp_cloud::beside::{INPUT, PICTURE, SIDECAR, digest};
use bsp_cloud::target::s3::hollow::{Hold, Setup};
use bsp_cloud::target::share::ShareTarget;
use bsp_cloud::target::{Target, names, read_whole};
use bsp_cloud::verify::{Md5, bare_etag, expected_etag};
use bsp_model::clip::Sidecar;
use bsp_model::units::ByteSize;
use bsp_store::library::clip_move::on_the_way;
use bsp_store::library::clip_move::order::Stand;
use bsp_store::library::read_listed;

use super::rig::{Rig, addon, bucket, still, tools};
use super::{Carrier, Tools};

/// What the program carries: `<folder>|<bucket X>|<bucket or share Y>|<how X deletes, "many" or "one">`.
const CARRIES: &str = "BSP_CARRY";
const PART: u64 = 64 << 10;
const CLIPS: u64 = 48;

/// Parts of the longest clip.
const MOST_PARTS: u64 = 6;
/// A clip's files.
const FILES: [&str; 4] = ["mp4", PICTURE, INPUT, SIDECAR];

/// The length of the clip `at`: of one piece to [`MOST_PARTS`].
const fn len_of(at: u64) -> u64 {
    PART / 2 + PART * (at % MOST_PARTS) + at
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

/// The objects of the place at `endpoint`, a bucket's address or a share's folder, each with its length and
/// the sum of its bytes as a bucket has it. Without [`THEIRS`], which are all in a bucket as they were.
fn there(endpoint: &str) -> BTreeMap<String, (u64, String)> {
    if !endpoint.starts_with("http") {
        let files = std::fs::read_dir(Path::new(endpoint).join("cs2")).into_iter().flatten();
        let files = files.map(|own| own.unwrap().path()).filter(|own| {
            // What an upload that ended there had so far is no object.
            FILES.iter().any(|extension| own.extension().is_some_and(|own| own == *extension))
        });
        let own = files.map(|own| {
            let (name, bytes) =
                (own.file_name().unwrap().display().to_string(), std::fs::read(&own));
            (format!("cs2/{name}"), sum_of(&bytes.unwrap()))
        });
        return own.collect();
    }
    let objects = bucket(endpoint).objects().unwrap();
    let all =
        objects.into_iter().map(|own| (own.object, (own.size.as_bytes(), bare_etag(&own.etag))));
    let (theirs, own): (BTreeMap<_, _>, _) = all.partition(|(name, _)| THEIRS.contains(&&**name));
    let lens: Vec<_> = theirs.iter().map(|(name, (len, _))| (name.as_str(), *len)).collect();
    let as_laid: Vec<_> = (0..).zip(THEIRS).map(|(at, name)| (name, their_len(at))).collect();
    assert_eq!(lens, as_laid, "what is not the move's own stays");
    own
}

/// The length and the sum of `bytes` as a bucket has them that got them in parts of [`PART`].
fn sum_of(bytes: &[u8]) -> (u64, String) {
    let parts: Vec<Md5> = bytes.chunks(usize::try_from(PART).unwrap()).map(Md5::of).collect();
    (u64::try_from(bytes.len()).unwrap(), expected_etag(&parts, parts.len() == 1))
}

/// The length of [`THEIRS`]' file `at`.
const fn their_len(at: u64) -> u64 {
    100 + at
}

/// A move that is under way in a program of its own, from the bucket X to `y`.
struct Crash {
    rig: Rig,
    y: String,
    many: bool,
}

impl Crash {
    /// To the bucket Y, or to a share, with X's deletes one by one or `many` with a call.
    fn new(name: &str, (many, to_a_share): (bool, bool), (is_x, hold): (bool, Hold)) -> Self {
        let holds = Setup { holds: Some(hold), ..Setup::default() };
        let usual = Setup::default();
        let setups = if is_x { (&holds, &usual) } else { (&usual, &holds) };
        let lens: Vec<u64> = (0..CLIPS).map(len_of).collect();
        let mut rig = Rig::new(name, setups, (&lens, PART));
        rig.puts_tracks();
        for place in [&rig.x, &rig.y] {
            for (at, name) in (0..).zip(THEIRS) {
                place.lay("clips", name, (their_len(at), PART));
            }
        }
        let share = rig.dir.join("share");
        std::fs::create_dir_all(&share).unwrap();
        let y = if to_a_share { share.display().to_string() } else { rig.y.endpoint().to_owned() };
        Self { rig, y, many }
    }

    fn tools(&self) -> Tools {
        let how = (still(), Box::new(|_shown| {}) as _);
        tools((&self.rig.dir, self.many), [self.rig.x.endpoint(), &self.y], how)
    }

    /// The video of `copy`, and what lies beside it here: its length and its sum by its extension.
    fn files(&self, copy: &CloudCopy) -> BTreeMap<&'static str, (u64, String)> {
        let track = &copy.objects.beside[INPUT].stat;
        let picture = std::fs::read(self.rig.video(copy).with_extension(PICTURE)).unwrap();
        BTreeMap::from([
            // X's cut goes on in Y, so the same bytes have the same sum there.
            ("mp4", (copy.size.as_bytes(), bare_etag(&copy.etag))),
            (PICTURE, sum_of(&picture)),
            (INPUT, (track.size.as_bytes(), bare_etag(&track.etag))),
        ])
    }
}

/// Ends the program at the request `hold` of the bucket X or Y, and has the next one go on.
fn crashes(name: &str, how: (bool, bool), (is_x, hold): (bool, Hold)) {
    let crash = Crash::new(name, how, (is_x, hold));
    let rig = &crash.rig;
    let file = crash.tools().library.paths().clip_move_file();
    bsp_store::library::clip_move::order::save(&file, Some(&rig.order())).unwrap();
    let dir = rig.dir.display().to_string();
    let deletes = if crash.many { "many" } else { "one" };
    let mut program = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "carry::crash_tests::carries_until_it_is_ended"])
        .env(CARRIES, [&*dir, rig.x.endpoint(), &crash.y, deletes].join("|"))
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let one = if is_x { &rig.x } else { &rig.y };
    one.holds();
    program.kill().unwrap();
    program.wait().unwrap();

    let (x, y) = (there(rig.x.endpoint()), there(&crash.y));
    for (_, copy) in &rig.clips {
        // What lies beside it is told by the end: X is empty then, and Y has all of it.
        let video = &crash.files(copy)["mp4"];
        let is_whole = x.get(&copy.object) == Some(video) || y.values().any(|own| own == video);
        assert!(is_whole, "{name}: {} is lost", copy.object);
    }
    assert!(!on_the_way(&file).is_empty(), "{name}: the move is not over");

    let open = rig.y.counts().unfinished;
    let carrier = Carrier::cut_in(crash.tools(), ByteSize::from_bytes(PART));
    carrier.rest();
    let shown = carrier.shown().unwrap();
    assert_eq!(
        (shown.done, shown.failed.as_slice(), shown.stand),
        (CLIPS, [].as_slice(), Stand::Ended),
        "{name}"
    );
    is_moved(&crash, (how.1, name));
    if !how.1 {
        sent_little_twice(rig, name, open);
    }
}

/// Every clip is in Y alone and once, with every file it has and what the user wrote of it. On a share the
/// video whose name was given right when the program ended may lie there too: nobody can tell it from
/// another PC's (`bsp_cloud::journal`, Whose the object is).
fn is_moved(crash: &Crash, (is_a_share, name): (bool, &str)) {
    let rig = &crash.rig;
    let (x, y) = (there(rig.x.endpoint()), there(&crash.y));
    assert_eq!(x.len(), 0, "{name}: {x:?}");
    let place: Box<dyn Target> = if crash.y.starts_with("http") {
        Box::new(bucket(&crash.y))
    } else {
        Box::new(ShareTarget::new(&crash.y, None).unwrap())
    };
    let mut named = BTreeSet::new();
    for (id, copy) in &rig.clips {
        let sidecar = read_listed(&rig.video(copy)).unwrap().sidecar;
        let new = sidecar.copies.iter().find_map(|own| CloudCopy::of_addon(own, "y")).unwrap();
        for (extension, sum) in crash.files(copy) {
            let own = if extension == "mp4" { Some(new.video()) } else { new.stored(extension) };
            let object = own.unwrap().object;
            assert_eq!(y.get(&object), Some(&sum), "{name}: {id}, {extension}");
            let is_clips = names::bare(&object) == copy.object.replace("mp4", extension);
            assert!(is_clips || is_a_share, "{name}: {object}");
            named.insert(object);
        }
        let told = new.stored(SIDECAR).unwrap().object;
        named.insert(told.clone());
        let told = read_whole(place.as_ref(), &told, 1 << 20);
        let told: Sidecar = serde_json::from_slice(&told.unwrap().unwrap()).unwrap();
        assert_eq!((told.id, digest(&told)), (*id, digest(&sidecar)), "{name}: {id}");
        let held: Vec<_> =
            sidecar.copies.iter().map(|own| (own.addon.as_str(), own.stands_for_video)).collect();
        assert_eq!(held, [("y", true)], "{name}: {id}");
        assert_eq!(sidecar.moved_from, [addon("x")], "{name}: {id}");
    }
    assert_eq!(named.len(), rig.clips.len() * FILES.len(), "{name}");
    let others: Vec<_> = y.keys().filter(|own| !named.contains(*own)).collect();
    assert!(others.iter().all(|own| is_a_share && own.ends_with("mp4")), "{name}: {others:?}");
    let journals = std::fs::read_dir(rig.dir.join("journals/y")).unwrap();
    // A write that the end of the program cut off leaves a file nobody reads.
    let journals = journals.flatten().map(|own| own.file_name().to_string_lossy().into_owned());
    let journals: Vec<_> = journals.filter(|own| !own.starts_with('.')).collect();
    assert_eq!(journals.len(), 0, "{name}: {journals:?}");
}

/// Of the uploads in parts that were `open` when the program ended the parts of the last second go twice, and
/// of any clip one small file.
fn sent_little_twice(rig: &Rig, name: &str, open: u64) {
    let counts = rig.y.counts();
    let parts = counts.requests["part"];
    let needed: u64 = (0..CLIPS).map(|at| len_of(at).div_ceil(PART)).filter(|own| *own > 1).sum();
    let most = needed + open * MOST_PARTS;
    assert!((needed..=most).contains(&parts), "{name}: {parts} parts for {needed}, {open} open");
    let needed = CLIPS * 3 + (0..CLIPS).map(|at| u64::from(len_of(at) <= PART)).sum::<u64>();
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
        crashes(name, (false, false), point);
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
        crashes(name, (true, false), point);
    }
}

/// The same into a folder on the network, where every file is read back before X's goes.
#[test]
fn a_program_that_ends_while_clips_go_to_a_share_loses_no_file_of_them() {
    let hold = |kind: &str, name: &str, at: u64, is_done: bool| {
        let (kind, name) = (kind.to_owned(), name.to_owned());
        (true, Hold { kind, name, at, is_done })
    };
    for (name, point) in [
        ("on a share, a video", hold("read", ".mp4", 60, true)),
        ("on a share, a track", hold("read", ".bspinput", 10, true)),
        ("on a share, before a delete", hold("delete", "", 20, false)),
        ("on a share, a video that left", hold("delete", ".mp4", 10, true)),
    ] {
        crashes(name, (false, true), point);
    }
}

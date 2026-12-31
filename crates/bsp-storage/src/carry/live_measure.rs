//! The direct way and the delete of many against a real S3 service: a move between two folders of the
//! maintainer's bucket. It runs only when asked:
//!
//! `BSP_B2_LIVE_KEYS=<key file, or the word stored> BSP_B2_LIVE_BUCKET=<bucket>
//! BSP_B2_LIVE_ENDPOINT=<https://s3.<region>.backblazeb2.com> BSP_B2_LIVE_LEDGER=<a file for the count of
//! the calls> cargo test -p bsp-storage --lib -- --ignored carry::live_measure --nocapture
//! --test-threads 1`
//!
//! - **Only what is its own.** Every run works under `backspin-e2e/<a random number>` and looks nowhere
//!   else. It uploads files it made up, moves them, and removes what it put there, also when it fails
//!   ([`Place`]).
//! - **What is not the move's** lies beside it: a video with a sidecar of another clip, a newer picture
//!   that another PC put in the place of one, and in the goal a file that has a clip's name. All of it
//!   has to be there after the move, byte for byte.
//! - **The source goes only after proof:** right before X's copy goes, the one at Y is taken away, or another
//!   object is laid over it. The move has to see it and to send the clip again.
//! - **The keys** are read by this process alone (`keys`, the reader of `bsp-cloud`'s live
//!   check) and stand in no line it prints: a failure goes through [`Place::held`], which withholds a
//!   text that has one.
//! - **What it costs** counts toward the budget of the whole live check (`budget`): about 35 MB up and as
//!   much down.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;
use std::fs;
use std::hash::{BuildHasher as _, RandomState};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use bsp_cloud::http::Lines;
use bsp_cloud::pace::{Pace, Progress};
use bsp_cloud::secret::S3Keys;
use bsp_cloud::settings::{S3Provider, S3Target as Settings};
use bsp_cloud::target::s3::S3Target;
use bsp_cloud::target::{ByteRange, ObjectPlan, Piece, Recorded, RemoteRef, Target as _};
use bsp_cloud::transfer::{ClipUpload, Transfer};
use bsp_cloud::verify::Md5;
use bsp_cloud::wait::{StopSignal, Timing};
use bsp_cloud::{CloudCopy, TargetId, journal};
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock as _, QpcClock};
use bsp_model::units::ByteSize;
use bsp_store::library::clip_move::order::{Goes, Order, Stand};
use bsp_store::library::{CopyPatch, patch_copy, read_listed};

use super::rig::{Bucket, addon, library_of, new_clip, sidecar, tools_of};
use super::{Carrier, Shown};

#[path = "../../../bsp-cloud/tests/live/budget.rs"]
mod budget;
#[path = "../../../bsp-cloud/tests/live/keys.rs"]
mod keys;

const ENDPOINT: &str = "BSP_B2_LIVE_ENDPOINT";
const BUCKET: &str = "BSP_B2_LIVE_BUCKET";
/// The folder of the bucket every run works under.
const ROOT: &str = "backspin-e2e";
/// The smallest part S3 takes.
const PART: u64 = 5 << 20;
const MB: usize = 1_000_000;

/// The run's folder in the bucket (module doc). What lies in it goes with this.
struct Place {
    keys: S3Keys,
    settings: Settings,
    /// The connections of its targets, whose requests are counted.
    lines: Lines,
}

impl Place {
    fn new() -> Self {
        let said = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
        let keys = keys::load().map_err(|error| error.to_string()).expect("the key file");
        let run = RandomState::new().hash_one(std::process::id());
        let settings = Settings {
            provider: S3Provider::BackblazeB2,
            endpoint: said(ENDPOINT),
            bucket: said(BUCKET),
            prefix: format!("{ROOT}/{run:016x}"),
            ..Settings::default()
        };
        let lines = budget::lines(!settings.endpoint.starts_with("http://127.0.0.1:"));
        Self { keys, settings, lines }
    }

    /// The folder `side` of the run's, or that itself.
    fn target(&self, side: Option<&str>, takes_many: bool) -> S3Target {
        let mut place = self.settings.clone();
        place.prefix = side.map_or(place.prefix.clone(), |side| format!("{}/{side}", place.prefix));
        let target = self.held("the target", S3Target::new(&place, &self.keys, false));
        let target = target.over(&self.lines);
        if takes_many { target.deleting_many() } else { target }
    }

    /// The value of a step that must pass; why it did not, without a key.
    fn held<T, E: Display>(&self, step: &str, result: Result<T, E>) -> T {
        result.unwrap_or_else(|error| {
            let why = error.to_string();
            let keys = [self.keys.access_key_id(), self.keys.secret_key()];
            let has_key = keys.iter().any(|key| why.contains(key));
            panic!("{step}: {}", if has_key { "[it named a key]" } else { &why })
        })
    }

    /// Deletes every version under the run's folder and what is unfinished there; the names of what
    /// stays. The newest of an object goes first, and the one before it is there then.
    fn sweeps(&self) -> BTreeSet<String> {
        let own = self.target(None, false);
        for upload in own.unfinished(None).unwrap_or_default() {
            drop(own.abort(&upload.session));
        }
        let mut last = BTreeSet::new();
        loop {
            let there = own.objects().unwrap_or_default().into_iter().map(|own| own.object);
            let there: BTreeSet<String> = there.collect();
            if there.is_empty() {
                return there;
            }
            let mut goes = false;
            for object in &there {
                assert!(object.starts_with(ROOT), "only what is the run's own");
                let stat = own.stat(&RemoteRef::named(object.clone()));
                let gone =
                    stat.and_then(|stat| own.delete(&Recorded { object: object.clone(), stat }));
                goes |= gone.is_ok();
            }
            if !goes && there == last {
                return there;
            }
            last = there;
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let left = budget::removing(|| self.sweeps());
        println!("what stays under {}: {left:?}", self.settings.prefix);
    }
}

/// `len` bytes without a short period, others for each `seed`.
fn bytes(seed: usize, len: usize) -> Vec<u8> {
    let mut state = 0x2545_F491_4F6C_DD1D_u64 ^ u64::try_from(seed * 7919 + len).unwrap();
    let mut own = Vec::with_capacity(len + 8);
    while own.len() < len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        own.extend_from_slice(&state.to_le_bytes());
    }
    own.truncate(len);
    own
}

/// The lengths of the clips: two of one piece, one of several.
fn lens() -> Vec<usize> {
    vec![MB / 5, MB + 2, 11 * MB + 1]
}

/// Puts `bytes` under `name` at `target`, as another PC does.
fn put(place: &Place, target: &S3Target, name: &str, bytes: &[u8]) -> Recorded {
    let len = u64::try_from(bytes.len()).unwrap();
    let plan = ObjectPlan {
        name: name.to_owned(),
        is_full_name: name.starts_with(ROOT),
        size: ByteSize::from_bytes(len),
        part_size: ByteSize::from_bytes(len),
        checksum: false,
        over: None,
    };
    let session = place.held("a stranger begins", target.begin(&plan, None));
    let mut body = bytes;
    let md5 = Some(Md5::of(bytes));
    let piece = Piece { number: 1, len, md5, crc64nvme: None, body: &mut body };
    let sent = place.held("a stranger", target.send(&session, piece));
    let made = place.held("a stranger ends", target.finish(&session, &[sent], None));
    let stat = place.held("a stranger is there", target.stat(&made));
    Recorded { object: made.object, stat }
}

/// The whole object, read back.
fn read(place: &Place, target: &S3Target, own: &Recorded) -> Vec<u8> {
    let remote = RemoteRef {
        object: own.object.clone(),
        etag: Some(own.stat.etag.clone()),
        version: own.stat.version.clone(),
    };
    let len = own.stat.size.as_bytes();
    let mut whole = vec![0; usize::try_from(len).unwrap()];
    let mut at = 0;
    while at < whole.len() {
        let start = u64::try_from(at).unwrap();
        let range = ByteRange { start, len: len - start };
        let read = place.held("reading back", target.read(&remote, range, &mut whole[at..]));
        assert!(read > 0, "{} ends early", own.object);
        at += read;
    }
    whole
}

/// Lays the clips in the first folder as an upload does, and in the library in `dir`, without their
/// videos.
fn lay(place: &Place, dir: &Path, (x, lens): (&S3Target, &[usize])) -> Vec<(ClipId, CloudCopy)> {
    let (stop, progress) = (StopSignal::new(), Progress::new());
    let goes = Pace::new(&QpcClock, &stop);
    let mut transfer = Transfer::new(x, &goes, &progress);
    transfer.part_size = ByteSize::from_bytes(PART);
    let folder = dir.join("clips/cs2");
    fs::create_dir_all(&folder).unwrap();
    let library = library_of(dir);
    let lay = |(at, len): (usize, usize)| {
        let (id, video) = (new_clip(), folder.join(format!("Füße & Co {at}.mp4")));
        fs::write(&video, bytes(at, len)).unwrap();
        fs::write(video.with_extension("jpg"), bytes(at, 40_000)).unwrap();
        fs::write(video.with_extension("json"), sidecar(id)).unwrap();
        let own = dir.join("journal.json");
        let copy = transfer.upload_clip(&ClipUpload {
            clip: id,
            target: &TargetId::new("x").unwrap(),
            video: &video,
            recording: false,
            journal: &own,
            checksum: false,
        });
        let copy = place.held("a clip goes to the first folder", copy);
        assert!(copy.verified);
        journal::remove(&own).unwrap();
        let recorded = copy.clone().into_copy_of(addon("x"), "x");
        let recorded = CopyPatch::Record(recorded);
        patch_copy(&library, &video.with_extension("json"), id, &recorded).unwrap();
        fs::remove_file(&video).unwrap();
        (id, copy)
    };
    lens.iter().copied().enumerate().map(lay).collect()
}

fn until(hears: &Receiver<Option<Shown>>, is_it: impl Fn(&Shown) -> bool) -> Shown {
    hears.iter().flatten().find(|shown| is_it(shown)).expect("the move is told of")
}

/// The storage `name` with its clips in the folder `side` of the run's.
fn end(
    place: &Arc<Place>,
    dir: &Path,
    (name, side): (&'static str, &'static str),
    takes_many: bool,
) -> Bucket {
    let place = Arc::clone(place);
    let reach = Box::new(move || Arc::new(place.target(Some(side), takes_many)) as _);
    Bucket::new(name, dir.join("journals").join(name), reach)
}

fn carrier(dir: &Path, ends: [Bucket; 2]) -> (Carrier, Receiver<Option<Shown>>) {
    let (told, hears) = channel();
    let time = (Arc::new(QpcClock) as _, Timing::real());
    let told = Box::new(move |shown| drop(told.send(shown)));
    (Carrier::cut_in(tools_of(dir, ends, (time, told)), ByteSize::from_bytes(PART)), hears)
}

/// The order that `clips` leave the first folder for the second.
fn all_of(clips: &[(ClipId, CloudCopy)]) -> Order {
    let list = clips.iter().map(|(id, copy)| (*id, copy.size.as_bytes())).collect();
    Order::new(addon("x"), Goes::Place(addon("y")), true, list)
}

fn moves(name: &str, takes_many: bool) {
    let place = Arc::new(Place::new());
    println!("{name}: under {}", place.settings.prefix);
    let dir = std::env::temp_dir().join(format!("bsp-live-{name}-{}", std::process::id()));
    let _left_behind = fs::remove_dir_all(&dir);
    let (x, y) = (place.target(Some("x"), takes_many), place.target(Some("y"), takes_many));
    let clips = lay(&place, &dir, (&x, &lens()));

    // What is not the move's.
    let theirs = put(&place, &x, "cs2/theirs.mp4", &bytes(100, MB));
    let beside = put(&place, &x, "cs2/theirs.json", sidecar(new_clip()).as_bytes());
    let picture = clips[0].1.stored("jpg").unwrap();
    let newer = put(&place, &x, &picture.object, &bytes(101, 30_000));
    assert_ne!(newer.stat.version, picture.stat.version, "the bucket keeps versions");
    let taken = clips[1].1.object.replacen("/x/", "/y/", 1);
    let taken = put(&place, &y, &taken, &bytes(102, MB));

    let ends = ["x", "y"].map(|side| end(&place, &dir, (side, side), takes_many));
    let (carrier, hears) = carrier(&dir, ends);
    let since = QpcClock.now();
    carrier.start(all_of(&clips)).unwrap();
    // Stopped in the middle, it goes on where it was.
    until(&hears, |shown| shown.done > 0);
    carrier.stop();
    carrier.rest();
    carrier.go_on();
    carrier.rest();
    let shown = carrier.shown().unwrap();
    let why: Vec<String> = shown.failed.iter().map(|(_, why)| why.said()).collect();
    assert_eq!((shown.done, why, shown.stand), (shown.clips, Vec::new(), Stand::Ended));
    println!("  {:.1} s for {} clips", QpcClock.now().since(since).as_secs_f64(), shown.clips);

    let names = |target: &S3Target| -> BTreeSet<String> {
        let objects = place.held("a listing", target.objects());
        objects.into_iter().map(|own| own.object).collect()
    };
    let stay = [&theirs, &beside, &newer].map(|own| own.object.clone());
    assert_eq!(names(&x), BTreeSet::from(stay), "nothing of the clips and all that is not theirs");
    for (own, bytes) in [(&theirs, bytes(100, MB)), (&newer, bytes(101, 30_000))] {
        assert!(read(&place, &x, own) == bytes, "{} is as it was", own.object);
    }
    assert!(read(&place, &y, &taken) == bytes(102, MB), "a name that was taken stays whose it was");
    are_there(&place, (&dir, &y), (&clips, &lens()));
    assert_eq!(names(&y), BTreeSet::from([taken.object]), "each object was there once");
    let _left_behind = fs::remove_dir_all(&dir);
}

/// Every clip is in the second folder alone, with every byte of its own. Takes them out of it: a second
/// version of one would show then.
fn are_there(
    place: &Place,
    (dir, y): (&PathBuf, &S3Target),
    (clips, lens): (&[(ClipId, CloudCopy)], &[usize]),
) {
    let mut seen = BTreeMap::new();
    for (at, ((id, _), len)) in clips.iter().zip(lens.iter().copied()).enumerate() {
        let video = dir.join(format!("clips/cs2/Füße & Co {at}.mp4"));
        assert!(!video.exists(), "no video on the disk");
        let sidecar = read_listed(&video).unwrap().sidecar;
        let on: Vec<_> = sidecar.copies.iter().map(|own| own.addon.as_str()).collect();
        assert_eq!((on, sidecar.moved_from.as_slice()), (vec!["y"], [addon("x")].as_slice()));
        let copy = CloudCopy::on_addon(&sidecar, "y", &TargetId::new("y").unwrap()).unwrap();
        assert!(copy.verified, "{id}");
        assert!(read(place, y, &copy.video()) == bytes(at, len), "clip {at} has its own bytes");
        let picture = copy.stored("jpg").unwrap();
        assert!(read(place, y, &picture) == bytes(at, 40_000), "and its picture");
        assert_eq!(seen.insert(copy.object.clone(), at), None);
        for own in [copy.video(), picture, copy.stored("json").unwrap()] {
            place.held("a recorded object goes", y.delete(&own));
        }
    }
}

#[test]
#[ignore = "measure: a move between two folders of a real bucket, many deletes in one call"]
fn live_a_move_goes_right_and_deletes_many_at_once() {
    moves("many", true);
}

/// What happens to the new copy right before X's would go.
#[derive(Clone, Copy, Debug)]
enum Then {
    /// It is deleted for good.
    Gone,
    /// Another PC lays a video of its own over it, which hides its version.
    Hidden,
}

/// The move looks at Y once more, sees that its copy is no longer what the name shows, and sends the clip
/// again; X's copy goes only then. The other PC's video stays.
#[test]
#[ignore = "measure: a copy in a real bucket that is lost right before its source would go"]
fn live_a_copy_that_is_lost_before_the_delete_is_made_again() {
    let place = Arc::new(Place::new());
    for then in [Then::Gone, Then::Hidden] {
        let (from, to) = match then {
            Then::Gone => ("x-gone", "y-gone"),
            Then::Hidden => ("x-hidden", "y-hidden"),
        };
        println!("lost, {then:?}: under {}", place.settings.prefix);
        let dir = std::env::temp_dir().join(format!("bsp-live-{to}-{}", std::process::id()));
        let _left_behind = fs::remove_dir_all(&dir);
        let (x, y) = (place.target(Some(from), false), place.target(Some(to), false));
        let len = [2 * MB + 7];
        let clips = lay(&place, &dir, (&x, &len));
        let (own_x, own_y) =
            (end(&place, &dir, ("x", from), false), end(&place, &dir, ("y", to), false));
        let (does, (tells, told)) = (Arc::clone(&place), channel());
        own_x.before_delete(move || {
            let there = does.held("a listing", does.target(Some(to), false).objects());
            let video = there.into_iter().max_by_key(|own| own.size).unwrap().object;
            let target = does.target(Some(to), false);
            if matches!(then, Then::Hidden) {
                return tells.send(Some(put(&does, &target, &video, &bytes(200, MB)))).unwrap();
            }
            let stat = does.held("a look", target.stat(&RemoteRef::named(video.clone())));
            does.held("a loss", target.delete(&Recorded { object: video, stat }));
            tells.send(None).unwrap();
        });
        let (carrier, _hears) = carrier(&dir, [own_x, own_y]);
        carrier.start(all_of(&clips)).unwrap();
        carrier.rest();
        let shown = carrier.shown().unwrap();
        let why: Vec<String> = shown.failed.iter().map(|(_, why)| why.said()).collect();
        assert_eq!((shown.done, why, shown.stand), (1, Vec::new(), Stand::Ended));
        let theirs = told.recv().unwrap();
        assert!(place.held("a listing", x.objects()).is_empty(), "X's copy went in the end");
        if let Some(theirs) = &theirs {
            assert!(read(&place, &y, theirs) == bytes(200, MB), "the other PC's video stays");
        }
        are_there(&place, (&dir, &y), (&clips, &len));
        let left = place.held("a listing", y.objects()).len();
        assert_eq!(left, usize::from(theirs.is_some()), "each object was there once");
        println!("  seen, sent again, and X's copy went after it");
        let _left_behind = fs::remove_dir_all(&dir);
    }
}

/// The stored key is the add-on's; before there were add-ons it was the target's.
#[test]
fn the_stored_key_is_the_add_ons_and_else_the_one_before_it() {
    use bsp_cloud::KeyStore;
    use bsp_cloud::secret::Secret;
    use bsp_store::packages::file_name;

    let store = KeyStore::in_memory();
    let none = keys::stored(&store).err();
    assert_eq!(none, Some(keys::KeyFileError::NotStored));
    let pair = S3Keys::new("old id".to_owned(), "old key".to_owned()).unwrap();
    store.before().store(&TargetId::new("main").unwrap(), &pair).unwrap();
    let id = |store: &KeyStore| keys::stored(store).ok().unwrap().access_key_id().to_owned();
    assert_eq!(id(&store), "old id");
    for (name, half) in [("key_id", " new id "), ("key", "new key")] {
        store.store_secret(&file_name(name), &Secret::new(half.to_owned())).unwrap();
    }
    assert_eq!(id(&store), "new id");
}

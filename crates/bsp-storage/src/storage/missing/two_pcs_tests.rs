//! One bucket and the libraries of two PCs, or of one that ran an earlier build: what goes there by
//! itself, and what joins a library while another PC changes what lies there.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use bsp_cloud::pace::{Pace, Progress};
use bsp_cloud::target::names::is_once;
use bsp_cloud::target::s3::S3Target;
use bsp_cloud::target::s3::store::{Act, Reply, Store, Ways};
use bsp_cloud::target::{RemoteRef, Target as _};
use bsp_cloud::transfer::{Bringing, Transfer};
use bsp_cloud::verify::Md5;
use bsp_model::scratch::{self, Folder};
use bsp_model::time::{ManualClock, Timestamp};
use bsp_store::AppPaths;
use bsp_store::library::input::remove_input;
use bsp_store::library::{
    CopyPatch, cut_video, patch_copy, read_entry, read_listed, rename, update_sidecar,
};

use super::bucket_tests::{
    added, look_at, main_target, restored, sidecar, target_of, target_that, uploader,
};
use super::*;
use crate::deletes::{Deleted, delete_copy};

/// The name every build up to 0.7.3 gave the clip.
const PLAIN: &str = "my/test/Ace.mp4";
const WHOLE: &[u8] = b"the whole video";

/// The library of one PC, in a folder of its own that goes with it.
struct Pc {
    dir: Folder,
    paths: AppPaths,
    library: Arc<Catalogue>,
    target: Arc<S3Target>,
}

impl Pc {
    fn new(name: &str, store: &Store) -> Self {
        scratch::declare();
        let dir = Folder::new(&format!("bsp-two-{name}"));
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        let library = Catalogue::of(&paths);
        Self { dir, paths, library, target: target_of(&store.endpoint(), "my") }
    }

    /// The same at a service that documents conditions for a write.
    fn with_conditions(mut self, store: &Store) -> Self {
        let target = Arc::try_unwrap(target_of(&store.endpoint(), "my")).unwrap();
        self.target = Arc::new(target.with_conditions());
        self
    }

    /// Its clip `Ace` with the number `id` and the video `bytes`.
    fn records(&self, id: u128, bytes: &[u8]) -> PathBuf {
        let video = video_of(self);
        fs::create_dir_all(video.parent().unwrap()).unwrap();
        fs::write(&video, bytes).unwrap();
        fs::write(video.with_extension("json"), sidecar(id, "Ace")).unwrap();
        video
    }

    fn sends(&self, video: &Path) -> CloudCopy {
        uploader(&self.paths, &self.target).send(video);
        copy_at(video)
    }

    /// Does what is to be done beside its clips; for how many.
    fn follows(&self) -> usize {
        uploader(&self.paths, &self.target).follow()
    }

    fn restores(&self) -> Option<usize> {
        added(&restored(&self.paths, &self.target))
    }

    fn cuts(&self, video: &Path) {
        cut(&self.library, video, &self.dir);
    }
}

/// Cuts the clip at `video` in its place, over a file in `dir`.
fn cut(library: &Catalogue, video: &Path, dir: &Path) {
    let part = dir.join("part.tmp");
    fs::write(&part, b"a part").unwrap();
    cut_video(library, &read_entry(video).unwrap(), (&part, None), |_| {}).unwrap();
}

/// Where the clip `Ace` is or was in the library of `pc`.
fn video_of(pc: &Pc) -> PathBuf {
    pc.paths.clips_dir().join("test").join("Ace.mp4")
}

fn copy_at(video: &Path) -> CloudCopy {
    CloudCopy::on(&read_listed(video).unwrap().sidecar, &main_target()).unwrap()
}

/// A clip number no other test process has.
fn own_id(number: u128) -> u128 {
    u128::from(std::process::id()) << 64 | number
}

/// How many objects of the clips lie in `store`.
fn files_in(store: &Store) -> usize {
    target_of(&store.endpoint(), "my").objects().unwrap().len()
}

/// Calls the clip at `video` something else and gives its name to the one called `Other`.
fn passes_its_name_on(library: &Catalogue, video: &Path) {
    rename(library, &read_entry(video).unwrap(), "Clutch").unwrap();
    rename(library, &read_entry(&video.with_file_name("Other.mp4")).unwrap(), "Ace").unwrap();
}

/// The key may not list `store`, which then says of nothing that it is not there. Nothing whose name ends
/// with `kept` is deleted either.
fn may_not_list(store: &Store, kept: Option<&'static str>) {
    let there = store.clone();
    store.meets(move |asked| {
        let is_told = matches!(asked.method.as_str(), "PUT" | "DELETE")
            || there.object(&asked.object).is_some();
        let is_kept =
            asked.method == "DELETE" && kept.is_some_and(|own| asked.object.ends_with(own));
        if is_told && !is_kept {
            return Act::Serve;
        }
        Act::Answer(Reply::error("403 Forbidden", "AccessDenied"))
    });
}

/// How often `store` was asked to delete something.
fn deletes(store: &Store) -> usize {
    store.asked().iter().filter(|asked| asked.method == "DELETE").count()
}

/// Lays the clip `id` under the plain name, as 0.7.3 sends it, and records it in the sidecar that `pc` has as
/// 0.7.3 does, or with the version `1af144012` kept.
fn sent_before(pc: &Pc, store: &Store, id: u128, keeps_version: bool) {
    store.put(PLAIN, WHOLE.to_vec());
    store.put(&PLAIN.replace("mp4", "json"), sidecar(id, "Ace"));
    let entry = read_entry(&video_of(pc)).unwrap();
    let mut detail = serde_json::json!({
        "object": PLAIN, "etag": format!("\"{}\"", Md5::of(WHOLE)), "verified": true,
    });
    if let Some(version) = store.versions(PLAIN).last().filter(|_| keeps_version) {
        detail["version"] = version.clone().into();
    }
    let copy = serde_json::json!({
        "addon": "cloud-s3", "label": "Test", "target": "main", "size": entry.size,
        "file_modified": entry.modified, "recorded": 1_794_000_000_000_i64,
        "stands_for_video": true, "plays": true, "detail": detail,
    });
    let copy = CopyPatch::Record(serde_json::from_value(copy).unwrap());
    patch_copy(&pc.library, &entry.sidecar_path, entry.id, &copy).unwrap();
}

/// Regression: a new upload deleted the copy before it, and after a crash once more. Of a record of 0.7.3 it
/// took what had the same bytes, of one of `1af144012` the version it named; in between another PC with the
/// same clip could put its only copy under that name, or the record named that one from the start. What has
/// such a name stays, whatever its record says, and nobody asks about it again. The user's delete takes it as
/// before.
#[test]
fn a_copy_of_an_earlier_build_stays_until_the_user_deletes_the_clip() {
    for (number, (keeps_versions, has_version)) in
        [(false, false), (true, false), (true, true)].into_iter().enumerate()
    {
        let store = Store::start(Ways::Md5);
        if keeps_versions {
            store.keep_versions();
        }
        let (pc, id) = (Pc::new("before", &store), own_id(10 + number as u128));
        let video = pc.records(id, WHOLE);
        sent_before(&pc, &store, id, has_version);
        // What lies beside it may change, and the one before stays too.
        for title in ["Clutch", "Triple"] {
            let entry = read_entry(&video).unwrap();
            let own = &pc.library;
            update_sidecar(own, &entry, |own| own.title = Some(title.to_owned())).unwrap();
            assert_eq!((pc.follows(), deletes(&store)), (1, 0));
        }
        pc.cuts(&video);
        let now = pc.sends(&video);
        assert!(is_once(&now.object) && now.left.iter().all(|own| own.objects.stays));
        assert_eq!((now.left.len(), pc.follows(), deletes(&store)), (1, 0, 0));

        // The program died before that was noted, and the other PC wrote the same bytes there since; the
        // bucket may keep versions by now.
        let mut before = now.clone();
        before.left[0].objects.stays = false;
        let entry = read_listed(&video).unwrap();
        let patch = CopyPatch::Record(before.into_copy("Test"));
        patch_copy(&pc.library, &entry.sidecar_path, entry.id, &patch).unwrap();
        store.put(PLAIN, WHOLE.to_vec());
        store.keep_versions();
        assert_eq!((pc.follows(), pc.follows(), deletes(&store)), (1, 0, 0));
        assert_eq!(*store.object(PLAIN).unwrap(), WHOLE);
    }

    // Also when its sidecar never went up.
    for (number, has_sidecar) in [true, false].into_iter().enumerate() {
        let store = Store::start(Ways::Md5);
        let (pc, id) = (Pc::new("before", &store), own_id(18 + number as u128));
        let video = pc.records(id, WHOLE);
        sent_before(&pc, &store, id, false);
        if !has_sidecar {
            store.remove(&PLAIN.replace("mp4", SIDECAR));
        }
        pc.cuts(&video);
        let now = pc.sends(&video);
        let deleted = delete_copy(pc.target.as_ref(), ClipId::from_u128(id), &now);
        assert_eq!((deleted, files_in(&store)), (Ok(Deleted::Whole), 0));
    }
}

/// Regression: 0.7.3 sent the clips of two PCs under one name, the second over the first, and no input track.
/// The first PC then put its track beside the other one's video, and the other clip came back with it. A file
/// that is missing beside a video of an earlier build goes there only when the video is proven to be the
/// clip's and the service makes an object only where nothing is; elsewhere it stays here, and nobody asks
/// again. Of two PCs with the very clip the one that comes second leaves the first one's.
#[test]
fn a_track_goes_beside_an_old_video_only_when_that_is_the_clips() {
    let track = PLAIN.replace("mp4", INPUT);
    for (number, (is_theirs, has_conditions)) in
        [(true, true), (true, false), (false, true), (false, false)].into_iter().enumerate()
    {
        let store = Store::start(Ways::Md5);
        let (mut pc, id) = (Pc::new("track", &store), own_id(40 + number as u128));
        if has_conditions {
            pc = pc.with_conditions(&store);
        }
        let video = pc.records(id, WHOLE);
        sent_before(&pc, &store, id, false);
        if is_theirs {
            store.put(PLAIN, b"another video".to_vec());
            store.put(&PLAIN.replace("mp4", "json"), sidecar(own_id(49), "Ace"));
        }
        fs::write(video.with_extension(INPUT), b"a track").unwrap();
        let went = uploader(&pc.paths, &pc.target).try_to_follow();
        // The sidecar there is said to be another clip's, once.
        assert_eq!((went.len(), went[0].is_err()), (1, is_theirs));
        assert_eq!(store.object(&track).is_some(), !is_theirs && has_conditions);
        assert_eq!((pc.follows(), deletes(&store)), (0, 0));
    }

    for theirs in [&b"a track"[..], b"another one"] {
        let store = Store::start(Ways::Md5);
        let pc = Pc::new("track", &store).with_conditions(&store);
        let id = own_id(48);
        let video = pc.records(id, WHOLE);
        sent_before(&pc, &store, id, false);
        fs::write(video.with_extension(INPUT), b"a track").unwrap();
        store.meets({
            let (store, track) = (store.clone(), track.clone());
            move |asked| {
                if asked.method == "PUT" && asked.object == track {
                    store.put(&track, theirs.to_vec());
                }
                Act::Serve
            }
        });
        let went = uploader(&pc.paths, &pc.target).try_to_follow();
        assert_eq!((went[0].is_ok(), pc.follows()), (theirs == b"a track", 0));
        pc.cuts(&video);
        pc.sends(&video);
        assert_eq!((store.object(&track).unwrap().as_slice(), deletes(&store)), (theirs, 0));
    }
}

/// Regression: one PC sent a clip and let its video go, another one found it in the bucket, cut it and sent
/// the cut. With that the whole video went, the only one there was, and the first PC's clip played nothing.
/// What was found there stays with all that lies beside it, and what the second PC changed of it before does
/// too.
#[test]
fn a_copy_that_was_found_outlives_the_cut_of_another_pc() {
    let store = Store::start(Ways::Md5);
    store.keep_versions();
    let (first, second) = (Pc::new("first", &store), Pc::new("second", &store));
    let video = first.records(own_id(20), WHOLE);
    let whole = first.sends(&video);
    fs::remove_file(&video).unwrap();

    assert_eq!(second.restores(), Some(1));
    let found = video_of(&second);
    assert_eq!(copy_at(&found).object, whole.object);
    for title in ["Clutch", "Triple"] {
        let entry = read_listed(&found).unwrap();
        update_sidecar(&second.library, &entry, |own| own.title = Some(title.to_owned())).unwrap();
        assert_eq!(second.follows(), 1);
    }
    assert_eq!((store.versions(&whole.sibling(SIDECAR).unwrap()).len(), deletes(&store)), (3, 0));
    fs::write(&found, WHOLE).unwrap();
    second.cuts(&found);
    let cut = second.sends(&found);
    assert_ne!(cut.object, whole.object);
    assert_eq!((second.follows(), deletes(&store)), (0, 0));

    let there = first.target.stat(&RemoteRef::of_copy(&copy_at(&video))).unwrap();
    assert!(whole.video().stat.matches(&there));
    // Its own upload it cuts once more: that one goes.
    second.cuts(&found);
    let last = second.sends(&found);
    assert!(store.object(&cut.object).is_none() && store.object(&last.object).is_some());
    assert_eq!(*store.object(&whole.object).unwrap(), WHOLE);
}

/// Regression: a PC had listed the bucket when another one sent the cut of a clip and deleted the video
/// before it, and stopped there. The sidecar of the deleted video was still read, and the clip joined the
/// library with a checked copy that was nowhere; the cut has the same clip, so no later look brought it. A
/// video is asked for again before its clip joins, and an entry that already names nothing gives way to the
/// newer copy, but never to be asked about without an answer, and never while its own is there.
#[test]
fn a_video_that_goes_while_the_bucket_is_read_leaves_no_entry() {
    let store = Store::start(Ways::Md5);
    let (first, second) = (Pc::new("reads", &store), Pc::new("sends", &store));
    let video = second.records(own_id(30), WHOLE);
    let whole = second.sends(&video);
    second.cuts(&video);
    let is_first = AtomicBool::new(true);
    store.meets({
        let (store, whole) = (store.clone(), whole.object.clone());
        move |asked| {
            let reads_it = asked.method == "GET" && asked.object == whole.replace("mp4", "json");
            if reads_it && is_first.swap(false, Ordering::SeqCst) {
                store.remove(&whole);
            }
            Act::Serve
        }
    });
    assert_eq!(first.restores(), Some(0));
    assert_eq!(library::scan(&first.library).remote_only.len(), 0);

    // The library of a build that took it.
    store.put(&whole.object, WHOLE.to_vec());
    assert_eq!(first.restores(), Some(1));
    let found = video_of(&first);
    store.remove(&whole.object);
    let cut = second.sends(&video);
    let puts_it_back = {
        let (store, whole) = (store.clone(), whole.object.clone());
        move || drop(store.put(&whole, WHOLE.to_vec()))
    };
    store.at_first(|asked| asked.method == "HEAD", puts_it_back);
    assert_eq!((first.restores(), &copy_at(&found).object), (Some(0), &whole.object));
    store.remove(&whole.object);
    assert_eq!(first.restores(), Some(1));
    let now = library::scan(&first.library).remote_only;
    assert_eq!((now.len(), copy_at(&found).object), (1, cut.object));
    assert_eq!(*store.object(&copy_at(&found).object).unwrap(), b"a part");
    assert_eq!(first.restores(), Some(0));
}

/// Regression: the video of a clip was on its way when the clip got another name and its old one went to
/// another clip, or when it was cut. What lay beside that name by then went up beside the video, and a new
/// library took the video for the other clip, or the whole video for the cut. What goes up beside a video is
/// of its clip and of that video; else nothing does, and the next try sends the clip as it is.
#[test]
fn nothing_goes_beside_a_video_that_is_the_clips_no_more() {
    for (number, is_cut) in [false, true].into_iter().enumerate() {
        let store = Store::start(Ways::Md5);
        let (pc, blank) = (Pc::new("passes", &store), Pc::new("blank", &store));
        let (id, other) = (own_id(60 + number as u128), own_id(65));
        let video = pc.records(other, b"the other video");
        rename(&pc.library, &read_entry(&video).unwrap(), "Other").unwrap();
        pc.records(id, WHOLE);
        for name in ["Ace", "Other"] {
            fs::write(video.with_file_name(format!("{name}.{INPUT}")), name).unwrap();
        }
        let does = {
            let (own, video, part) = (Arc::clone(&pc.library), video.clone(), pc.dir.clone());
            move || if is_cut { cut(&own, &video, &part) } else { passes_its_name_on(&own, &video) }
        };
        store.at_first(|asked| asked.method == "PUT", does);
        let sent = uploader(&pc.paths, &pc.target).try_to_send(&video);
        assert!(sent.is_err() && files_in(&store) == 1, "{sent:?}");

        let now = if is_cut { video.clone() } else { video.with_file_name("Clutch.mp4") };
        let copy = pc.sends(&now);
        let whole = if is_cut { &b"a part"[..] } else { WHOLE };
        assert_eq!(*store.object(&copy.object).unwrap(), whole);
        assert_eq!(blank.restores(), Some(1));
        let found = library::scan(&blank.library).remote_only.remove(0);
        assert_eq!(found.id, ClipId::from_u128(id));
        let found = CloudCopy::on(&found.sidecar, &main_target()).unwrap();
        assert_eq!((found.object, found.size.as_bytes()), (copy.object, whole.len() as u64));
    }
}

/// The same for what follows later: a job that looked at the clip had a long delete first.
#[test]
fn nothing_follows_a_video_from_a_clip_that_took_its_name() {
    let store = Store::start(Ways::Md5);
    let (pc, id) = (Pc::new("follows", &store), own_id(70));
    let video = pc.records(own_id(71), b"the other video");
    rename(&pc.library, &read_entry(&video).unwrap(), "Other").unwrap();
    pc.records(id, WHOLE);
    pc.sends(&video);
    pc.cuts(&video);
    store.meets(|asked| match asked.method.as_str() {
        "DELETE" => Act::Answer(Reply::error("403 Forbidden", "AccessDenied")),
        _ => Act::Serve,
    });
    let copy = pc.sends(&video);
    assert_eq!(copy.left.len(), 1);
    let entry = read_entry(&video).unwrap();
    update_sidecar(&pc.library, &entry, |own| own.title = Some("Triple".to_owned())).unwrap();

    let does = {
        let (own, video) = (Arc::clone(&pc.library), video.clone());
        move || passes_its_name_on(&own, &video)
    };
    store.at_first(|asked| asked.method == "DELETE", does);
    let went = uploader(&pc.paths, &pc.target).try_to_follow();
    assert!(went.len() == 1 && went[0].is_err(), "{went:?}");
    let there = || {
        let bytes = store.object(&copy.sibling(SIDECAR).unwrap()).unwrap();
        let own: bsp_model::clip::Sidecar = serde_json::from_slice(&bytes).unwrap();
        (own.id, own.title.unwrap())
    };
    assert_eq!(there(), (ClipId::from_u128(id), "Ace".to_owned()));
    assert_eq!((pc.follows(), there()), (1, (ClipId::from_u128(id), "Clutch".to_owned())));
    let now = copy_at(&video.with_file_name("Clutch.mp4"));
    assert!(now.object == copy.object && now.left.is_empty());
}

/// Regression: a program died when the input track was up and not noted, and sent it once more. A bucket
/// that keeps versions had both, a library that was filled from it knew of one, and "Remove input data" there
/// took the newer one and brought the older one back. All of them go. So do two sidecars of a clip that is
/// deleted.
#[test]
fn a_track_that_went_twice_is_gone_when_it_is_removed() {
    let store = Store::start(Ways::Md5);
    store.keep_versions();
    let (first, second) = (Pc::new("twice", &store), Pc::new("removes", &store));
    let video = first.records(own_id(80), WHOLE);
    fs::write(video.with_extension(INPUT), b"a track").unwrap();
    let copy = first.sends(&video);
    let beside = |extension: &str| copy.sibling(extension).unwrap();
    for extension in [INPUT, SIDECAR] {
        let bytes = store.object(&beside(extension)).unwrap();
        store.put(&beside(extension), bytes.to_vec());
    }
    assert_eq!(second.restores(), Some(1));
    let found = video_of(&second);
    remove_input(&second.library, &read_listed(&found).unwrap()).unwrap();
    assert_eq!(second.follows(), 1);
    assert_eq!(store.versions(&beside(INPUT)), [""; 0]);
    assert_eq!(second.follows(), 0);

    let deleted =
        delete_copy(second.target.as_ref(), ClipId::from_u128(own_id(80)), &copy_at(&found));
    assert_eq!((deleted, store.versions(&beside(SIDECAR))), (Ok(Deleted::Whole), Vec::new()));
}

/// Regression: a key that may not list a bucket is told nothing of what is not there. The delete of a clip
/// without an input track stopped there, with its video gone and its sidecar in the bucket, and could not
/// begin again: of the video it was told nothing either.
#[test]
fn a_clip_goes_whole_with_a_key_that_may_not_list() {
    for stops_at in [None, Some(SIDECAR)] {
        let store = Store::start(Ways::Md5);
        let (pc, id) = (Pc::new("no-list", &store), own_id(90));
        let copy = pc.sends(&pc.records(id, WHOLE));
        assert_eq!(files_in(&store), 2);
        may_not_list(&store, stops_at);
        let delete = || delete_copy(pc.target.as_ref(), ClipId::from_u128(id), &copy);
        if stops_at.is_some() {
            assert!(matches!(delete(), Ok(Deleted::Video(Some(_)))));
            assert!(store.object(&copy.sibling(SIDECAR).unwrap()).is_some());
            may_not_list(&store, None);
        }
        assert_eq!(delete(), Ok(Deleted::Whole));
        store.meets(|_| Act::Serve);
        assert_eq!(files_in(&store), 0);
    }
}

/// Regression: the sidecar of a clip that 0.7.3 sent never went up. The answer to a key that may not list
/// the bucket was taken for one about the key, and no clip went there any more. It holds up what follows
/// that clip alone. A bucket that refuses to take a file still stops them all.
#[test]
fn a_sidecar_that_nobody_can_tell_of_holds_up_its_clip_alone() {
    let store = Store::start(Ways::Md5);
    let (pc, id) = (Pc::new("alone", &store), own_id(95));
    pc.records(id, WHOLE);
    sent_before(&pc, &store, id, false);
    store.remove(&PLAIN.replace("mp4", SIDECAR));
    may_not_list(&store, None);
    let said = |pc: &Pc| match &uploader(&pc.paths, &pc.target).try_to_follow()[..] {
        [Err(why)] => why.split(['(', ' ']).next().unwrap().to_owned(),
        went => panic!("{went:?}"),
    };
    assert_eq!(said(&pc), "Skipped");

    let other = Pc::new("refused", &store);
    let video = other.records(own_id(96), WHOLE);
    other.sends(&video);
    let entry = read_entry(&video).unwrap();
    update_sidecar(&other.library, &entry, |own| own.title = Some("Triple".to_owned())).unwrap();
    store.meets(|_| Act::Answer(Reply::error("403 Forbidden", "AccessDenied")));
    assert_eq!(said(&other), "Refused");
}

/// Regression: two PCs with 0.7.3 sent their clips under one name, and a library was filled after the video
/// of the second and before its sidecar. It had the first clip with the second one's video, and its delete
/// took the only copy the second PC had. What was found under a name others may have goes only when the
/// sidecar there still names the clip.
#[test]
fn a_clip_that_was_found_with_the_video_of_another_takes_nothing_with_it() {
    let store = Store::start(Ways::Md5);
    let pc = Pc::new("mixed", &store);
    let ([id, other], json) = ([own_id(100), own_id(101)], PLAIN.replace("mp4", SIDECAR));
    store.put(PLAIN, WHOLE.to_vec());
    store.put(&json, sidecar(id, "Ace"));
    assert_eq!(pc.restores(), Some(1));
    let found = video_of(&pc);
    let copy = copy_at(&found);
    let delete = |id| delete_copy(pc.target.as_ref(), ClipId::from_u128(id), &copy);

    // Nobody can tell whose it is.
    store.remove(&json);
    assert_eq!((delete(id), deletes(&store)), (Ok(Deleted::Replaced), 0));
    store.put(&json, sidecar(other, "Ace"));
    assert_eq!((delete(id), deletes(&store), files_in(&store)), (Ok(Deleted::Replaced), 0, 2));

    // The clip then leaves the library, and the next look brings the one that lies there.
    let entry = read_listed(&found).unwrap();
    let own = (&entry, &AddonId::cloud_s3());
    patch_own_copy(&pc.library, own, &copy, |_gone| None).unwrap();
    assert_eq!(pc.restores(), Some(1));
    let now = library::scan(&pc.library).remote_only;
    assert_eq!((now.len(), now[0].id), (1, ClipId::from_u128(other)));
    assert_eq!((delete(other), files_in(&store)), (Ok(Deleted::Whole), 0));
}

/// Regression: with every batch of clips the whole bucket was listed anew, a thousand objects a request, to
/// see whether their videos were still there. Each video is asked for by itself.
#[test]
fn a_bucket_is_listed_once_however_many_clips_come_back() {
    let store = Store::start(Ways::Md5);
    let pc = Pc::new("many", &store);
    for number in 0..=BATCH {
        let video = format!("my/test/{number}.mp4");
        store.put(&video, WHOLE.to_vec());
        store.put(&video.replace("mp4", SIDECAR), sidecar(own_id(1000 + number as u128), "Ace"));
    }
    assert_eq!(pc.restores(), Some(BATCH + 1));
    let asked = store.asked();
    assert_eq!(asked.iter().filter(|own| own.query.contains_key("list-type")).count(), 1);
}

/// What comes back beside the videos counts to what the transfers hold in memory: a look that is stopped
/// while it would wait for room reads no picture and no track any more, and the next one goes on.
#[test]
fn a_look_takes_room_for_a_file_before_it_reads_it() {
    let store = Store::start(Ways::Md5);
    let (first, second) = (Pc::new("sends-room", &store), Pc::new("room", &store));
    let video = first.records(own_id(110), WHOLE);
    fs::write(video.with_extension(PICTURE), b"a picture").unwrap();
    let copy = first.sends(&video);
    let look = look_at(&second.paths, &second.target);
    let stop = Arc::clone(&look.stop);
    store.at_first(|asked| asked.object.ends_with(SIDECAR), move || stop.stop());
    let reads = |extension: &str| {
        let object = copy.sibling(extension).unwrap();
        store.asked().iter().filter(|own| own.method == "GET" && own.object == object).count()
    };
    look.run(&|_step| {});
    assert_eq!((reads(SIDECAR), reads(PICTURE)), (1, 0));
    assert_eq!((second.restores(), reads(PICTURE)), (Some(1), 1));
}

#[test]
fn a_batch_ends_with_its_clips_or_with_the_length_of_their_sidecars() {
    let clip = |bytes| {
        let beside = [(SIDECAR.to_owned(), File { bytes, ..File::default() })].into();
        Lying { video: File::default(), beside }
    };
    let half = LARGEST_SIDECAR / 2;
    let long = [half, half, 1, LARGEST_SIDECAR, 1].map(clip);
    let many: Vec<Lying> = (0..=BATCH).map(|_| clip(1)).collect();
    for (clips, wanted) in [(&long[..], &[2, 1, 1, 1][..]), (&many, &[BATCH, 1])] {
        let clips: Vec<&Lying> = clips.iter().collect();
        let mut left = &*clips;
        let batches = std::iter::from_fn(|| next_batch(&mut left)).map(<[_]>::len);
        assert_eq!(batches.collect::<Vec<_>>(), wanted);
    }
}

/// Regression: a clip that Amazon S3 keeps under a KMS key joined the library as a proven copy without the
/// checksum that proves it. Its `ETag` has the form of a sum and is none, so a Bring back refused the only
/// video as a wrong one. The checksum comes along. A clip without one is not taken for proven: it stays in
/// the bucket, and the user hears of it.
#[test]
fn a_clip_under_a_key_comes_back_by_its_checksum() {
    let store = Store::start(Ways::Keys);
    let mut pc = Pc::new("keys", &store);
    pc.target = target_that(&store.endpoint(), "my", true);
    for (number, name) in [(60, "Ace"), (61, "Old")] {
        store.put(&format!("my/test/{name}.mp4"), WHOLE.to_vec());
        store.put(&format!("my/test/{name}.json"), sidecar(own_id(number), name));
    }
    store.meets(|asked| {
        if asked.object.ends_with("Old.mp4") {
            // It went there without a checksum.
            asked.headers.remove("x-amz-checksum-mode");
        }
        Act::Serve
    });
    let steps = restored(&pc.paths, &pc.target);

    let video = video_of(&pc);
    let copy = copy_at(&video);
    let clock = ManualClock::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1));
    let (stop, progress) = (StopSignal::new(), Progress::new());
    let pace = Pace::new(&clock, &stop);
    let bringing = Bringing { copy: &copy, dest: &video, map: None, held: None };
    let transfer = Transfer::new(pc.target.as_ref(), &pace, &progress);
    let came = transfer.download(bringing, &|_, _| {}).unwrap();
    assert!(copy.verified && came.proven && fs::read(&video).unwrap() == WHOLE);

    let told = Looked { added: 1, missing: 1, unproven: 1, why: None };
    assert!(matches!(steps.last(), Some(Step::Ended(looked)) if *looked == told), "{steps:?}");
}

/// Regression: two uploads of one clip lay in the bucket, and the place could not prove the newer one. The
/// older one counted as settled by it when both were read in one batch, so the clip never joined the library,
/// though it can be brought back. The next one takes its turn, and another clip is not held up by it.
#[test]
fn the_older_upload_of_a_clip_comes_when_the_newer_one_is_not_proven() {
    let store = Store::start(Ways::Keys);
    let mut pc = Pc::new("older", &store);
    pc.target = target_that(&store.endpoint(), "my", true);
    // The newest first, as the bucket lists them.
    for (number, name) in [(62, "A"), (62, "B"), (62, "C"), (62, "D"), (63, "E"), (63, "F")] {
        store.put(&format!("my/test/{name}.mp4"), WHOLE.to_vec());
        store.put(&format!("my/test/{name}.json"), sidecar(own_id(number), name));
    }
    store.meets(|asked| {
        if ["A.mp4", "B.mp4"].iter().any(|own| asked.object.ends_with(own)) {
            // They went there without a checksum.
            asked.headers.remove("x-amz-checksum-mode");
        }
        Act::Serve
    });
    let steps = restored(&pc.paths, &pc.target);
    let mut came: Vec<String> = library::scan(&pc.library)
        .remote_only
        .iter()
        .map(|entry| CloudCopy::on(&entry.sidecar, &main_target()).unwrap().object)
        .collect();
    came.sort();
    assert_eq!(came, ["my/test/C.mp4", "my/test/E.mp4"]);
    let told = Looked { added: 2, missing: 2, unproven: 2, why: None };
    assert!(matches!(steps.last(), Some(Step::Ended(looked)) if *looked == told), "{steps:?}");
    assert_eq!(pc.restores(), Some(0));
}

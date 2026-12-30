//! A bucket on loopback that takes objects, lists what it holds and hands it out, the library filled
//! from it, and a clip's way there and back.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use bsp_cloud::secret::S3Keys;
use bsp_cloud::settings::S3Target as Place;
use bsp_cloud::target::fake::{Call, ROOT};
use bsp_cloud::target::s3::S3Target;
use bsp_cloud::verify::Md5;
use bsp_model::scratch;
use bsp_store::AppPaths;
use bsp_store::library::input::{input_path, remove_input};
use bsp_store::library::{cut_video, read_listed, rename, update_sidecar};

use super::*;
use crate::carry::town::{Town, bytes, y};
use crate::copies::test_support::Uploader;
use crate::deletes::delete_copy;

const NOW: WallTime = WallTime::from_unix_millis(1_795_000_000_000);

/// What the bucket holds, by name.
type Objects = Arc<Mutex<BTreeMap<String, Vec<u8>>>>;

/// A bucket that serves `objects` until the test process ends; its endpoint.
fn bucket(objects: &Objects) -> String {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let endpoint = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let objects = Arc::clone(objects);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let objects = Arc::clone(&objects);
            std::thread::spawn(move || serve(stream, &objects));
        }
    });
    endpoint
}

fn serve(mut stream: TcpStream, objects: &Objects) {
    let mut head = Vec::new();
    let mut byte = [0_u8; 1];
    while matches!(stream.read(&mut byte), Ok(1)) {
        head.push(byte[0]);
        if !head.ends_with(b"\r\n\r\n") {
            continue;
        }
        let request = String::from_utf8(std::mem::take(&mut head)).unwrap();
        let mut objects = objects.lock().unwrap();
        let name = name_of(&request);
        let (status, mut body) = match request.split(' ').next() {
            Some("PUT") => {
                let mut bytes = vec![0; length_of(&request)];
                stream.read_exact(&mut bytes).unwrap();
                objects.insert(name.clone(), bytes);
                ("200 OK", Vec::new())
            }
            Some("DELETE") => {
                objects.remove(&name);
                ("204 No Content", Vec::new())
            }
            _ => answer(&request, &objects),
        };
        let (length, etag) = (body.len(), Md5::of(objects.get(&name).unwrap_or(&body)));
        drop(objects);
        if request.starts_with("HEAD") {
            body.clear();
        }
        let head =
            format!("HTTP/1.1 {status}\r\nETag: \"{etag}\"\r\nContent-Length: {length}\r\n\r\n");
        if stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&body)).is_err() {
            return;
        }
    }
}

/// The object `request` is about.
fn name_of(request: &str) -> String {
    let name = request.split([' ', '?']).nth(1).unwrap_or_default().trim_start_matches("/bucket/");
    let signs = [("%20", " "), ("%28", "("), ("%29", ")")];
    signs.iter().fold(name.to_owned(), |name, (code, sign)| name.replace(code, sign))
}

/// The names in the bucket as people see them.
fn bare_names(objects: &Objects) -> Vec<String> {
    objects.lock().unwrap().keys().map(|own| bare(own)).collect()
}

/// The one video in the bucket.
fn video_in(objects: &Objects) -> String {
    objects.lock().unwrap().keys().find(|own| own.strip_suffix(".mp4").is_some()).unwrap().clone()
}

fn length_of(request: &str) -> usize {
    let mut lines = request.lines().filter_map(|line| line.split_once(": "));
    let length = lines.find(|(name, _)| name.eq_ignore_ascii_case("content-length"));
    length.map_or(0, |(_, value)| value.parse().unwrap())
}

fn answer(request: &str, objects: &BTreeMap<String, Vec<u8>>) -> (&'static str, Vec<u8>) {
    if request.contains("list-type=2") {
        let mut list = String::from("<ListBucketResult><IsTruncated>false</IsTruncated>");
        for (at, (name, bytes)) in objects.iter().enumerate() {
            let (size, etag) = (bytes.len(), listed_etag(bytes));
            write!(
                list,
                "<Contents><Key>{name}</Key><Size>{size}</Size><ETag>&quot;{etag}&quot;</ETag>\
                 <LastModified>2026-11-06T21:30:{at:02}.000Z</LastModified></Contents>"
            )
            .unwrap();
        }
        return ("200 OK", format!("{list}</ListBucketResult>").into_bytes());
    }
    match objects.get(&name_of(request)) {
        Some(bytes) if bytes == b"refused" => ("403 Forbidden", Vec::new()),
        Some(bytes) => ("200 OK", bytes.clone()),
        None => ("404 Not Found", Vec::new()),
    }
}

/// The `ETag` the bucket lists `bytes` under: their MD5, or for bytes it sealed with a key of its
/// own one that says nothing about them.
fn listed_etag(bytes: &[u8]) -> String {
    if bytes.starts_with(b"sealed") {
        return "a-tag-of-the-bucket's-own".to_owned();
    }
    Md5::of(bytes).to_string()
}

pub(super) fn sidecar(id: u128, title: &str) -> Vec<u8> {
    let id = ClipId::from_u128(id);
    format!(
        r#"{{"version":3,"id":"{id}","game":"test","game_name":"Test Game","kind":"auto",
        "title":"{title}","created":{id_ms},"duration":10,"video":{{"codec":"av1","width":1,
        "height":1,"frame_rate":{{"num":60,"den":1}},"bitrate":1}}}}"#,
        id_ms = 1_794_000_000_000_i64,
    )
    .into_bytes()
}

/// The bucket at `endpoint`, whose clips go to the folder `prefix`.
pub(super) fn target_of(endpoint: &str, prefix: &str) -> Arc<S3Target> {
    let place = Place {
        endpoint: endpoint.to_owned(),
        bucket: "bucket".to_owned(),
        prefix: prefix.to_owned(),
        ..Place::default()
    };
    let keys = S3Keys::new("test-access".to_owned(), "test-secret-0001".to_owned()).unwrap();
    Arc::new(S3Target::new(&place, &keys, false).unwrap())
}

pub(super) fn main_target() -> TargetId {
    TargetId::new("main").unwrap()
}

/// What a click on the page's button looks for.
pub(super) fn look_at(paths: &AppPaths, target: &Arc<S3Target>) -> Look {
    Look {
        library: Catalogue::of(paths),
        addon: AddonId::cloud_s3(),
        place: main_target(),
        label: "Test".to_owned(),
        reach: Reach::Bucket(Arc::clone(target)),
        known: Arc::new(Known::load(paths, &AddonId::cloud_s3())),
        wanted: Wanted::Everything,
        is_recheck: false,
        now: NOW,
        stop: Arc::default(),
        _alive: std::sync::mpsc::channel().0,
    }
}

/// What that click does.
pub(super) fn restored(paths: &AppPaths, target: &Arc<S3Target>) -> Vec<Step> {
    let look = look_at(paths, target);
    let steps = Mutex::new(Vec::new());
    look.run(&|step| steps.lock().unwrap().push(step));
    let mut steps = steps.into_inner().unwrap();
    // Two clips are added side by side, and either may tell its step first.
    steps.sort_by_key(|step| match step {
        Step::Adding { done, .. } => *done,
        Step::Gone(_) | Step::Ended(_) => usize::MAX,
    });
    steps
}

/// How many clips a click added that got to its end.
pub(super) fn added(steps: &[Step]) -> Option<usize> {
    match steps.last() {
        Some(Step::Ended(Looked { added, why: None, .. })) => Some(*added),
        _ => None,
    }
}

pub(super) fn uploader<'a>(paths: &'a AppPaths, target: &Arc<S3Target>) -> Uploader<'a> {
    Uploader {
        paths,
        addon: AddonId::cloud_s3(),
        target_id: main_target(),
        target: Arc::clone(target) as _,
        now: NOW,
    }
}

/// Regression: after Windows was set up again the clips in the user's bucket stayed out of the
/// library. Every whole clip comes back under its name with its picture; what is no clip, or is here
/// already, does not. A clip that cannot be read is told, the others came, and the next click brings
/// it.
#[test]
fn the_library_is_filled_from_the_bucket_and_goes_on_after_a_failure() {
    scratch::declare();
    let dir = std::env::temp_dir().join(format!("bsp-s3-restore-{}", std::process::id()));
    let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
    let objects = Objects::default();
    let put = |name: &str, bytes: &[u8]| {
        objects.lock().unwrap().insert(format!("my/{name}"), bytes.to_vec());
    };
    put("test/Ace.mp4", b"a whole video");
    put("test/Ace.jpg", b"a picture");
    put("test/Ace.json", &sidecar(1, "Ace"));
    // The same name from another folder: both stay.
    put("older/Ace.mp4", b"another one");
    put("older/Ace.json", &sidecar(2, "Ace too"));
    put("test/unfinished.mp4", b"no sidecar");
    put("test/notes.json", b"{}");
    put("holiday.mp4", b"not Backspin's");
    put("holiday.json", b"{}");
    put("test/Later.mp4", b"video");
    put("test/Later.json", b"refused");

    let target = target_of(&bucket(&objects), "my");
    let click = || restored(&paths, &target);

    let steps = click();
    let [
        Step::Adding { done: 0, total: 4, added: None },
        Step::Adding { done: 1, total: 4, added: None },
        Step::Adding { done: 4, total: 4, added: Some(_) },
        Step::Ended(Looked { added: 2, why: Some(_), .. }),
    ] = steps.as_slice()
    else {
        panic!("{steps:?}")
    };
    let found = library::scan(&Catalogue::of(&paths));
    assert!(found.entries.is_empty() && found.notes.is_empty(), "{:?}", found.notes);
    let mut names: Vec<_> = found
        .remote_only
        .iter()
        .map(|entry| entry.video_path.file_name().unwrap().to_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["Ace (2).mp4", "Ace.mp4"]);
    let ace = found.remote_only.iter().find(|entry| entry.id == ClipId::from_u128(1)).unwrap();
    assert_eq!(fs::read(ace.video_path.with_extension("jpg")).unwrap(), b"a picture");
    let copy = CloudCopy::on(&ace.sidecar, &main_target()).unwrap();
    assert_eq!((&*copy.object, copy.size), ("my/test/Ace.mp4", ByteSize::from_bytes(13)));
    assert_eq!(copy.sibling("json").as_deref(), Some("my/test/Ace.json"));

    put("test/Later.json", &sidecar(3, "Later"));
    let steps = click();
    assert_eq!(added(&steps), Some(1), "{steps:?}");
    let steps = click();
    assert_eq!(added(&steps), Some(0), "{steps:?}");
    assert_eq!(library::scan(&Catalogue::of(&paths)).remote_only.len(), 3);
    drop(fs::remove_dir_all(&dir));
}

/// A clip joins the library under the name it had, whatever mark its name in the bucket has, of this build or
/// of the one before; its copy names the object as it is.
#[test]
fn a_clip_from_the_bucket_is_called_as_it_was() {
    scratch::declare();
    let dir = std::env::temp_dir().join(format!("bsp-s3-named-{}", std::process::id()));
    let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
    let objects = Objects::default();
    let marks =
        [(1, "Ace (x0123456789abcdef)"), (2, "Triple (a2c5baa80014e7c0)"), (3, "Clutch (2)")];
    for (id, name) in marks {
        let files = [("mp4", b"a whole video".to_vec()), ("json", sidecar(id, "Named"))];
        for (extension, bytes) in files {
            objects.lock().unwrap().insert(format!("my/test/{name}.{extension}"), bytes);
        }
    }
    let steps = restored(&paths, &target_of(&bucket(&objects), "my"));
    assert_eq!(added(&steps), Some(3), "{steps:?}");
    let found = library::scan(&Catalogue::of(&paths)).remote_only;
    for ((id, name), called) in marks.into_iter().zip(["Ace", "Triple", "Clutch (2)"]) {
        let entry = found.iter().find(|entry| entry.id == ClipId::from_u128(id)).unwrap();
        assert_eq!(entry.video_path.file_stem().unwrap(), called);
        let copy = CloudCopy::on(&entry.sidecar, &main_target()).unwrap();
        assert_eq!(copy.object, format!("my/test/{name}.mp4"));
    }
    drop(fs::remove_dir_all(&dir));
}

/// Regression: every clip found in a bucket joined the library as a proven copy, also one whose
/// `ETag` says nothing about its bytes, and a proven copy is a reason to delete another one. Such a
/// clip stays where it is, and the user hears of it.
#[test]
fn a_clip_whose_etag_proves_nothing_stays_in_the_bucket_and_is_told() {
    scratch::declare();
    let dir = std::env::temp_dir().join(format!("bsp-s3-opaque-{}", std::process::id()));
    let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
    let objects = Objects::default();
    for (name, bytes) in [
        ("test/Plain.mp4", b"a whole video".to_vec()),
        ("test/Plain.json", sidecar(1, "Plain")),
        ("test/Sealed.mp4", b"sealed by the bucket".to_vec()),
        ("test/Sealed.json", sidecar(2, "Sealed")),
    ] {
        objects.lock().unwrap().insert(format!("my/{name}"), bytes);
    }

    let steps = restored(&paths, &target_of(&bucket(&objects), "my"));
    let told = Looked { added: 1, missing: 1, unproven: 1, why: None };
    assert!(matches!(steps.last(), Some(Step::Ended(looked)) if *looked == told), "{steps:?}");
    let found = library::scan(&Catalogue::of(&paths));
    assert_eq!(
        found.remote_only.iter().map(|entry| entry.id).collect::<Vec<_>>(),
        [ClipId::from_u128(1)]
    );
    assert!(CloudCopy::on(&found.remote_only[0].sidecar, &main_target()).unwrap().verified);
    drop(fs::remove_dir_all(&dir));
}

/// Regression: the recorded input stayed on this PC, and a title or a tag set after the upload never
/// reached the bucket. The track goes along; what changed follows under the names of the video's
/// object, though the clip has another name here and new clips go to another folder; a clip that
/// went up without its track gets it; and the library that is gone comes back with all of it.
#[test]
fn a_clip_comes_back_with_everything_that_belonged_to_it() {
    scratch::declare();
    let dir = std::env::temp_dir().join(format!("bsp-s3-whole-{}", std::process::id()));
    let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
    let objects = Objects::default();
    let names = || bare_names(&objects);
    let endpoint = bucket(&objects);
    let of_process = u128::from(std::process::id()) << 64;
    let made = |number: u128, stem: &str, title: &str| {
        let video = paths.clips_dir().join("test").join(format!("{stem}.mp4"));
        fs::create_dir_all(video.parent().unwrap()).unwrap();
        fs::write(&video, format!("the video {stem}")).unwrap();
        fs::write(video.with_extension("json"), sidecar(of_process | number, title)).unwrap();
        video
    };
    let (first, second) = (made(1, "Ace", "Ace"), made(2, "Old", "Old"));
    let track: Vec<u8> = (0..100_000_u32).map(|at| at.to_le_bytes()[0]).collect();
    fs::write(input_path(&first), &track).unwrap();
    let target = target_of(&endpoint, "my");
    let of = |target: &Arc<S3Target>| uploader(&paths, target);
    for video in [&first, &second] {
        of(&target).send(video);
    }
    let sent = ["my/test/Ace.bspinput", "my/test/Ace.json", "my/test/Ace.mp4", "my/test/Old.json"];
    assert_eq!(names()[..4], sent);
    assert_eq!(of(&target).follow(), 0, "all of it is up");

    let entry = library::read_entry(&first).unwrap();
    let entry = update_sidecar(&Catalogue::of(&paths), &entry, |sidecar| {
        sidecar.tags = vec!["clutch".into()];
    })
    .unwrap();
    rename(&Catalogue::of(&paths), &entry, "Clutch").unwrap();
    fs::write(input_path(&second), b"a track").unwrap();
    let elsewhere = target_of(&endpoint, "another folder");
    assert_eq!((of(&elsewhere).follow(), of(&elsewhere).follow()), (2, 0), "each once");
    let all = names();
    assert_eq!((all.len(), all.iter().all(|name| name.starts_with("my/"))), (6, true), "{all:?}");

    fs::remove_dir_all(paths.clips_dir()).unwrap();
    let uploader = of(&target);
    let steps = restored(&paths, &target);
    assert_eq!(added(&steps), Some(2), "{steps:?}");
    let found = library::scan(&Catalogue::of(&paths)).remote_only;
    let back = found.iter().find(|entry| entry.id == ClipId::from_u128(of_process | 1)).unwrap();
    assert_eq!(fs::read(input_path(&back.video_path)).unwrap(), track);
    assert_eq!(
        (back.sidecar.title.as_deref(), &*back.sidecar.tags),
        (Some("Clutch"), &["clutch".to_owned()][..])
    );
    let old = found.iter().find(|entry| entry.id != back.id).unwrap();
    assert_eq!(fs::read(input_path(&old.video_path)).unwrap(), b"a track");
    assert_eq!(uploader.follow(), 0, "what came back is what is there");

    fs::remove_file(input_path(&back.video_path)).unwrap();
    let steps = restored(&paths, &target);
    assert_eq!(added(&steps), Some(0), "{steps:?}");
    assert_eq!(fs::read(input_path(&back.video_path)).unwrap(), track, "in the same look");

    // Removed for good: it still lies there, and a clip that is here does not take it; then it goes, and
    // the clip stays without one.
    remove_input(&Catalogue::of(&paths), &read_listed(&old.video_path).unwrap()).unwrap();
    let steps = restored(&paths, &target);
    assert_eq!(added(&steps), Some(0), "{steps:?}");
    assert!(
        !input_path(&old.video_path).exists() && names().contains(&"my/test/Old.bspinput".into())
    );
    assert_eq!((uploader.follow(), uploader.follow()), (1, 0));
    assert!(!names().contains(&"my/test/Old.bspinput".into()));
    let copy = CloudCopy::on(&read_listed(&old.video_path).unwrap().sidecar, &main_target());
    let track = copy.unwrap().sibling("bspinput").unwrap();
    objects.lock().unwrap().insert(track, b"a track".to_vec());
    fs::remove_dir_all(paths.clips_dir()).unwrap();
    let steps = restored(&paths, &target);
    assert_eq!(added(&steps), Some(2), "{steps:?}");
    assert!(!input_path(&old.video_path).exists());
    // Regression: one that lies there when the library comes back was recorded as the clip's by its name
    // and deleted, whoever had put it there.
    assert_eq!(uploader.follow(), 0, "nobody knows whose it is");

    let copy = CloudCopy::on(&read_listed(&back.video_path).unwrap().sidecar, &main_target());
    delete_copy(target.as_ref(), back.id, &copy.unwrap()).unwrap();
    assert_eq!(names(), ["my/test/Old.bspinput", "my/test/Old.json", "my/test/Old.mp4"]);
    drop(fs::remove_dir_all(&dir));
}

/// A video replaced by one without an input track gets none of the old one's from the bucket: not
/// before it went up, not after, though a delete there broke off and one lies beside the new one.
#[test]
fn a_new_video_never_gets_the_track_of_the_old_one() {
    scratch::declare();
    let dir = std::env::temp_dir().join(format!("bsp-s3-trim-{}", std::process::id()));
    let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
    let objects = Objects::default();
    let video = paths.clips_dir().join("test").join("Ace.mp4");
    fs::create_dir_all(video.parent().unwrap()).unwrap();
    fs::write(&video, b"the whole video").unwrap();
    let id = u128::from(std::process::id()) << 64 | 9;
    fs::write(video.with_extension("json"), sidecar(id, "Ace")).unwrap();
    fs::write(input_path(&video), b"track").unwrap();
    let target = target_of(&bucket(&objects), "my");
    let upload = || uploader(&paths, &target).send(&video);
    upload();
    let first = video_in(&objects);
    assert_eq!(bare_names(&objects)[0], "my/test/Ace.bspinput");

    let new = video.with_file_name("new.tmp");
    fs::write(&new, b"a part").unwrap();
    let entry = library::read_entry(&video).unwrap();
    cut_video(&Catalogue::of(&paths), &entry, (&new, None), |_| {}).unwrap();
    let looks = || {
        let steps = restored(&paths, &target);
        assert_eq!(added(&steps), Some(0), "{steps:?}");
        assert!(!input_path(&video).exists());
    };
    looks();
    upload();
    assert_eq!(bare_names(&objects), ["my/test/Ace.json", "my/test/Ace.mp4"], "the old one went");
    let second = video_in(&objects);
    assert_ne!(first, second);
    for video in [first, second] {
        objects.lock().unwrap().insert(video.replace(".mp4", ".bspinput"), b"track".to_vec());
    }
    looks();
    drop(fs::remove_dir_all(&dir));
}

/// A library that was moved is whole at the new place alone, also when the program ended in the middle: a PC
/// that has nothing gets every clip from there, with every byte of its video and of what lies beside it.
#[test]
fn a_moved_library_comes_back_from_where_it_went() {
    let town = Town::new("missing-moved", 6);
    town.comes("y", &town.y);
    for at in 0..6 {
        town.puts_beside(at, "jpg", format!("picture {at}").as_bytes());
        town.puts_beside(at, "bspinput", format!("keys {at}").as_bytes());
    }
    let (first, _hears) = town.carrier();
    let first = Arc::new(first);
    let stops = Arc::downgrade(&first);
    town.x.meanwhile(Call::Delete, move |_x| stops.upgrade().unwrap().stop());
    first.start(town.order(y())).unwrap();
    first.rest();
    drop(first);
    let (next, _hears) = town.carrier();
    next.go_on();
    next.rest();
    let shown = next.shown().unwrap();
    assert_eq!((shown.done, shown.failed.len(), town.x.objects().len()), (6, 0, 0));

    let there = town.y.objects().into_iter().map(|own| (own.clone(), town.y.object(&own).unwrap()));
    let objects = Objects::new(Mutex::new(there.collect()));
    let dir = town.dir.join("another-pc");
    let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
    let went = restored(&paths, &target_of(&bucket(&objects), ROOT));
    assert_eq!(added(&went), Some(6));
    let clips = library::scan(&Catalogue::of(&paths)).remote_only;
    assert_eq!(clips.len(), 6);
    for (at, (id, _)) in town.clips.iter().enumerate() {
        let own = clips.iter().find(|own| own.id == *id).unwrap();
        let copy = CloudCopy::on(&own.sidecar, &main_target()).unwrap();
        let video = objects.lock().unwrap()[&copy.object].clone();
        assert_eq!(video, bytes(u32::try_from(at).unwrap()), "clip {at}");
        for (extension, what) in [("jpg", "picture"), ("bspinput", "keys")] {
            let here = fs::read(own.video_path.with_extension(extension)).unwrap();
            assert_eq!(here, format!("{what} {at}").into_bytes(), "clip {at}");
        }
    }
}

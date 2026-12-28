//! A bucket on loopback that takes objects, lists what it holds and hands it out, the library filled
//! from it, and a clip's way there and back.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use bsp_addon_kit::beside::{Behind, delete_copy};
use bsp_addon_kit::uploads::jobs::{Places, Row};
use bsp_addon_kit::uploads::line::Address;
use bsp_cloud::secret::S3Keys;
use bsp_cloud::settings::{S3Target as Place, TargetKind};
use bsp_cloud::verify::Md5;
use bsp_cloud::wait::Timing;
use bsp_model::addon::AddonId;
use bsp_model::scratch;
use bsp_model::time::{ManualClock, Timestamp};
use bsp_model::units::ByteSize;
use bsp_store::library::input::{input_path, remove_input};
use bsp_store::library::{read_listed, rename, replace_video, update_sidecar};

use super::*;
use crate::upload::work::{self, Bench, Job, Outcome};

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
        let name = name_of(&request).to_owned();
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
fn name_of(request: &str) -> &str {
    request.split([' ', '?']).nth(1).unwrap_or_default().trim_start_matches("/bucket/")
}

fn length_of(request: &str) -> usize {
    let mut lines = request.lines().filter_map(|line| line.split_once(": "));
    let length = lines.find(|(name, _)| name.eq_ignore_ascii_case("content-length"));
    length.map_or(0, |(_, value)| value.parse().unwrap())
}

fn answer(request: &str, objects: &BTreeMap<String, Vec<u8>>) -> (&'static str, Vec<u8>) {
    if request.contains("versions") {
        return ("501 Not Implemented", Vec::new());
    }
    if request.contains("list-type=2") {
        let mut list = String::from("<ListBucketResult><IsTruncated>false</IsTruncated>");
        for (at, (name, bytes)) in objects.iter().enumerate() {
            let (size, etag) = (bytes.len(), Md5::of(bytes));
            write!(
                list,
                "<Contents><Key>{name}</Key><Size>{size}</Size><ETag>&quot;{etag}&quot;</ETag>\
                 <LastModified>2026-11-06T21:30:{at:02}.000Z</LastModified></Contents>"
            )
            .unwrap();
        }
        return ("200 OK", format!("{list}</ListBucketResult>").into_bytes());
    }
    match objects.get(name_of(request)) {
        Some(bytes) if bytes == b"refused" => ("403 Forbidden", Vec::new()),
        Some(bytes) => ("206 Partial Content", bytes.clone()),
        None => ("404 Not Found", Vec::new()),
    }
}

fn sidecar(id: u128, title: &str) -> Vec<u8> {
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
fn config_of(endpoint: String, prefix: &str) -> CloudTarget {
    CloudTarget {
        id: TargetId::new("main").unwrap(),
        name: "Test".to_owned(),
        kind: TargetKind::S3(Place {
            endpoint,
            bucket: "bucket".to_owned(),
            prefix: prefix.to_owned(),
            ..Place::default()
        }),
        after_upload: bsp_cloud::settings::AfterUpload::Keep,
        last_check: None,
    }
}

fn target_of(config: &CloudTarget) -> S3Target {
    let keys = S3Keys::new("test-access".to_owned(), "test-secret-0001".to_owned()).unwrap();
    S3Target::of(config, &keys).unwrap()
}

/// What a click on the page's button does.
fn restored(paths: &AppPaths, config: &CloudTarget, target: &S3Target) -> Vec<Step> {
    let stop = StopSignal::new();
    let now = WallTime::from_unix_millis(1_795_000_000_000);
    let restore = Restore { paths, config, target, stop: &stop, now };
    let steps = Mutex::new(Vec::new());
    restore.run(&|step| steps.lock().unwrap().push(step));
    steps.into_inner().unwrap()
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

    let config = config_of(bucket(&objects), "my");
    let target = target_of(&config);
    let click = || restored(&paths, &config, &target);

    let steps = click();
    let [
        Step::Clips { done: 0, total: 4, added: None },
        Step::Clips { done: 1, total: 4, added: None },
        Step::Clips { done: 4, total: 4, added: Some(_) },
        Step::Ended { added: 2, why: Some(_) },
    ] = steps.as_slice()
    else {
        panic!("{steps:?}")
    };
    let found = library::scan(&paths);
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
    let copy = CloudCopy::on(&ace.sidecar, &config.id).unwrap();
    assert_eq!((&*copy.object, copy.size), ("my/test/Ace.mp4", ByteSize::from_bytes(13)));
    assert_eq!(copy.sibling("json").as_deref(), Some("my/test/Ace.json"));

    put("test/Later.json", &sidecar(3, "Later"));
    let steps = click();
    assert!(matches!(steps.last(), Some(Step::Ended { added: 1, why: None })), "{steps:?}");
    let steps = click();
    assert!(matches!(steps.last(), Some(Step::Ended { added: 0, why: None })), "{steps:?}");
    assert_eq!(library::scan(&paths).remote_only.len(), 3);
    drop(fs::remove_dir_all(&dir));
}

/// The uploader's work on the library of `paths` against `config`.
struct Uploader<'a> {
    paths: &'a AppPaths,
    config: CloudTarget,
}

impl Uploader<'_> {
    fn run(&self, job: Job) {
        let wall = WallTime::from_unix_millis(1_795_000_000_000);
        let bench = Bench {
            paths: self.paths.clone(),
            clock: Arc::new(ManualClock::new(Timestamp::from_hns(1), wall)),
            target: Arc::new(target_of(&self.config)),
            address: Address::Known(Ipv4Addr::LOCALHOST.into()),
            config: self.config.clone(),
            seat: Row::new(Places::One).seat(Timing::Speed(1), false),
        };
        let went = match work::run(job, &bench) {
            Outcome::Clip { result, .. } => result.map(|stored| assert!(stored.verified)),
            Outcome::Beside { result, .. } => result,
            _ => Ok(()),
        };
        went.unwrap();
    }

    /// Sends what changed beside the clips that are up; how many clips that were.
    fn follow(&self) -> usize {
        let scan = library::scan(self.paths);
        let mut behind = Behind::default();
        let of_us = (&AddonId::cloud_s3(), &self.config.id);
        let now = WallTime::from_unix_millis(1_795_000_000_000);
        behind.read((&scan.entries, &scan.remote_only), of_us, now, |_| false);
        for (clip, video) in behind.clips() {
            self.run(Job::Beside(*clip, video.clone()));
        }
        behind.clips().len()
    }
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
    let names = || objects.lock().unwrap().keys().cloned().collect::<Vec<_>>();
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
    let mut uploader = Uploader { paths: &paths, config: config_of(endpoint.clone(), "my") };
    for video in [&first, &second] {
        let entry = library::read_entry(video).unwrap();
        uploader.run(Job::Clip(Box::new(entry)));
    }
    let sent = ["my/test/Ace.bspinput", "my/test/Ace.json", "my/test/Ace.mp4", "my/test/Old.json"];
    assert_eq!(names()[..4], sent);
    assert_eq!(uploader.follow(), 0, "all of it is up");

    let entry = library::read_entry(&first).unwrap();
    let entry = update_sidecar(&entry, |sidecar| sidecar.tags = vec!["clutch".into()]).unwrap();
    rename(&entry, "Clutch").unwrap();
    fs::write(input_path(&second), b"a track").unwrap();
    uploader.config = config_of(endpoint.clone(), "another folder");
    assert_eq!((uploader.follow(), uploader.follow()), (2, 0), "each once");
    let all = names();
    assert_eq!((all.len(), all.iter().all(|name| name.starts_with("my/"))), (6, true), "{all:?}");

    fs::remove_dir_all(paths.clips_dir()).unwrap();
    uploader.config = config_of(endpoint, "my");
    let target = target_of(&uploader.config);
    let steps = restored(&paths, &uploader.config, &target);
    assert!(matches!(steps.last(), Some(Step::Ended { added: 2, why: None })), "{steps:?}");
    let found = library::scan(&paths).remote_only;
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
    let steps = restored(&paths, &uploader.config, &target);
    assert!(matches!(steps.last(), Some(Step::Ended { added: 0, why: None })), "{steps:?}");
    assert_eq!(fs::read(input_path(&back.video_path)).unwrap(), track, "in the same look");

    // Removed for good: it still lies there, and neither a clip that is here nor a library that
    // comes back takes it; then it goes, and the clip stays without one.
    remove_input(&read_listed(&old.video_path).unwrap()).unwrap();
    let steps = restored(&paths, &uploader.config, &target);
    assert!(matches!(steps.last(), Some(Step::Ended { added: 0, why: None })), "{steps:?}");
    assert!(
        !input_path(&old.video_path).exists() && names().contains(&"my/test/Old.bspinput".into())
    );
    assert_eq!((uploader.follow(), uploader.follow()), (1, 0));
    assert!(!names().contains(&"my/test/Old.bspinput".into()));
    objects.lock().unwrap().insert("my/test/Old.bspinput".to_owned(), b"a track".to_vec());
    fs::remove_dir_all(paths.clips_dir()).unwrap();
    let steps = restored(&paths, &uploader.config, &target);
    assert!(matches!(steps.last(), Some(Step::Ended { added: 2, why: None })), "{steps:?}");
    assert!(!input_path(&old.video_path).exists());
    assert_eq!((uploader.follow(), uploader.follow()), (1, 0), "the copy that came back names it");

    let copy = CloudCopy::on(&read_listed(&back.video_path).unwrap().sidecar, &uploader.config.id);
    delete_copy(&target, &copy.unwrap()).unwrap();
    assert_eq!(names(), ["my/test/Old.json", "my/test/Old.mp4"]);
    drop(fs::remove_dir_all(&dir));
}

/// A video replaced by one without an input track gets none of the old one's from the bucket: not
/// before it went up, not after, though a delete there broke off.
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
    let uploader = Uploader { paths: &paths, config: config_of(bucket(&objects), "my") };
    let upload = || uploader.run(Job::Clip(Box::new(library::read_entry(&video).unwrap())));
    let track_is_there = || objects.lock().unwrap().contains_key("my/test/Ace.bspinput");
    upload();
    assert!(track_is_there());

    let new = video.with_file_name("new.tmp");
    fs::write(&new, b"a part").unwrap();
    replace_video(&library::read_entry(&video).unwrap(), &new, |_| {}).unwrap();
    let target = target_of(&uploader.config);
    let looks = || {
        let steps = restored(&paths, &uploader.config, &target);
        assert!(matches!(steps.last(), Some(Step::Ended { added: 0, why: None })), "{steps:?}");
        assert!(!input_path(&video).exists());
    };
    looks();
    upload();
    assert!(!track_is_there());
    objects.lock().unwrap().insert("my/test/Ace.bspinput".to_owned(), b"track".to_vec());
    looks();
    drop(fs::remove_dir_all(&dir));
}

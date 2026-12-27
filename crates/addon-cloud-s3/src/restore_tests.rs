//! A bucket on loopback that lists what it holds and hands it out, and the library filled from it.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use bsp_cloud::secret::S3Keys;
use bsp_cloud::settings::{S3Target as Place, TargetKind};
use bsp_model::scratch;
use bsp_model::units::ByteSize;

use super::*;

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
        let (status, body) = answer(&request, &objects.lock().unwrap());
        let length = body.len();
        let head = format!("HTTP/1.1 {status}\r\nETag: \"e\"\r\nContent-Length: {length}\r\n\r\n");
        if stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&body)).is_err() {
            return;
        }
    }
}

fn answer(request: &str, objects: &BTreeMap<String, Vec<u8>>) -> (&'static str, Vec<u8>) {
    if request.contains("list-type=2") {
        let mut list = String::from("<ListBucketResult><IsTruncated>false</IsTruncated>");
        for (at, (name, bytes)) in objects.iter().enumerate() {
            let size = bytes.len();
            write!(
                list,
                "<Contents><Key>{name}</Key><Size>{size}</Size><ETag>&quot;e&quot;</ETag>\
                 <LastModified>2026-11-06T21:30:{at:02}.000Z</LastModified></Contents>"
            )
            .unwrap();
        }
        return ("200 OK", format!("{list}</ListBucketResult>").into_bytes());
    }
    let path = request.split([' ', '?']).nth(1).unwrap_or_default();
    match objects.get(path.trim_start_matches("/bucket/")) {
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

    let config = CloudTarget {
        id: TargetId::new("main").unwrap(),
        name: "Test".to_owned(),
        kind: TargetKind::S3(Place {
            endpoint: bucket(&objects),
            bucket: "bucket".to_owned(),
            prefix: "my".to_owned(),
            ..Place::default()
        }),
        after_upload: bsp_cloud::settings::AfterUpload::Keep,
        last_check: None,
    };
    let keys = S3Keys::new("test-access".to_owned(), "test-secret-0001".to_owned()).unwrap();
    let target = S3Target::of(&config, &keys).unwrap();
    let click = || {
        let stop = StopSignal::new();
        let now = WallTime::from_unix_millis(1_795_000_000_000);
        let restore = Restore { paths: &paths, config: &config, target: &target, stop: &stop, now };
        let steps = Mutex::new(Vec::new());
        restore.run(&|step| steps.lock().unwrap().push(step));
        steps.into_inner().unwrap()
    };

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

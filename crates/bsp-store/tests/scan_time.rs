//! The library scan's time on a synthetic library: `BSP_SCAN_CLIPS` clips (2,000 by default,
//! our own number, ten times the 204 clips of a real library) in a temp folder, a third of them
//! with two copies of version 4 (`cloud`), a tenth of those only in the cloud. Prints the
//! median of five scans without the index and of five with it.
//!
//! `cargo test --release -p bsp-store --test scan_time -- --ignored --nocapture`

use std::fs;
use std::path::Path;

use bsp_model::time::{Clock, QpcClock, TimeSpan};
use bsp_store::AppPaths;
use bsp_store::library::scan;

const SIDECAR: &str = r#"{"version":4,"id":"ID","game":"cs2","game_name":"Counter-Strike 2",
"kind":"auto","created":1794000615250,"duration":30000000,"video":{"codec":"av1",
"width":2560,"height":1440,"frame_rate":{"num":144,"den":1},"bitrate":100000000},
"audio":[{"kind":"game","sample_rate":48000,"channels":2}],
"markers":[{"kind":"kill","headshot":false,"at":20000000,"source":"game_api","confidence":100}],
"title":"Clip","tags":[],"labels":[],"facets":[{"kind":"map","value":"de_mirage"}]CLOUD}"#;

const CLOUD: &str = r#","cloud":[{"target":"r2","object":"backspin/cs2/NAME.mp4",
"size":SIZE,"file_modified":0,"etag":"\"9b2cf535f27731c974343645a3985328-12\"",
"uploaded":1794086400000,"verified":true},{"target":"b2","object":"clips/cs2/NAME.mp4",
"size":SIZE,"file_modified":0,"etag":"\"abc\"","uploaded":1794090000000,"verified":false}]"#;

/// Why a write into the test's own temp folder cannot fail in a sound run.
const OWN: &str = "the test's own temp folder takes files";

fn write_library(clips: &Path, count: u32) {
    let folder = clips.join("Counter-Strike 2");
    fs::create_dir_all(&folder).expect(OWN);
    for n in 0..count {
        let name = format!("Counter-Strike 2 2026-11-07 12-10-{n:05} Kill");
        let video = folder.join(format!("{name}.mp4"));
        let copies = n % 3 == 0;
        let only_remote = copies && n % 30 == 0;
        if !only_remote {
            fs::write(&video, [0_u8; 64]).expect(OWN);
        }
        let cloud =
            if copies { CLOUD.replace("NAME", &name).replace("SIZE", "64") } else { String::new() };
        let json =
            SIDECAR.replace("ID", &format!("{:032x}", u128::from(n) + 1)).replace("CLOUD", &cloud);
        fs::write(video.with_extension("json"), json).expect(OWN);
    }
}

fn median(mut times: Vec<TimeSpan>) -> TimeSpan {
    times.sort();
    times[times.len() / 2]
}

#[test]
#[ignore = "bench: writes a synthetic library to the temp folder and times its scan"]
fn bench_scan_of_a_synthetic_library() {
    let count = std::env::var("BSP_SCAN_CLIPS").ok().and_then(|n| n.parse().ok()).unwrap_or(2000);
    let root = std::env::temp_dir().join(format!("bsp-store-scan-time-{}", std::process::id()));
    let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
    write_library(paths.clips_dir(), count);
    let clock = QpcClock;
    let timed = |with_index: bool| {
        let mut times = Vec::new();
        for _run in 0..5 {
            if !with_index {
                let _none_yet = fs::remove_file(paths.library_index_file());
            }
            let start = clock.now();
            let library = scan(&paths);
            times.push(clock.now().since(start));
            assert_eq!(u32::try_from(library.entries.len()).unwrap(), count - count.div_ceil(30));
        }
        median(times)
    };
    let cold = timed(false);
    let warm = timed(true);
    println!(
        "scan of {count} clips: {} ms without the index, {} ms with it",
        cold.as_millis(),
        warm.as_millis()
    );
    fs::remove_dir_all(&root).unwrap();
}

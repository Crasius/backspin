//! What the catalogue costs on a synthetic library: `BSP_SCAN_CLIPS` clips (5,000 by default) in
//! 20 game folders of a temp folder, a third of them with two copies of version 4 (`cloud`), a tenth
//! of those only in the cloud, each with a picture. Prints medians: the first look, a look that
//! finds nothing, the whole library read by a program that just started, a whole scan, the news of
//! one change, a change with and without its step, and what the library takes on the disk and in
//! memory. A second process reads each step to tell how long it was on its way.
//!
//! `cargo test --release -p bsp-store --test measure_catalogue -- --ignored --nocapture`

use std::fs;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::Path;
use std::process::{Command, Stdio};

use bsp_model::time::{Clock, QpcClock, TimeSpan};
use bsp_store::AppPaths;
use bsp_store::library::catalogue::{Catalogue, Reader};
use bsp_store::library::{ClipEntry, picture, scan, update_sidecar};
use bsp_testkit::{CountingAllocator, count_held};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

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
/// Tells the second process its library.
const ROOT_ENV: &str = "BSP_CATALOGUE_ROOT";
/// How often each cost is taken.
const RUNS: usize = 9;

fn paths_in(root: &Path) -> AppPaths {
    AppPaths::new(root.join("config"), root.join("local"), root.join("clips"))
}

fn write_library(clips: &Path, count: u32) {
    for game in 0..20 {
        fs::create_dir_all(clips.join(format!("game-{game}"))).expect(OWN);
    }
    for n in 0..count {
        let folder = clips.join(format!("game-{}", n % 20));
        let name = format!("Counter-Strike 2 2026-11-07 12-10-{n:05} Kill");
        let video = folder.join(format!("{name}.mp4"));
        let copies = n % 3 == 0;
        let only_remote = copies && n % 30 == 0;
        if !only_remote {
            fs::write(&video, [0_u8; 64]).expect(OWN);
        }
        fs::write(picture::picture_path(&video), [0_u8; 256]).expect(OWN);
        let cloud =
            if copies { CLOUD.replace("NAME", &name).replace("SIZE", "64") } else { String::new() };
        let json =
            SIDECAR.replace("ID", &format!("{:032x}", u128::from(n) + 1)).replace("CLOUD", &cloud);
        fs::write(video.with_extension("json"), json).expect(OWN);
    }
}

/// The median of [`RUNS`] runs of `run`, in milliseconds.
fn median(mut run: impl FnMut() -> TimeSpan) -> f64 {
    let mut times: Vec<TimeSpan> = (0..RUNS).map(|_| run()).collect();
    times.sort();
    times[times.len() / 2].as_secs_f64() * 1000.0
}

fn timed<T>(run: impl FnOnce() -> T) -> (TimeSpan, T) {
    let start = QpcClock.now();
    let own = run();
    (QpcClock.now().since(start), own)
}

/// The second process: prints when it has read each step it was woken for.
#[test]
#[ignore = "measure: the reader of `the_catalogue_of_a_synthetic_library`, which starts it"]
fn reader() {
    let Some(root) = std::env::var_os(ROOT_ENV) else { return };
    let library = Catalogue::of(&paths_in(Path::new(&root)));
    let bell = library.bell(Reader::Host).expect("the session takes an event");
    let mut mark = library.read(None).mark;
    println!("\nreads");
    loop {
        bell.wait().expect("the event is the reader's own");
        let news = library.read(mark);
        mark = news.mark;
        println!("\nread {} {}", news.clips.len(), QpcClock.now().as_hns());
    }
}

/// The median time from the return of a change to the end of its reading in the second process.
fn on_its_way((library, root): (&Catalogue, &Path), entry: &ClipEntry) -> f64 {
    let mut child = Command::new(std::env::current_exe().expect("this test has a file"))
        .args(["--ignored", "--exact", "reader", "--nocapture"])
        .env(ROOT_ENV, root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .expect("this test starts twice");
    let mut out = BufReader::new(child.stdout.take().expect("piped")).lines();
    let mut next = |word: &str| loop {
        let line = out.next().expect("the reader goes on").expect("it speaks UTF-8");
        if let Some(rest) = line.strip_prefix(word) {
            break rest.trim().to_owned();
        }
    };
    next("reads");
    let way = median(|| {
        update_sidecar(library, entry, |own| own.favourite = !own.favourite).expect(OWN);
        let done = QpcClock.now().as_hns();
        let read = next("read 1");
        TimeSpan::from_hns(read.parse::<i64>().expect("a time") - done)
    });
    child.kill().expect("the reader runs");
    child.wait().expect("the reader ends");
    way
}

#[test]
#[ignore = "measure: the catalogue of a synthetic library in the temp folder"]
fn the_catalogue_of_a_synthetic_library() {
    let count = std::env::var("BSP_SCAN_CLIPS").ok().and_then(|n| n.parse().ok()).unwrap_or(5000);
    let root = std::env::temp_dir().join(format!("bsp-store-catalogue-{}", std::process::id()));
    let paths = paths_in(&root);
    write_library(paths.clips_dir(), count);
    let mut out = std::io::stdout().lock();
    let mut say = |what: &str, own: String| {
        writeln!(out, "{count} clips, {what}: {own}").expect("stdout takes a line");
    };
    let ms = |own: f64| format!("{own:.2} ms");

    let (first, _notes) = timed(|| Catalogue::of(&paths).look());
    say("first look", ms(first.as_secs_f64() * 1000.0));
    let start = || {
        let library = Catalogue::of(&paths);
        let (time, reading) = timed(|| library.read(None));
        assert_eq!(reading.clips.len(), usize::try_from(count).expect("a count"));
        time
    };
    say("the whole library, just started", ms(median(start)));
    let library = Catalogue::of(&paths);
    say("a look that finds nothing", ms(median(|| timed(|| library.look()).0)));
    say("the whole library again", ms(median(|| timed(|| library.read(None)).0)));
    say("a scan", ms(median(|| timed(|| scan(&library)).0)));
    let (reading, held) = count_held(|| library.read(None));
    say("memory of the whole library", format!("{} bytes a clip", held / i64::from(count)));
    let entry = reading.clips.iter().find(|own| own.is_here).expect("clips here").entry.clone();
    let mut mark = reading.mark;
    let change_in = |library: &Catalogue| {
        timed(|| update_sidecar(library, &entry, |own| own.favourite = !own.favourite)).0
    };
    let change = || change_in(&library);
    say("a change with its step", ms(median(change)));
    say("the news of one change", {
        ms(median(|| {
            change();
            let (time, news) = timed(|| library.read(mark));
            assert_eq!(news.clips.len(), 1);
            mark = news.mark;
            time
        }))
    });
    say("a step on its way to a second process", ms(on_its_way((&library, &root), &entry)));
    let file = fs::metadata(paths.catalogue_file()).expect("the catalogue is there").len();
    say("the catalogue's file", format!("{} bytes a clip", file / u64::from(count)));
    // Where its file cannot be made.
    let without = AppPaths::new(root.join("config"), root.join("no"), root.join("clips"));
    fs::create_dir_all(without.catalogue_file()).expect(OWN);
    let without = Catalogue::of(&without);
    say("a change without a catalogue", ms(median(|| change_in(&without))));
    fs::remove_dir_all(&root).expect(OWN);
}

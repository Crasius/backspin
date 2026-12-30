//! What moving a library costs over a line: how fast it goes from the first second to the last, the
//! calls and the processor time (`bsp_cloud::target::s3::hollow`). Two buckets on this PC's loopback,
//! each a program of its own behind one direction of the line; the clips have a length and no bytes on
//! the disk.
//!
//! `BSP_LINE=<Mbit/s of all>,<of one connection>,<round trip in ms>,<thinks in ms>` or `BSP_LINE=none`,
//! `BSP_SET=owner|<MB of each clip>`, `BSP_CLIPS=<n>`, `BSP_FAILS=<every so many requests>`.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::sync_channel;

use bsp_cloud::pace::{Pace, Progress};
use bsp_cloud::secret::S3Keys;
use bsp_cloud::settings::{Addressing, S3Provider, S3Target as Place};
use bsp_cloud::target::s3::S3Target;
use bsp_cloud::target::s3::hollow::{self, Apart, Counts, Line, Setup};
use bsp_cloud::target::{RemoteRef, Target as _};
use bsp_cloud::transfer::{Bringing, ClipUpload, Lanes, Transfer};
use bsp_cloud::wait::StopSignal;
use bsp_cloud::{CloudCopy, TargetId, journal};
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock as _, QpcClock, WallTime};
use bsp_model::units::ByteSize;
use bsp_testkit::cpu::{mark, report};

use crate::deletes::delete_copy;

const BUCKET: &str = "clips";
const SIDECAR: &str = r#"{"version":3,"id":"ID","game":"cs2","game_name":"CS2","kind":"auto",
    "created":1,"duration":10,"video":{"codec":"av1","width":1,"height":1,
    "frame_rate":{"num":60,"den":1},"bitrate":1}}"#;
const MB: u64 = 1_000_000;

#[test]
#[ignore = "measure: the store of the measurements beside it; they start it"]
fn serves() {
    hollow::serves();
}

fn said(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|own| !own.is_empty())
}

fn line() -> Option<Line> {
    let own = said("BSP_LINE").unwrap_or_else(|| "2500,121,20,100".to_owned());
    (own != "none").then(|| Line::read(&own).expect("a line"))
}

/// The lengths of the clips.
fn set() -> (String, Vec<u64>) {
    let what = said("BSP_SET").unwrap_or_else(|| "owner".to_owned());
    let wanted = said("BSP_CLIPS").map(|own| own.parse().expect("a number"));
    let lens = if what == "owner" {
        // 107 clips of 80 MB to 2.8 GB, 27 GB in all, the big ones between the others.
        let of = |at: u32| {
            let place = f64::from(at * 41 % 107) / 106.0;
            let mb = 80.0 * 35.0_f64.powf(place.powi(6));
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "< 3e9")]
            let own = (mb * 1e6) as u64;
            own
        };
        (0..107).map(of).collect()
    } else {
        // No two of the same length, as clips are.
        let own: u64 = what.parse::<u64>().expect("megabytes") * MB;
        (0..1000).map(|at| own * 9 / 10 + own / 5000 * at).collect::<Vec<_>>()
    };
    let count = wanted.unwrap_or(lens.len());
    (what, lens.into_iter().cycle().take(count).collect())
}

/// Two buckets, the clips in the first of them, and a folder.
struct Rig {
    dir: PathBuf,
    x: Apart,
    y: Apart,
    clips: Vec<(ClipId, CloudCopy)>,
    bytes: u64,
}

impl Rig {
    fn new(lens: &[u64]) -> Self {
        let fails = said("BSP_FAILS").map_or(0, |own| own.parse().expect("a number"));
        let setup = Setup { line: line(), fails_every: fails };
        let start = || Apart::start("carry::carry_measure::serves", setup);
        let (x, y) = (start(), start());
        let dir = std::env::temp_dir().join(format!("bsp-carry-measure-{}", std::process::id()));
        fs::create_dir_all(dir.join("cs2")).unwrap();
        let clips = lens.iter().enumerate().map(|(at, len)| {
            let id = ClipId::from_u128(u128::try_from(at).unwrap() + 1);
            let object = format!("cs2/clip {at}.mp4");
            let (etag, version) = x.lay(BUCKET, &object, *len);
            fs::write(dir.join(format!("cs2/clip {at}.json")), sidecar(id)).unwrap();
            fs::write(dir.join(format!("cs2/clip {at}.jpg")), vec![7; 60_000]).unwrap();
            for (extension, len) in [("json", 600), ("jpg", 60_000)] {
                x.lay(BUCKET, &format!("cs2/clip {at}.{extension}"), len);
            }
            let mut copy = CloudCopy {
                target: TargetId::new("x").unwrap(),
                object,
                beside: std::collections::BTreeMap::new(),
                sent: std::collections::BTreeMap::new(),
                objects: bsp_cloud::Objects::default(),
                size: ByteSize::from_bytes(*len),
                file_modified: WallTime::from_unix_millis(1_794_500_000_000),
                etag,
                crc64nvme: None,
                uploaded: WallTime::from_unix_millis(1_794_500_000_000),
                verified: true,
            };
            copy.objects.version = Some(version);
            (id, copy)
        });
        let clips = clips.collect();
        Self { dir, x, y, clips, bytes: lens.iter().sum() }
    }

    /// Runs `moves` and prints what it cost.
    fn measured(&self, what: &str, moves: impl FnOnce(&Self)) {
        let (before, began, since) = (self.y.counts(), mark().unwrap(), QpcClock.now());
        let first = self.x.counts();
        moves(self);
        let seconds = QpcClock.now().since(since).as_secs_f64();
        let used = report(&began, &mark().unwrap());
        let (x, y) = (self.x.counts(), self.y.counts());
        let clips = f64::from(u32::try_from(self.clips.len()).unwrap());
        #[expect(clippy::cast_precision_loss, reason = "far below 2^52")]
        let gigabytes = self.bytes as f64 / 1e9;
        let rate = gigabytes * 8e3 / seconds;
        println!("{what}: {clips} clips, {gigabytes:.1} GB");
        println!(
            "  {seconds:.1} s, {rate:.0} Mbit/s, {:.2} s a clip, {:.2} CPU s/GB, {:.2} cores",
            seconds / clips,
            used.process_seconds() / gigabytes,
            used.process_seconds() / seconds
        );
        steady(&y, before.came.len());
        for (name, now, then) in [("X", &x, &first), ("Y", &y, &before)] {
            let asked = |own: &Counts| own.requests.values().sum::<u64>();
            println!(
                "  {name}: {} connections, {} requests, {:?}",
                now.connections - then.connections,
                asked(now) - asked(then),
                now.requests
            );
        }
        assert!(x.requests.get("delete").is_some_and(|own| *own >= then_len(self)), "{x:?}");
    }
}

fn then_len(rig: &Rig) -> u64 {
    u64::try_from(rig.clips.len()).unwrap()
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _left_behind = fs::remove_dir_all(&self.dir);
    }
}

fn sidecar(id: ClipId) -> String {
    SIDECAR.replace("ID", &id.to_string())
}

/// How full the line was in each second of the run.
fn steady(y: &Counts, from: usize) {
    let slots = y.came.get(from.saturating_sub(1)..).unwrap_or_default();
    let first = slots.iter().position(|own| *own > 0).unwrap_or(0);
    let last = slots.iter().rposition(|own| *own > 0).unwrap_or(0);
    let seconds: Vec<u64> =
        slots[first..=last].chunks(10).map(|own| own.iter().sum::<u64>() * 8 / MB).collect();
    let Some(line) = line() else { return println!("  Mbit/s by second: {seconds:?}") };
    let share = |own: u64| own * 100 / (line.rate() / MB);
    let whole = seconds.iter().sum::<u64>() / u64::try_from(seconds.len()).unwrap();
    // Neither the first two seconds nor the last two and the piece after them.
    let middle = seconds.get(2..seconds.len().saturating_sub(3)).unwrap_or_default();
    let low = middle.iter().filter(|own| share(**own) < 80).count();
    println!(
        "  {} % of the line while bytes went, the worst second {} %, {low} of {} seconds below 80 %",
        share(whole),
        middle.iter().min().map_or(0, |own| share(*own)),
        middle.len()
    );
    println!("  Mbit/s by second: {:?}", &seconds[..seconds.len().min(40)]);
}

fn bucket(own: &Apart) -> S3Target {
    let place = Place {
        provider: S3Provider::Other,
        endpoint: own.endpoint().to_owned(),
        region: "us-east-1".to_owned(),
        bucket: BUCKET.to_owned(),
        prefix: String::new(),
        addressing: Addressing::Path,
    };
    let keys = S3Keys::new("key".to_owned(), "secret".to_owned()).unwrap();
    S3Target::new(&place, &keys, false).unwrap()
}

/// As the app moved clips up to 0.8.0: one after another over the disk, the next one's video fetched
/// meanwhile. Without what the app's window and the pipes add between two steps.
#[test]
#[ignore = "measure: clips from bucket to bucket one after another; minutes"]
fn one_after_another() {
    let (what, lens) = set();
    let rig = Rig::new(&lens);
    rig.measured(&format!("one after another, {what}"), |rig| {
        let (stop, progress) = (StopSignal::new(), Progress::new());
        let pace = Pace::new(&QpcClock, &stop);
        let (x, y) = (bucket(&rig.x), bucket(&rig.y));
        let (give, take) = sync_channel(0);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let give = give;
                let transfer = Transfer::new(&x, &pace, &progress);
                for (id, copy) in &rig.clips {
                    let video = rig.dir.join(&copy.object);
                    let bringing = Bringing { copy, dest: &video, map: None, held: None };
                    transfer.download(bringing, &|_, _| {}).unwrap();
                    give.send((*id, copy, video)).unwrap();
                }
            });
            let own = Progress::new();
            let transfer = Transfer::new(&y, &pace, &own).sharing(Arc::new(Lanes::default()), true);
            for (id, copy, video) in take {
                let own = rig.dir.join("journal.json");
                let up = ClipUpload {
                    clip: id,
                    target: &TargetId::new("y").unwrap(),
                    video: &video,
                    picture: Some(&video.with_extension("jpg")),
                    input: None,
                    sidecar: &video.with_extension("json"),
                    recording: false,
                    journal: &own,
                    checksum: false,
                };
                let now = transfer.upload_clip(&up).unwrap();
                assert!(now.verified);
                journal::remove(&own).unwrap();
                y.stat(&RemoteRef::of_copy(&now)).unwrap();
                delete_copy(&x, id, copy).unwrap();
                fs::remove_file(&video).unwrap();
            }
        });
    });
}

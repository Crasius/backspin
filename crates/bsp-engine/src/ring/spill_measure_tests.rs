//! Measures the replay buffer's storage modes at typical settings:
//! 2 min at 100 Mbit/s with the game's audio and the budget the engine
//! gives it (`config::ring_budget`), from the synthetic 1440p144 packets of
//! `clips::save_measure_tests`: no GPU, no encoder. Ignored: it wants a release build, and SSD
//! mode writes a ring file of about 2 GB under the worktree's `tmp/save-io-measure/local/`.
//!
//! `cargo test --release -p bsp-engine --lib spill_measure -- --ignored --nocapture --test-threads=1`
//!
//! - **Runs.** Memory mode, then SSD mode with blocks of 1, 2 and 4 MiB and the production file
//!   I/O ([`FILE_IO`]), then [`SSD_BLOCK`] through the system cache and with the spill thread at
//!   normal priority. `BSP_SPILL_RUNS=0,2` picks runs by their index.
//! - **Pace.** The packets of 2 min 10 s, so the ring is full, at `BSP_SPILL_SPEED` times real time
//!   (4 by default; 1 is the encoder's pace). `BSP_SPILL_READER=1` fills beside the saturating
//!   reader of `clips::save_measure_tests`, whose read times show what the spill thread's writes
//!   cost a game's disk.
//! - **Numbers.** The process's private bytes and working set above the run's start, at their
//!   peak while filling and at the end; the ring's RAM and its SSD counters; the longest push and
//!   the 99th percentile; and a 30 s clip read through a snapshot's reader, as a save reads it:
//!   its wall time and the private bytes it adds.

use bsp_model::clip::AudioTrackKind;
use bsp_model::settings::{AudioSettings, RateControl, Settings};
use bsp_model::time::{Clock, QpcClock, TimeSpan};
use bsp_model::units::Bitrate;
use bsp_ring::FrameKind;

use super::*;
use crate::clips::platform::probes::process_memory;
use crate::clips::save_measure_tests::{
    AAC_BYTES, DELTA_BYTES, KEY_BYTES, Load, ORIGIN, Stream1440, beside_reader, load_file, root,
};
use crate::config;

/// The packets' seconds: the ring's 2 min and 10 s more.
const FILL_SECS: i64 = 130;
/// The clip each run reads back.
const CLIP: TimeSpan = TimeSpan::from_secs(30);

/// One run (module doc, Runs): its name, and its block and file I/O in SSD mode.
struct Run {
    name: String,
    ssd: Option<(ByteSize, FileIo)>,
}

fn runs() -> Vec<Run> {
    let ssd = |name: String, block, io| Run { name, ssd: Some((block, io)) };
    let mut runs = vec![Run { name: "memory".to_owned(), ssd: None }];
    for mib in [1, 2, 4] {
        runs.push(ssd(format!("ssd {mib} MiB"), ByteSize::from_mib(mib), FILE_IO));
    }
    let mib = SSD_BLOCK.as_bytes() >> 20;
    let cached = FileIo { unbuffered: false, ..FILE_IO };
    runs.push(ssd(format!("ssd {mib} MiB cached"), SSD_BLOCK, cached));
    let normal = FileIo { background: false, ..FILE_IO };
    runs.push(ssd(format!("ssd {mib} MiB normal priority"), SSD_BLOCK, normal));
    let Ok(picked) = std::env::var("BSP_SPILL_RUNS") else { return runs };
    let picked: Vec<usize> = picked.split(',').map(|n| n.trim().parse().unwrap()).collect();
    runs.into_iter().enumerate().filter(|(i, _)| picked.contains(i)).map(|(_, run)| run).collect()
}

/// Typical settings: a 2 min buffer at 100 Mbit/s with the game's audio.
fn owner_settings() -> (RecordingSettings, AudioSettings) {
    let mut settings = Settings::default();
    settings.recording.replay_buffer = TimeSpan::from_secs(120);
    settings.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(100));
    (settings.audio.system, settings.audio.microphone) = (false, false);
    (settings.recording, settings.audio)
}

/// Private bytes and working set: the run's start and the peak above it.
#[derive(Clone, Copy)]
struct Meter {
    base: (u64, u64),
    peak: (u64, u64),
}

impl Meter {
    fn start() -> Self {
        let now = process_memory();
        Self { base: now, peak: now }
    }

    /// Takes a sample; returns it.
    fn sample(&mut self) -> (u64, u64) {
        let now = process_memory();
        self.peak = (self.peak.0.max(now.0), self.peak.1.max(now.1));
        now
    }

    /// `(private, working)` above the run's start, in MB.
    fn above(&self, (private, working): (u64, u64)) -> String {
        let mb = |now: u64, base: u64| (i128::from(now) - i128::from(base)) / 1_000_000;
        format!(
            "private {} MB, working set {} MB",
            mb(private, self.base.0),
            mb(working, self.base.1)
        )
    }
}

/// Pushes the packets of [`FILL_SECS`] at `speed` times real time (module doc, Pace); returns
/// each push's time.
fn fill(ring: &mut ReplayRing, speed: i64, meter: &mut Meter) -> Vec<TimeSpan> {
    let (key, delta, aac) = (vec![1; KEY_BYTES], vec![2; DELTA_BYTES], vec![3; AAC_BYTES]);
    let packets = Stream1440::packets(FILL_SECS);
    let mut pushes = Vec::with_capacity(packets.len());
    let clock = QpcClock;
    let start = clock.now();
    let mut next_sample = start;
    for (video, keyframe, at) in packets {
        let due = start + TimeSpan::from_hns(at.since(ORIGIN).as_hns() / speed);
        while clock.now() < due {
            #[expect(clippy::disallowed_methods, reason = "the measurement paces the encoder")]
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let began = clock.now();
        match (video, keyframe) {
            (true, true) => ring.push_video(at, FrameKind::Key, &key),
            (true, false) => ring.push_video(at, FrameKind::Delta, &delta),
            (false, _) => ring.push_audio(AudioTrackKind::Game, at, &aac),
        }
        pushes.push(clock.now().since(began));
        if began >= next_sample {
            meter.sample();
            next_sample = began + TimeSpan::from_millis(250);
        }
    }
    pushes
}

/// Reads the last [`CLIP`] through a snapshot's reader, as a save does; the wall time and the
/// private bytes the reader adds, in MB.
fn read_clip(ring: &mut ReplayRing) -> String {
    let end = ORIGIN + TimeSpan::from_secs(FILL_SECS);
    let snapshot = ring.snapshot(end - CLIP, end, end).unwrap();
    let clock = QpcClock;
    let (before, start) = (process_memory().0, clock.now());
    let mut reader = snapshot.reader();
    let mut bytes = 0;
    for packet in &snapshot {
        bytes += reader.data(&packet).unwrap().len();
    }
    let wall = clock.now().since(start);
    let added = (i128::from(process_memory().0) - i128::from(before)) / 1_000_000;
    let ms = wall.as_secs_f64() * 1000.0;
    format!("clip read {} MB in {ms:.0} ms, reader {added} MB", bytes / 1_000_000)
}

/// The 99th percentile and the longest of `pushes`, in µs.
fn push_times(mut pushes: Vec<TimeSpan>) -> String {
    pushes.sort_unstable();
    let us = |span: TimeSpan| span.as_hns() / 10;
    let p99 = pushes[(pushes.len() - 1) * 99 / 100];
    format!("push p99 {} us, max {} us", us(p99), us(pushes[pushes.len() - 1]))
}

/// One run (module doc): the ring in its storage, filled, measured and read back.
fn measure(run: &Run, speed: i64, paths: &AppPaths) -> String {
    let (recording, audio) = owner_settings();
    let budget = config::ring_budget(&recording, &audio);
    let mut meter = Meter::start();
    let clock = SharedClock::new(Arc::new(QpcClock));
    let (mut ring, spill) = match run.ssd {
        None => (ReplayRing::new(budget, recording.replay_buffer), None),
        Some(layout) => {
            let (ring, spill) = ssd_ring(&recording, budget, paths, &clock, layout).unwrap();
            (ring, Some(spill))
        }
    };
    let pushes = fill(&mut ring, speed, &mut meter);
    let end = meter.sample();
    let peak = meter.peak;
    let (memory, stats) = (ring.memory(), ring.stats());
    let read = read_clip(&mut ring);
    drop(ring);
    if let Some(spill) = spill {
        spill.leave().join().unwrap();
    }
    let writes = stats.mean_write().as_hns();
    format!(
        "{}: budget {budget}; peak {}; end {}; ring RAM {memory}; {} blocks spilled, {} kept in \
         RAM, {} slots exhausted, {} failed, write mean {} us, max {} us; {}; {read}",
        run.name,
        meter.above(peak),
        meter.above(end),
        stats.blocks_spilled,
        stats.blocks_kept_in_ram,
        stats.slots_exhausted,
        stats.spill_failures,
        writes / 10,
        stats.spill_write_max.as_hns() / 10,
        push_times(pushes),
    )
}

#[test]
#[ignore = "measure: release build, writes a 2 GB ring file under tmp/save-io-measure"]
fn spill_measure_owner_settings() {
    let root = root();
    let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
    let speed = std::env::var("BSP_SPILL_SPEED").map_or(4, |n| n.parse().unwrap());
    let beside = std::env::var("BSP_SPILL_READER").is_ok_and(|on| on == "1");
    let load = beside.then(|| load_file(&root));
    for run in runs() {
        match &load {
            None => println!("{}", measure(&run, speed, &paths)),
            Some(load) => {
                let (line, reader) =
                    beside_reader(load, Load::Saturating, || measure(&run, speed, &paths));
                println!("{line}; saturating reader: {reader}");
            }
        }
    }
}

//! The disk thread (crate doc, Threads): writes clips, reads each back ([`check`]), writes its
//! input track ([`input`]) and its sidecar, recovers what a crash left behind, a recording or the
//! clip that was being written (`crate::recording::state`), and sums today's auto clips in the
//! library for the auto clips per day: at the engine's start, and before an auto clip of a game
//! whose count is used up, which it then writes or drops (`crate::clips::budget`). It writes no
//! picture of a clip: the recorder decodes no video, and the app makes the picture on the GPU at
//! the card's first view. One thread for the program's life, fed by a bounded job channel. Each
//! job's result goes back through the report callback, the last one [`DiskReport::Done`]; who
//! keeps the thread and the results is [`writes`].
//!
//! # A drive that hangs
//! A read or a write takes as long as its drive does, and a read of the ring file stands behind a
//! write of it that hangs. The engine stops when the computer goes to sleep, and starts again when
//! it wakes, so it waits [`HANGS_AFTER`] from the stop's beginning and no longer. What is under way
//! then goes on, and the next engine hears of it. Only at the end of the program is it lost, once the
//! thread made no step ([`Progress`]) for a whole wait, as with any hanging drive.
//!
//! # Reading the ring
//! A clip's samples are laid out from the snapshot's packet records (`clips::timeline`,
//! Samples), and the writer asks for their bytes in file order through a [`RingSource`]: a
//! packet in a RAM block is lent as it is, one in a block on the SSD comes from one of
//! `bsp_ring::READ_CACHE` block buffers the snapshot's reader fills, so a clip is never read
//! into RAM whole, whatever its length.
//!
//! # The queue
//! [`DISK_JOBS`] jobs wait while the thread writes one: every group the trigger policy of each
//! run can hold (`bsp_policy::MAX_GROUPS` times `control::MAX_RUNS`), so one cut of every
//! pending auto clip of every run fits (`control::clips`, Pending auto clips). A parked buffer's
//! release and a game's end may flush two runs back to back. A manual clip with its second part,
//! the previous holder's, also fits beside them. A full channel refuses
//! the job, and the clip fails with `CommandFailed`; that takes clips of earlier moments still
//! waiting on top of such a burst. The control thread does not wait for room: a drive that hangs
//! would hold it up. Each waiting job keeps its
//! snapshot's ring blocks alive (`bsp_ring`, Why blocks are reference counted), so the bound also
//! caps what the queue holds beyond the ring's budget.
//!
//! # Priority
//! The thread runs in background processing mode from its start ([`platform`]): "the system
//! lowers the resource scheduling priorities of the thread so that it can perform background work
//! without significantly affecting activity in the foreground", and "it will never be starved"
//! \[docs: `SetThreadPriority`\]. Every file it touches gets it: the clip, written past the system
//! cache in 4 MiB writes (`bsp_media`'s `write::direct`), its check and its sidecar.
//! Measured: in the recorder's below-normal priority class its
//! base priority reads 4, against 6 for a normal thread and 8 for one raised to highest, and its
//! memory priority 1 (very low). A 30 s clip at 100 Mbit/s took 0.1 to 0.2 s next to
//! a reader streaming 16 MiB bursts and left the reader's bursts as they were; next to a reader
//! that never lets the drive idle it took 11 to 12 s, and the reader lost nothing. At
//! normal priority the same save took 0.1 to 0.4 s and slowed that reader's reads to a p99 of 0.5
//! to 2.6 ms from 0.2 ms. A per-file `IoPriorityHintLow` instead was slower in both cases and
//! still slowed the bursts, so no file carries a hint of its own.
//!
//! A thread in this mode "should minimize sharing resources such as critical sections, heaps, and
//! handles with other threads in the process, otherwise priority inversions can occur" \[docs:
//! `SetThreadPriority`\]. It shares one with the pipeline threads: the process heap. It logs
//! through the log queue, which never waits (`bsp_store::logging`), and holds ring blocks by
//! reference count, outside the ring's lock. But while its snapshot holds blocks the ring evicts,
//! the video threads allocate a replacement 16 MiB block under the ring's lock (`bsp_ring`'s
//! arena, about one per 1.3 s of save at 100 Mbit/s, in memory mode; SSD mode's blocks stay on
//! the drive and the snapshot holds their slots), and the disk thread frees the
//! snapshot's blocks when the save ends. A disk thread preempted inside the heap's lock would hold
//! such an allocation up. The measurements did not show it \[untested\].

pub(crate) mod writes;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::thread;

use bsp_i18n::t;
use bsp_media::{MediaError, SampleSource, SourcedClip, SourcedTrack, TrackSpec};
use bsp_model::clip::ClipKind;
use bsp_model::event::Event;
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, WallTime};
use bsp_model::units::ByteSize;
use bsp_ring::{PacketReader, Snapshot, SnapshotPacket};
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::{self, ClipEntry, FellBack, NewClipPath};

use crate::clips::budget::{self, DayLimit, local_day};
use crate::clips::platform;
use crate::clips::sidecar::{self, Draft, Written};
use crate::clips::timeline::{ClipSamples, Tracks, clip_samples};
use crate::clips::window::{Label, markers};
use crate::clips::{check, input};
use crate::recording::state::{self, UnderWay};
use crate::ring::order::Loss;

/// Room for a manual clip and its second part beside a cut of every pending auto clip (module
/// doc, The queue).
const MANUAL_ROOM: usize = 2;
/// The job channel's bound (module doc, The queue).
pub(crate) const DISK_JOBS: usize = crate::control::MAX_RUNS * bsp_policy::MAX_GROUPS + MANUAL_ROOM;
/// How long a stop waits for what is being written, and the program's end for a step of it, before
/// they take its drive for one that hangs (module doc), our own: far above a write beside a reader
/// that never lets the drive idle.
pub(crate) const HANGS_AFTER: TimeSpan = TimeSpan::from_secs(10);

/// The steps the disk thread made (module doc, A drive that hangs): each sample it read, and each
/// part of its work it ended.
#[derive(Clone, Debug, Default)]
pub(crate) struct Progress(Arc<AtomicU64>);

impl Progress {
    fn step(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }

    fn steps(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// One clip to write.
pub(crate) struct ClipJob {
    pub(crate) snapshot: Snapshot,
    pub(crate) tracks: Tracks,
    pub(crate) draft: Draft,
    /// The events that may mark the clip.
    pub(crate) events: Vec<Event>,
    /// The words of its bookmarks.
    pub(crate) labels: Vec<Label>,
    /// The clip's input, while the session records it (`crate::clips::input`).
    pub(crate) input: Option<input::ClipInput>,
    /// Why its end is not whole, which its result names (`crate::control`'s `cuts`).
    pub(crate) end_missing: Option<Loss>,
    pub(crate) library: Arc<Catalogue>,
    pub(crate) utc_offset_minutes: i32,
}

pub(crate) enum DiskJob {
    Clip(Box<ClipJob>),
    /// An auto clip of a game whose count of auto clips per day is used up: written unless the
    /// library holds the limit (`crate::clips::budget`, The library decides).
    Limited(Box<ClipJob>, DayLimit),
    /// The engine started: recover what a crash left behind if it `recovers`, then sum the auto clips
    /// of the local day of `local_now`.
    Startup {
        recovers: bool,
        library: Arc<Catalogue>,
        local_now: WallTime,
        utc_offset_minutes: i32,
    },
}

/// A clip on disk with its sidecar.
#[derive(Debug)]
pub(crate) struct SavedClip {
    pub(crate) entry: ClipEntry,
    /// `Some` when it went to the fallback folder (`bsp_store::AppPaths`, The fallback folder).
    pub(crate) fell_back: Option<FellBack>,
    /// [`ClipJob::end_missing`].
    pub(crate) end_missing: Option<Loss>,
}

/// What the disk thread reports.
#[derive(Debug)]
pub(crate) enum DiskReport {
    Clip {
        id: ClipId,
        kind: ClipKind,
        result: Result<SavedClip, String>,
    },
    Recovered(Result<ClipEntry, String>),
    /// The bytes of the auto clips of `day` per game that the library holds.
    Today {
        day: i64,
        held: Vec<(GameId, ByteSize)>,
    },
    /// An auto clip of `game` was not written: the library holds `held` of its auto clips of the
    /// day, which reaches `limit`.
    UsedUp {
        id: ClipId,
        game: GameId,
        held: ByteSize,
        limit: ByteSize,
    },
    /// The job ran; its other reports came before.
    Done,
}

/// The way to the thread, which ends after the queued jobs once this is dropped. Nobody joins it: a
/// drive that hangs would hold them up.
pub(crate) struct DiskThread(SyncSender<DiskJob>);

impl DiskThread {
    /// Starts it; it counts its steps in `steps`.
    pub(crate) fn spawn(
        report: impl Fn(DiskReport) + Send + 'static,
        steps: Progress,
    ) -> std::io::Result<Self> {
        let (jobs, receiver) = mpsc::sync_channel::<DiskJob>(DISK_JOBS);
        let _left_to_its_end =
            thread::Builder::new().name("bsp-engine disk".to_owned()).spawn(move || {
                if let Err(error) = platform::begin_background_mode() {
                    tracing::warn!("the disk thread stays at normal priority: {error}");
                }
                while let Ok(job) = receiver.recv() {
                    run(job, &steps, &report);
                    steps.step();
                    report(DiskReport::Done);
                }
            })?;
        Ok(Self(jobs))
    }

    /// Queues `job`; `false` when the queue is full (the job is dropped).
    pub(crate) fn submit(&self, job: DiskJob) -> bool {
        self.0.try_send(job).is_ok()
    }
}

fn run(job: DiskJob, steps: &Progress, report: &impl Fn(DiskReport)) {
    match job {
        DiskJob::Clip(mut job) => report_clip(&mut job, steps, report),
        DiskJob::Limited(mut job, limit) => {
            let day = local_day(limit.local_now);
            let held = held_today(&job.library, day, job.utc_offset_minutes);
            let of_game = budget::of(&held, &job.draft.game);
            report(DiskReport::Today { day, held });
            if limit.reached(of_game) {
                let game = job.draft.game.clone();
                let id = job.draft.id;
                report(DiskReport::UsedUp { id, game, held: of_game, limit: limit.budget });
            } else {
                report_clip(&mut job, steps, report);
            }
        }
        DiskJob::Startup { recovers, library, local_now, utc_offset_minutes } => {
            if recovers {
                state::recover(&library).into_iter().map(DiskReport::Recovered).for_each(report);
            }
            let day = local_day(local_now);
            report(DiskReport::Today { day, held: held_today(&library, day, utc_offset_minutes) });
            library.rest();
        }
    }
}

fn report_clip(job: &mut ClipJob, steps: &Progress, report: &impl Fn(DiskReport)) {
    let (id, kind) = (job.draft.id, job.draft.kind);
    report(DiskReport::Clip { id, kind, result: write_clip(job, steps) });
    // The next clip may be hours away: nothing of the catalogue stays in memory for it.
    job.library.rest();
}

/// What the library holds of the auto clips of the local `day`, per game: one scan.
fn held_today(library: &Catalogue, day: i64, utc_offset_minutes: i32) -> Vec<(GameId, ByteSize)> {
    let scan = library::scan(library);
    let clips =
        scan.entries.iter().map(|e| (e.sidecar.kind, &e.sidecar.game, e.sidecar.created, e.size));
    budget::held(clips, day, utc_offset_minutes)
}

/// Writes the clip file (into the fallback folder while the clips folder cannot be made), checks
/// it and writes its input track and its sidecar (module doc of `crate::clips`). A file that
/// fails its check stays without a sidecar, and the error names it. Until then the clip is on
/// record (`crate::recording::state`).
fn write_clip(job: &mut ClipJob, steps: &Progress) -> Result<SavedClip, String> {
    let samples = clip_samples(&job.snapshot, &job.tracks);
    let first = job.snapshot.start();
    let mut sidecar = sidecar::draft(&job.draft, &job.tracks, first);
    // The one marker list, made before the file is named: the name and the sidecar read it, so
    // they cannot disagree. Its window is the snapshot's, first frame to last packet's pts, which
    // lies inside the written file (the file's duration adds the last sample's own length, one
    // frame or AAC packet), so no marker falls outside the file.
    let marked = markers(&job.events, first, job.snapshot.end());
    sidecar::mark(&mut sidecar, &job.draft, &marked, &job.labels);
    let local = job.draft.created.with_offset_minutes(job.utc_offset_minutes);
    // The name is held until the clip stands there with its sidecar.
    let paths = job.library.paths();
    let NewClipPath { name, fell_back } =
        library::new_clip_path_or_fallback(&paths, &sidecar, local).map_err(|e| e.to_string())?;
    let path = name.video();
    if let Some(fell_back) = &fell_back {
        tracing::warn!(
            "the clips folder {} cannot be written ({}); the clip goes to {}",
            fell_back.clips_dir.display(),
            fell_back.reason,
            fell_back.fallback_dir.display()
        );
    }
    let on_record = paths.clip_state_file();
    let under_way = UnderWay { video_path: path.to_owned(), sidecar: sidecar.clone() };
    state::begin(&on_record, &under_way);
    let specs = job.tracks.all();
    let (tracks, mut source) = sourced(&specs, &samples, &job.snapshot);
    source.steps = steps.clone();
    let clip = SourcedClip { tracks: &tracks, window: None, created: Some(job.draft.created) };
    let summary = clip.write(path, &mut source).map_err(|e| e.to_string())?;
    steps.step();
    if let Err(flaw) = check::check(path, summary.duration) {
        tracing::warn!("{} failed its check: {flaw:?}; the file stays", path.display());
        state::over(&on_record, path);
        return Err(t!(
            "clip.failed_check",
            flaw = flaw.to_string(),
            path = path.display().to_string()
        ));
    }
    let counts: Vec<u64> =
        samples.metas.iter().map(|s| u64::try_from(s.len()).unwrap_or(u64::MAX)).collect();
    if let Some(input) = job.input.as_mut()
        && let Err(error) = input.write(path, summary.duration)
    {
        tracing::warn!("{} was saved without its input track: {error}", path.display());
    }
    let written = Written { duration: summary.duration, bytes: summary.bytes, samples: &counts };
    sidecar::complete(&mut sidecar, &job.tracks, &written, job.draft.bitrate.is_none());
    let entry = library::write_new(&job.library, &sidecar, path).map_err(|e| e.to_string())?;
    state::over(&on_record, path);
    Ok(SavedClip { entry, fell_back, end_missing: job.end_missing })
}

/// The tracks a clip writes, those with samples, and the source of their bytes in `snapshot`
/// (module doc, Reading the ring); `specs` are the clip's track specs in file order.
pub(crate) fn sourced<'a>(
    specs: &'a [TrackSpec],
    samples: &'a ClipSamples,
    snapshot: &'a Snapshot,
) -> (Vec<SourcedTrack<'a>>, RingSource<'a>) {
    let written =
        || (0..specs.len()).filter(|&i| samples.metas.get(i).is_some_and(|m| !m.is_empty()));
    let tracks = written()
        .filter_map(|i| Some(SourcedTrack { spec: specs.get(i)?, samples: samples.metas.get(i)? }))
        .collect();
    let packets = written().filter_map(|i| samples.packets.get(i).map(Vec::as_slice)).collect();
    (tracks, RingSource { reader: snapshot.reader(), packets, steps: Progress::default() })
}

/// Lends a clip's samples from its snapshot (module doc, Reading the ring).
pub(crate) struct RingSource<'a> {
    reader: PacketReader<'a>,
    /// The packet of each sample, per written track.
    packets: Vec<&'a [SnapshotPacket]>,
    steps: Progress,
}

impl SampleSource for RingSource<'_> {
    fn bytes(&mut self, track: usize, sample: usize) -> bsp_media::Result<&[u8]> {
        let packet = self.packets.get(track).and_then(|packets| packets.get(sample)).copied();
        let packet = packet.ok_or(MediaError::InvalidInput("a sample the clip does not hold"))?;
        self.steps.step();
        self.reader.data(&packet).map_err(|source| MediaError::Io {
            action: "read",
            path: PathBuf::from("the replay buffer's file"),
            source,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use bsp_model::time::WallTime;
    use bsp_store::AppPaths;
    use bsp_store::library::catalogue::Catalogue;

    use super::{DiskJob, DiskThread, Progress};
    use crate::clips::platform::probes::thread_priorities;

    #[test]
    fn the_disk_thread_works_in_background_mode() {
        let root =
            std::env::temp_dir().join(format!("bsp-engine-disk-mode-{}", std::process::id()));
        let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
        let (sender, priorities) = mpsc::channel();
        let report = move |_report| sender.send(thread_priorities()).unwrap();
        let disk = DiskThread::spawn(report, Progress::default()).unwrap();
        let local_now = WallTime::from_unix_millis(1_700_000_000_000);
        assert!(disk.submit(DiskJob::Startup {
            recovers: true,
            library: Catalogue::of(&paths),
            local_now,
            utc_offset_minutes: 0
        }));
        drop(disk);
        // Its end closes the channel.
        let (_, memory) = priorities.iter().last().unwrap();
        // Background mode lowers the memory priority to very low (module doc, Priority).
        assert_eq!(memory, 1);
        let _absent = std::fs::remove_dir_all(root);
    }
}

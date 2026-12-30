//! The evaluation run: every labelled clip's window through the shipped `Detector`, the events
//! matched to the labels, the totals and the contact sheets (rule `detect`, DT-06).
//!
//! The window is the label file's `window_s`, so one run can take the last 40 s of clips from
//! another recorder and the unique stretches of recorder clips that overlap each other (a lookback saved
//! twice within two minutes holds the same seconds twice; counting them twice would count their
//! events twice). A frame is cropped to the box around the profile's regions and each region
//! reduced over its own pixel box with the CPU reference `bsp_model::detect::reduce`, which gives
//! the cells the live GPU pass computes, and ticked at the detector rate with the frame's time on
//! the clip. The detector starts `warm_up_s` before the window, as the live one has seen the
//! seconds before: a banner that began before the window then belongs to an event before it and
//! is dropped, instead of firing at the window's first frame. With `--cache` the masks of each
//! clip are recorded (`bsp_detect::masklog`) under a key of the colour classes, the regions and
//! the decoded span, so a change of the rules' thresholds re-runs without decoding.
//!
//! Besides `report.json`, a run writes `ticks.csv` (the banner rule's hit of every tick that had
//! one; every word of the tick for a profile that counts its words), for a profile with a dead-state rule `dead.csv` (every tick's state and each check's
//! lit and clear shares), for one with a kill marker `marker.csv` (the marker rule's reading
//! of every tick that saw strokes on all four arms), for one with a disc row `discs.csv` (every
//! disc of every tick: its column, lit sectors, fill and outside shares and the cells of each
//! kind's class), for one with a feed `feed.csv` (the slots that carried each mark and the
//! columns of their bars, and the slots that held a tile, on every tick a mark was read) and for
//! one that reads numbers `numbers.csv` (every tick that looked: both numbers as read, the form
//! they were read in, the labelled ones, and what each side looked like: the nearest number, its
//! score and its lead). Such a profile runs beside its game's own code
//! (`crate::numbers`).

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;

use bsp_detect::masklog::{self, MaskReader};
use bsp_detect::profile::Profile;
use bsp_detect::sha256::sha256_hex;
use bsp_detect::{Detector, Fired};
use bsp_model::detect::{ClassMasks, FrameView, PixelLayout, RegionSpec, reduce};
use bsp_model::event::EventDef;
use bsp_model::time::{HNS_PER_SEC, TimeSpan, Timestamp};

use crate::clip::{self, ClipInfo, FrameStream};
use crate::labels::{Detection, LabelFile, match_events, scored_kind, scored_kinds};
use crate::numbers::{self, Look, Play, Tally};
use crate::report::{ClipReport, Report, totals};
use crate::sheets;

/// `text` as one CSV field: quoted when it holds a comma or a quote (a clip the recorder named
/// `4 kills, revive` would otherwise shift every column after it).
fn csv_field(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains([',', '"']) {
        format!("\"{}\"", text.replace('"', "\"\"")).into()
    } else {
        text.into()
    }
}

/// The clips' file extensions: the MP4 of recorded clips, and the Matroska of footage fetched
/// for a game without recorded clips.
const VIDEO: [&str; 2] = ["mp4", "mkv"];

/// How many clips run at once. Each holds one frame's masks and its traces in memory; the clips
/// that need the video decoder take turns at it ([`Run::decoder`]).
const WORKERS: usize = 8;

/// What one run evaluates and where it writes.
pub struct Run {
    pub profile: Profile,
    pub profile_source: String,
    pub clips: PathBuf,
    pub labels: PathBuf,
    pub out: PathBuf,
    pub warm_up_s: f64,
    pub fps: u32,
    pub tolerance_s: f64,
    pub cache: Option<PathBuf>,
    /// Whether the run writes its contact sheets (a frame decoded per tile).
    pub sheets: bool,
    /// The turn at the video decoder: one clip decodes at a time.
    pub decoder: Mutex<()>,
    /// Set by the first error, so the clips still running end at their next frame.
    pub stop: AtomicBool,
    /// The detector of a profile that reads numbers, from clip to clip: it keeps where they stand
    /// as it does from round to round (`crate::numbers`, One detector).
    pub kept: Mutex<Option<Detector>>,
}

/// The diagnostics of every tick: the run's files, or one clip's rows in memory until the clips
/// before it are written.
struct Traces<W> {
    hits: W,
    dead: Option<W>,
    marker: Option<W>,
    discs: Option<W>,
    feed: Option<W>,
    numbers: Option<W>,
}

impl Traces<BufWriter<File>> {
    fn create(run: &Run) -> Result<Self, String> {
        let create = |name: &str| {
            let path = run.out.join(name);
            File::create(&path).map(BufWriter::new).map_err(|e| format!("{}: {e}", path.display()))
        };
        let mut hits = create("ticks.csv")?;
        writeln!(hits, "clip,t,action,score,band_top,word_l,word_r,name_l,name_r")
            .map_err(|e| e.to_string())?;
        let dead = match run.profile.dead() {
            Some(spec) => {
                let mut out = create("dead.csv")?;
                write!(out, "clip,t,dead").map_err(|e| e.to_string())?;
                for i in 0..spec.checks.len() {
                    write!(out, ",lit{i},clear{i}").map_err(|e| e.to_string())?;
                }
                writeln!(out).map_err(|e| e.to_string())?;
                Some(out)
            }
            None => None,
        };
        let marker = match run.profile.marker() {
            Some(_) => {
                let mut out = create("marker.csv")?;
                writeln!(out, "clip,t,holds,start,length,beside").map_err(|e| e.to_string())?;
                Some(out)
            }
            None => None,
        };
        let discs = match run.profile.discs() {
            Some(_) => {
                let mut out = create("discs.csv")?;
                writeln!(out, "clip,t,x,sectors,fill,outside,kind_cells")
                    .map_err(|e| e.to_string())?;
                Some(out)
            }
            None => None,
        };
        let feed = match run.profile.feed() {
            Some(spec) => {
                let mut out = create("feed.csv")?;
                write!(out, "clip,t").map_err(|e| e.to_string())?;
                for mark in spec.marks.iter().flatten() {
                    write!(out, ",{}_marks", mark.event.id()).map_err(|e| e.to_string())?;
                }
                writeln!(out, ",tiles").map_err(|e| e.to_string())?;
                Some(out)
            }
            None => None,
        };
        let numbers = match run.profile.counts() {
            Some(_) => {
                let mut out = create("numbers.csv")?;
                writeln!(out, "clip,t,left,right,form,label_left,label_right,seen_left,seen_right")
                    .map_err(|e| e.to_string())?;
                Some(out)
            }
            None => None,
        };
        Ok(Self { hits, dead, marker, discs, feed, numbers })
    }

    /// Appends one clip's rows.
    fn append(&mut self, rows: &Traces<Vec<u8>>) -> Result<(), String> {
        self.hits.write_all(&rows.hits).map_err(|e| e.to_string())?;
        let pairs = [
            (&mut self.dead, &rows.dead),
            (&mut self.marker, &rows.marker),
            (&mut self.discs, &rows.discs),
            (&mut self.feed, &rows.feed),
            (&mut self.numbers, &rows.numbers),
        ];
        for (file, rows) in pairs {
            if let (Some(file), Some(rows)) = (file, rows) {
                file.write_all(rows).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), String> {
        self.hits.flush().map_err(|e| e.to_string())?;
        let mut rest = self
            .dead
            .iter_mut()
            .chain(self.marker.iter_mut())
            .chain(self.discs.iter_mut())
            .chain(self.feed.iter_mut())
            .chain(self.numbers.iter_mut());
        rest.try_for_each(Write::flush).map_err(|e| e.to_string())
    }
}

impl Traces<Vec<u8>> {
    /// Empty rows for every trace the profile writes.
    fn rows(profile: &Profile) -> Self {
        Self {
            hits: Vec::new(),
            dead: profile.dead().map(|_| Vec::new()),
            marker: profile.marker().map(|_| Vec::new()),
            discs: profile.discs().map(|_| Vec::new()),
            feed: profile.feed().map(|_| Vec::new()),
            numbers: profile.counts().map(|_| Vec::new()),
        }
    }

    /// A tick that looked at the picture's numbers.
    fn look(&mut self, stem: &str, t: f64, look: &Look<'_>) -> Result<(), String> {
        let Some(out) = self.numbers.as_mut() else { return Ok(()) };
        let shown = |number: Option<u8>| number.map_or(String::new(), |number| number.to_string());
        let [left, right] = look.read.map(shown);
        let [label_left, label_right] =
            look.label.map_or([None; 2], |label| label.map(Some)).map(shown);
        let stem = csv_field(stem);
        write!(out, "{stem},{t:.1},{left},{right},{},{label_left},{label_right}", look.form)
            .map_err(|e| e.to_string())?;
        // Each side's nearest number with its score and its lead over every other one.
        for seen in look.seen {
            let seen = seen.map(|seen| format!("{} {} {}", seen.value, seen.score, seen.apart));
            write!(out, ",{}", seen.unwrap_or_default()).map_err(|e| e.to_string())?;
        }
        writeln!(out).map_err(|e| e.to_string())
    }

    fn tick(&mut self, stem: &str, t: f64, detector: &Detector) -> Result<(), String> {
        let stem = csv_field(stem);
        for hit in detector.last_words() {
            let l = hit.layout;
            // A word that stands alone has no name: its own columns stand in the name's.
            let name = l.name.unwrap_or(l.word);
            writeln!(
                self.hits,
                "{stem},{t:.1},{},{:.3},{},{},{},{},{}",
                hit.action, hit.score, l.band_top, l.word.left, l.word.right, name.left, name.right
            )
            .map_err(|e| e.to_string())?;
        }
        if let Some(out) = self.dead.as_mut() {
            write!(out, "{stem},{t:.1},{}", u8::from(detector.is_dead()))
                .map_err(|e| e.to_string())?;
            for r in detector.dead_readings() {
                write!(out, ",{:.3},{:.3}", r.lit, r.clear).map_err(|e| e.to_string())?;
            }
            writeln!(out).map_err(|e| e.to_string())?;
        }
        let reading = detector.marker_reading().filter(|reading| reading.length > 0);
        if let (Some(out), Some(r)) = (self.marker.as_mut(), reading) {
            let holds = u8::from(r.holds);
            writeln!(out, "{stem},{t:.1},{holds},{},{},{:.3}", r.start, r.length, r.beside)
                .map_err(|e| e.to_string())?;
        }
        if let Some(out) = self.discs.as_mut() {
            for d in detector.last_discs() {
                let [first, second, third, fourth] = d.kind_cells;
                writeln!(
                    out,
                    "{stem},{t:.1},{},{},{:.3},{:.3},{first} {second} {third} {fourth}",
                    d.x, d.sectors, d.fill, d.outside
                )
                .map_err(|e| e.to_string())?;
            }
        }
        let reading = detector.feed_reading().filter(|reading| reading.marked() != 0);
        if let (Some(out), Some(reading)) = (self.feed.as_mut(), reading) {
            // Per mark the marked slots, each as `slot:column`, the top slot first; then the
            // slots that held a tile, as bits.
            write!(out, "{stem},{t:.1}").map_err(|e| e.to_string())?;
            for marked in &reading.marks {
                let marks: Vec<_> = marked.iter().map(|(slot, x)| format!("{slot}:{x}")).collect();
                write!(out, ",{}", marks.join(" ")).map_err(|e| e.to_string())?;
            }
            writeln!(out, ",{:#06x}", reading.tiles).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

/// Runs the evaluation and writes `report.json`, the traces and the contact sheets into `out`.
pub fn run(run: &Run) -> Result<Report, String> {
    fs::create_dir_all(&run.out).map_err(|e| format!("{}: {e}", run.out.display()))?;
    let mut paths: Vec<PathBuf> = fs::read_dir(&run.clips)
        .map_err(|e| format!("{}: {e}", run.clips.display()))?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| VIDEO.iter().any(|v| e.eq_ignore_ascii_case(v))))
        .collect();
    paths.sort();
    let game = bsp_games::by_id(run.profile.game())
        .ok_or_else(|| format!("{}: no game of that id", run.profile.game().as_str()))?;
    let mut traces = Traces::create(run)?;
    let mut clips = Vec::new();
    let workers = if run.profile.counts().is_some() { 1 } else { WORKERS };
    each_in_order(
        &paths,
        (workers, &run.stop),
        |path| evaluate(run, game.events, path),
        |outcome| {
            outcome.lines.iter().for_each(|line| crate::say(line));
            traces.append(&outcome.rows)?;
            clips.extend(outcome.report?);
            Ok(())
        },
    )?;
    traces.flush()?;
    // The sheets show the banner, or the emblem ring or the numbers of a profile without one.
    let banner = run.profile.banner().map(|banner| banner.region);
    let region = banner
        .or_else(|| run.profile.ring().map(|ring| ring.region))
        .or_else(|| run.profile.counts().map(|counts| counts.region))
        .ok_or("the profile has no region a sheet could show")?;
    let kinds = match run.profile.counts() {
        Some(_) => numbers::fires(game),
        None => scored_kinds(game.events),
    };
    let sheets = if run.sheets {
        sheets::write_all(&run.out, &run.clips, &region, &clips)?
    } else {
        sheets::remove_old(&run.out)?;
        Vec::new()
    };
    let report = Report {
        game: run.profile.game().as_str().to_owned(),
        profile_version: run.profile.version(),
        profile_source: run.profile_source.clone(),
        warm_up_s: run.warm_up_s,
        fps: run.fps,
        tolerance_s: run.tolerance_s,
        frames: clips.iter().map(|c| c.frames).sum(),
        totals: totals(&clips, &kinds),
        numbers: clips.iter().filter_map(|clip| clip.numbers).reduce(Tally::add),
        clips,
        sheets,
    };
    let json = serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?;
    fs::write(run.out.join("report.json"), json).map_err(|e| e.to_string())?;
    Ok(report)
}

/// Runs `work` on every item, at most `workers` at once, and hands the results to `take` in the
/// items' order, each as soon as those before it are taken. An error of `take` sets `stop`, and no
/// further item starts.
fn each_in_order<T: Sync, R: Send>(
    items: &[T],
    (workers, stop): (usize, &AtomicBool),
    work: impl Fn(&T) -> R + Sync,
    mut take: impl FnMut(R) -> Result<(), String>,
) -> Result<(), String> {
    let next = AtomicUsize::new(0);
    let (send, results) = mpsc::channel();
    thread::scope(|scope| {
        for _ in 0..workers.min(items.len()) {
            let (send, next, work) = (send.clone(), &next, &work);
            scope.spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(index) else { break };
                    if send.send((index, work(item))).is_err() {
                        break;
                    }
                }
            });
        }
        drop(send);
        let mut early = BTreeMap::new();
        let mut due = 0;
        for (index, result) in results {
            early.insert(index, result);
            while let Some(result) = early.remove(&due) {
                due += 1;
                take(result).inspect_err(|_| stop.store(true, Ordering::Relaxed))?;
            }
        }
        Ok(())
    })
}

/// What the evaluation of one file gave.
struct Outcome {
    /// Its progress and result lines.
    lines: Vec<String>,
    rows: Traces<Vec<u8>>,
    /// `None` for a file without labels.
    report: Result<Option<ClipReport>, String>,
}

/// Evaluates one file of the clips folder.
fn evaluate(run: &Run, events: &[&'static EventDef], path: &Path) -> Outcome {
    let mut lines = Vec::new();
    let mut rows = Traces::rows(&run.profile);
    let report = report_clip(run, events, path, &mut lines, &mut rows);
    Outcome { lines, rows, report }
}

fn report_clip(
    run: &Run,
    events: &[&'static EventDef],
    path: &Path,
    lines: &mut Vec<String>,
    rows: &mut Traces<Vec<u8>>,
) -> Result<Option<ClipReport>, String> {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_owned();
    let label_path = run.labels.join(format!("{stem}.json"));
    let Ok(text) = fs::read_to_string(&label_path) else {
        lines.push(format!("{stem}: no labels, skipped"));
        return Ok(None);
    };
    let mut labels: LabelFile =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", label_path.display()))?;
    labels.resolve(events).map_err(|e| format!("{}: {e}", label_path.display()))?;
    let info = clip::probe(path)?;
    let window = clip_window(labels.window_s, info.duration_s).ok_or_else(|| {
        format!("{}: window {:?} is empty", label_path.display(), labels.window_s)
    })?;
    let play = Play::new(&run.profile, &labels, run.fps)?;
    let Found { frames, detections, suppressed, numbers } =
        detect_clip(run, (path, events, play), &info, window, &stem, (&mut *lines, rows))?;
    let matching = match_events(&labels.events, &detections, run.tolerance_s);
    let suppressed_matching = match_events(&labels.events, &suppressed, run.tolerance_s);
    let pick = |ids: &[usize]| ids.iter().filter_map(|&d| detections.get(d).cloned()).collect();
    lines.push(format!(
        "{stem}: {frames} frames, {} events, {} hits, {} misses, {} false alarms, {} leaked, {} suppressed",
        detections.len(),
        matching.hits.len(),
        matching.misses.len(),
        matching.false_alarms.len(),
        matching.watched.len(),
        suppressed.len()
    ));
    Ok(Some(ClipReport {
        clip: labels.clip.clone(),
        window_s: window,
        frames,
        misses: matching.misses.iter().filter_map(|&l| labels.events.get(l).cloned()).collect(),
        false_alarms: pick(&matching.false_alarms),
        ignored: pick(&matching.ignored),
        leaked: pick(&matching.watched),
        detections,
        suppressed,
        numbers,
        matching,
        suppressed_matching,
        labels: labels.events,
    }))
}

/// The labelled window clamped to the clip, `None` when nothing of it is left.
fn clip_window(window_s: [f64; 2], duration_s: f64) -> Option<[f64; 2]> {
    let [start, end] = window_s;
    let window = [start.max(0.0), end.min(duration_s)];
    (window[0] < window[1]).then_some(window)
}

/// What one clip's window gave.
struct Found {
    frames: u64,
    detections: Vec<Detection>,
    /// The events the dead-state rule dropped.
    suppressed: Vec<Detection>,
    numbers: Option<Tally>,
}

/// Ticks the detector from the warm-up through the clip's window; returns the ticked frames and
/// the events inside the window, each of the scored kind of its kind among `declared`, the
/// game's kinds (`crate::labels`, Scored kinds). A profile that reads numbers comes with the clip
/// played to its game's code (`crate::numbers`).
fn detect_clip(
    run: &Run,
    (path, declared, mut play): (&Path, &[&'static EventDef], Option<Play<'_>>),
    info: &ClipInfo,
    [start_s, end_s]: [f64; 2],
    stem: &str,
    (lines, rows): (&mut Vec<String>, &mut Traces<Vec<u8>>),
) -> Result<Found, String> {
    let crop = clip::union_box(run.profile.regions(), info);
    let decode_s = (start_s - run.warm_up_s).max(0.0);
    let span = Span { start_s: decode_s, duration_s: end_s - decode_s, crop };
    let mut source = Source::open(run, path, span, info, stem)?;
    let mut masks = blank_masks(&run.profile);
    let kept = run.kept.lock().unwrap_or_else(PoisonError::into_inner).take();
    let mut detector = kept.unwrap_or_else(|| Detector::new(&run.profile));
    detector.rest();
    let mut found =
        Found { frames: 0, detections: Vec::new(), suppressed: Vec::new(), numbers: None };
    let mut in_window = |Fired { event, banner }: Fired| {
        #[expect(clippy::cast_precision_loss, reason = "hns of a clip stay far below 2^52")]
        let seconds = |time: Timestamp| time.as_hns() as f64 / HNS_PER_SEC as f64;
        let time_s = seconds(banner);
        if time_s < start_s || time_s > end_s {
            lines.push(format!(
                "{stem}: {} at {time_s:.1} s began outside the window",
                event.kind.id()
            ));
            return None;
        }
        if event.lead > TimeSpan::ZERO {
            let (kind, value, lead) = (event.kind.id(), event.value, event.lead.as_secs_f64());
            lines.push(format!("{stem}: {kind} {value} at {time_s:.1} s, {lead:.1} s long"));
        }
        let confidence = event.confidence.as_percent();
        let kind = scored_kind(declared, event.kind.id()).to_owned();
        Some(Detection { kind, time_s, kill_s: seconds(event.time), confidence })
    };
    while source.next_into(&run.profile, &mut masks)? {
        if run.stop.load(Ordering::Relaxed) {
            return Err(format!("{stem}: stopped by the error of another clip"));
        }
        #[expect(clippy::cast_precision_loss, reason = "frame counts stay far below 2^52")]
        let t = decode_s + found.frames as f64 / f64::from(run.fps);
        found.frames += 1;
        #[expect(clippy::cast_possible_truncation, reason = "seconds of a clip fit i64 hns")]
        let time = Timestamp::from_hns((t * 1e7).round() as i64);
        if let Some(play) = play.as_mut() {
            let fired = play.tick((t, time), &masks, &mut detector)?;
            if let Some(look) = play.look(&detector) {
                rows.look(stem, t, &look)?;
            }
            found.detections.extend(fired.into_iter().filter_map(&mut in_window));
            continue;
        }
        let fired = detector.tick(time, &masks).and(detector.last_fired());
        rows.tick(stem, t, &detector)?;
        found.detections.extend(fired.and_then(&mut in_window));
        found.suppressed.extend(detector.last_suppressed().and_then(&mut in_window));
    }
    while let Some(fired) = detector.finish() {
        found.detections.extend(in_window(fired));
    }
    source.finish()?;
    if let Some(play) = play {
        *run.kept.lock().unwrap_or_else(PoisonError::into_inner) = Some(detector);
        found.numbers = Some(play.tally);
        lines.extend(play.notes.iter().map(|note| format!("{stem}: {note}")));
    }
    Ok(found)
}

/// Empty masks of every region of the profile, in its order.
fn blank_masks(profile: &Profile) -> Vec<ClassMasks> {
    let classes = u8::try_from(profile.classes().len()).unwrap_or(u8::MAX);
    profile.regions().iter().map(|r| ClassMasks::new(r.grid_w, r.grid_h, classes)).collect()
}

/// The decoded part of a clip: from the warm-up to the window's end, cropped to the box `(x, y,
/// w, h)` around the profile's regions.
#[derive(Clone, Copy, Debug)]
struct Span {
    start_s: f64,
    duration_s: f64,
    crop: (u32, u32, u32, u32),
}

/// Each region's pixel box `(x, y, w, h)` inside the crop.
fn region_boxes(
    profile: &Profile,
    info: &ClipInfo,
    crop: (u32, u32, u32, u32),
) -> Vec<(u32, u32, u32, u32)> {
    profile
        .regions()
        .iter()
        .map(|r| {
            let (x, y, w, h) = clip::crop_box(r, info);
            (x - crop.0, y - crop.1, w, h)
        })
        .collect()
}

/// Where a clip's masks come from: the cache, or ffmpeg plus the CPU reduction (recorded into
/// the cache on the way when one is given).
enum Source<'a> {
    Cached(MaskReader<BufReader<File>>),
    Decoded {
        stream: FrameStream,
        frame: Vec<u8>,
        /// Each region's pixel box inside the crop.
        boxes: Vec<(u32, u32, u32, u32)>,
        record: Option<(BufWriter<File>, PathBuf, PathBuf)>,
        /// Held until the clip is decoded and its ffmpeg has ended.
        _turn: MutexGuard<'a, ()>,
    },
}

impl<'a> Source<'a> {
    fn open(
        run: &'a Run,
        path: &Path,
        span: Span,
        info: &ClipInfo,
        stem: &str,
    ) -> Result<Self, String> {
        let cached = run
            .cache
            .as_ref()
            .map(|dir| dir.join(format!("{stem}.{}.masks", cache_key(run, span))));
        if let Some(file) = cached.as_ref().filter(|f| f.is_file()) {
            let reader = File::open(file).map_err(|e| format!("{}: {e}", file.display()))?;
            let reader = MaskReader::new(BufReader::new(reader))
                .map_err(|e| format!("{}: {e}", file.display()))?;
            if reader.blank() != blank_masks(&run.profile) {
                return Err(format!("{}: masks of other regions", file.display()));
            }
            return Ok(Self::Cached(reader));
        }
        let turn = run.decoder.lock().unwrap_or_else(PoisonError::into_inner);
        let window = (span.start_s, Some(span.duration_s));
        let stream = FrameStream::open(path, info.decode.clone()?, window, run.fps, span.crop)?;
        let frame = vec![0; stream.frame_len()];
        let record = match cached {
            Some(file) => {
                if let Some(dir) = file.parent() {
                    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                }
                let part = file.with_extension("part");
                let mut out = BufWriter::new(
                    File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?,
                );
                masklog::write_header(&mut out, &blank_masks(&run.profile))
                    .map_err(|e| e.to_string())?;
                Some((out, part, file))
            }
            None => None,
        };
        let boxes = region_boxes(&run.profile, info, span.crop);
        Ok(Self::Decoded { stream, frame, boxes, record, _turn: turn })
    }

    fn next_into(&mut self, profile: &Profile, masks: &mut [ClassMasks]) -> Result<bool, String> {
        match self {
            Self::Cached(reader) => reader.read_into(masks).map_err(|e| e.to_string()),
            Self::Decoded { stream, frame, boxes, record, .. } => {
                if !stream.next_into(frame)? {
                    return Ok(false);
                }
                let stride = usize::try_from(stream.width).unwrap_or(0) * 3;
                let regions = profile.regions().iter().zip(boxes.iter()).zip(masks.iter_mut());
                for ((region, &(x, y, width, height)), out) in regions {
                    let to = |n: u32| usize::try_from(n).unwrap_or(usize::MAX);
                    let start = to(y).saturating_mul(stride).saturating_add(to(x) * 3);
                    let view = FrameView {
                        width,
                        height,
                        stride,
                        layout: PixelLayout::Rgb8,
                        data: frame.get(start..).unwrap_or_default(),
                    };
                    let whole = RegionSpec { x: 0.0, y: 0.0, w: 1.0, h: 1.0, ..*region };
                    reduce(view, &whole, profile.classes(), out);
                }
                if let Some((out, _, _)) = record {
                    masklog::write_frame(out, masks).map_err(|e| e.to_string())?;
                }
                Ok(true)
            }
        }
    }

    fn finish(self) -> Result<(), String> {
        match self {
            Self::Cached(_) => Ok(()),
            Self::Decoded { stream, record, .. } => {
                stream.finish()?;
                if let Some((mut out, part, file)) = record {
                    out.flush().map_err(|e| e.to_string())?;
                    drop(out);
                    fs::rename(&part, &file).map_err(|e| format!("{}: {e}", file.display()))?;
                }
                Ok(())
            }
        }
    }
}

/// What the recorded masks depend on: the classes, the regions, the span and the decoder's
/// filter (the rate and the crop).
fn cache_key(run: &Run, span: Span) -> String {
    let key = serde_json::json!({
        "classes": run.profile.classes(),
        "regions": run.profile.regions(),
        "span_s": [format!("{:.3}", span.start_s), format!("{:.3}", span.duration_s)],
        "filter": clip::filter(run.fps, span.crop),
    });
    let mut hex = sha256_hex(key.to_string().as_bytes());
    hex.truncate(16);
    hex
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression: a clip no GPU path takes (THE FINALS'
    /// `gbrp`) runs from its recorded masks, and is refused only on a cache miss.
    #[test]
    fn recorded_masks_are_read_before_the_decode_is_asked_for() {
        let game = bsp_games::by_id(&bsp_model::game::GameId::new("valorant")).unwrap();
        let profile = Profile::for_game(game, None).unwrap();
        let dir = std::env::temp_dir().join(format!("detect-eval-order-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let run = Run {
            profile,
            profile_source: "valorant".to_owned(),
            clips: dir.clone(),
            labels: dir.clone(),
            out: dir.clone(),
            warm_up_s: 3.0,
            fps: 10,
            tolerance_s: 1.5,
            cache: Some(dir.clone()),
            sheets: false,
            decoder: Mutex::default(),
            stop: AtomicBool::default(),
            kept: Mutex::default(),
        };
        let refused = Err("gbrp: refused".to_owned());
        let info = ClipInfo { width: 1920, height: 1080, duration_s: 10.0, decode: refused };
        let span = Span { start_s: 0.0, duration_s: 10.0, crop: (0, 0, 1920, 1080) };
        let clip = Path::new("missing.mkv");
        let missed = Source::open(&run, clip, span, &info, "clip").err();
        let masks = blank_masks(&run.profile);
        let mut file = File::create(dir.join(format!("clip.{}.masks", cache_key(&run, span))))
            .map(BufWriter::new)
            .unwrap();
        masklog::write_header(&mut file, &masks).unwrap();
        masklog::write_frame(&mut file, &masks).unwrap();
        drop(file);
        let mut cached = Source::open(&run, clip, span, &info, "clip").unwrap();
        let mut read = blank_masks(&run.profile);
        let first = cached.next_into(&run.profile, &mut read).unwrap();
        drop(cached);
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(missed.as_deref(), Some("gbrp: refused"));
        assert!(first, "the recorded frame was read");
    }

    #[test]
    fn results_arrive_in_the_items_order_and_an_error_ends_the_run() {
        // The first item finishes last: it waits for the word of the second.
        let (send, second_ran) = mpsc::channel();
        let second_ran = Mutex::new(second_ran);
        let work = |&item: &usize| {
            match item {
                0 => second_ran.lock().unwrap().recv().unwrap(),
                1 => send.send(()).unwrap(),
                _ => {}
            }
            item
        };
        let stop = AtomicBool::default();
        let mut taken = Vec::new();
        let result = each_in_order(&[0, 1, 2, 3], (WORKERS, &stop), work, |item| {
            taken.push(item);
            if item == 2 { Err("third".to_owned()) } else { Ok(()) }
        });
        assert_eq!(result, Err("third".to_owned()));
        assert_eq!(taken, [0, 1, 2]);
        assert!(stop.into_inner(), "the clips still running are told");
    }

    #[test]
    fn the_window_is_clamped_to_the_clip_and_an_empty_one_is_refused() {
        assert_eq!(clip_window([80.1, 120.1], 120.076), Some([80.1, 120.076]));
        assert_eq!(clip_window([-2.0, 66.94], 66.94), Some([0.0, 66.94]));
        assert_eq!(clip_window([130.0, 140.0], 120.0), None);
        assert_eq!(clip_window([50.0, 50.0], 120.0), None);
    }

    /// Regression: the recorder names an auto clip after its events
    /// (`18-55-10 4 kills, revive`), and the bare name put a column too many into `ticks.csv`.
    #[test]
    fn a_clip_name_with_a_comma_stays_one_csv_field() {
        assert_eq!(csv_field("20-06-51 Clip"), "20-06-51 Clip");
        assert_eq!(csv_field("18-55-10 4 kills, revive"), "\"18-55-10 4 kills, revive\"");
        assert_eq!(csv_field("a \"b\""), "\"a \"\"b\"\"\"");
    }
}

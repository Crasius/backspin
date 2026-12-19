//! The export card's words: what the queue's state reads as on `ui_widgets::feedback::job_card`.
//! [`card`] picks the card and words it as plain data, which the tests read without egui;
//! [`Card::show`] hands it to the widget.
//!
//! - **Which card.** An export runs: Running, with the batch's other exports as its rows. A
//!   game is in front: Waiting, for the export that is held or the next one that would start.
//!   The batch ended: Done or Failed for a batch of one, Batch for more.
//! - **The step** is what the worker does in words: "Starting", "Reading", "Encoding 720p60 at
//!   3.1 Mbit/s" (what the worker resolved the job to), "Encoding again to fit 20 MB" for a
//!   pass after the first, "Writing", and "Cancelling" until a cancelled worker is gone.
//! - **A failure** is its sentence and its ways out ([`failure`]; UW-01, UW-03). Which export a way
//!   acts on is [`target`]: the first failed one that offers it.

use bsp_decode::{Backend, DecodeError, Refusal, RuntimeState};
use bsp_ipc::{DecodeLack, ExportFailure, ExportStep, SoundAsk, Undecodable, VideoAsk};
use bsp_model::clip::VideoCodec;
use bsp_model::settings::{Limit, Plan};
use bsp_model::time::TimeSpan;
use bsp_model::units::ByteSize;
use egui::{Context, Rect};
use ui_settings::logic::export::{size_words, tenths_mbit};
use ui_widgets::feedback::job_card::{
    self, Act, Batch, Done, Failed, Failure, JobCard, QueueRow, RowState, Running, Shown, Waiting,
};
use ui_widgets::time_text;

use super::queue::{Fault, Job, Order, Queue, Run, State};

/// One export of the batch beside the running one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// Made, with its size.
    Done(String),
    Waiting,
    Failed,
}

/// One failed export of a batch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failing {
    pub clip: String,
    pub sentence: String,
    pub ways: Vec<Act>,
}

/// The card the queue shows (module doc).
#[derive(Clone, Debug, PartialEq)]
pub enum Card {
    Running {
        at: usize,
        of: usize,
        clip: String,
        preset: String,
        step: String,
        fraction: f32,
        left: Option<String>,
        rows: Vec<(String, Row)>,
        is_open: bool,
    },
    Waiting {
        clip: String,
        preset: String,
        game: String,
        fraction: f32,
    },
    Done {
        file: String,
        result: String,
        took: String,
    },
    Batch {
        count: usize,
        preset: String,
        total: String,
        took: String,
        failures: Vec<Failing>,
    },
    Failed {
        sentence: String,
        ways: Vec<Act>,
    },
}

impl Card {
    /// Draws the card at the lower right of `free`.
    pub fn show(&self, ctx: &Context, free: Rect) -> Shown {
        match self {
            Self::Running { at, of, clip, preset, step, fraction, left, rows, is_open } => {
                let queue: Vec<QueueRow<'_>> = rows
                    .iter()
                    .map(|(clip, row)| QueueRow {
                        clip,
                        state: match row {
                            Row::Done(size) => RowState::Done(size),
                            Row::Waiting => RowState::Waiting,
                            Row::Failed => RowState::Failed,
                        },
                    })
                    .collect();
                let running = Running {
                    at: *at,
                    of: *of,
                    clip,
                    preset,
                    step,
                    fraction: *fraction,
                    left: left.as_deref(),
                    queue: &queue,
                    is_open: *is_open,
                };
                job_card::show(ctx, &JobCard::Running(running), free)
            }
            Self::Waiting { clip, preset, game, fraction } => {
                let waiting = Waiting { clip, preset, game, fraction: *fraction };
                job_card::show(ctx, &JobCard::Waiting(waiting), free)
            }
            Self::Done { file, result, took } => {
                job_card::show(ctx, &JobCard::Done(Done { file, result, took }), free)
            }
            Self::Batch { count, preset, total, took, failures } => {
                let failures: Vec<Failure<'_>> = failures
                    .iter()
                    .map(|failing| Failure {
                        clip: &failing.clip,
                        sentence: &failing.sentence,
                        ways: &failing.ways,
                    })
                    .collect();
                let batch = Batch { count: *count, preset, total, took, failures: &failures };
                job_card::show(ctx, &JobCard::Batch(batch), free)
            }
            Self::Failed { sentence, ways } => {
                job_card::show(ctx, &JobCard::Failed(Failed { sentence, ways }), free)
            }
        }
    }
}

/// The card of `queue`; none while it holds no export.
pub fn card(queue: &Queue) -> Option<Card> {
    let jobs = queue.jobs();
    let running = jobs.iter().position(|job| matches!(job.state, State::Running(_)));
    let waiting = jobs.iter().position(|job| job.state == State::Waiting);
    let current = running.or(waiting).and_then(|at| Some((at, jobs.get(at)?)));
    let Some((at, job)) = current else {
        return ended(jobs);
    };
    let (clip, preset) = (job.order.clip.clone(), job.order.preset_name.clone());
    let idle = Run::default();
    let run = if let State::Running(run) = &job.state { run } else { &idle };
    let fraction = run.fraction(mixes(&job.order));
    if let Some(game) = queue.front() {
        return Some(Card::Waiting { clip, preset, game: game.to_owned(), fraction });
    }
    let others = jobs.iter().enumerate().filter(|(other, _)| *other != at);
    Some(Card::Running {
        at: at + 1,
        of: jobs.len(),
        clip,
        preset,
        step: step_words(&job.order, run),
        fraction,
        left: run.left.map(time_text::clock),
        rows: others.map(|(_, other)| (other.order.clip.clone(), row(other))).collect(),
        is_open: queue.is_open(),
    })
}

/// The card of a batch that ended.
fn ended(jobs: &[Job]) -> Option<Card> {
    if let [only] = jobs {
        return match &only.state {
            State::Done(made) => Some(Card::Done {
                file: file_name(&made.file),
                result: result_words(made.plan.as_ref(), made.bytes),
                took: time_text::clock(made.elapsed),
            }),
            State::Failed(fault) => {
                let (sentence, ways) = failure(*fault, &only.order);
                Some(Card::Failed { sentence, ways })
            }
            State::Waiting | State::Running(_) => None,
        };
    }
    let first = jobs.first()?;
    let one_preset = jobs.iter().all(|job| job.order.preset_name == first.order.preset_name);
    let preset =
        if one_preset { first.order.preset_name.clone() } else { "Several presets".to_owned() };
    let (mut bytes, mut took, mut failures) = (0_u64, TimeSpan::ZERO, Vec::new());
    for job in jobs {
        match &job.state {
            State::Done(made) => {
                bytes = bytes.saturating_add(made.bytes.as_bytes());
                took = took + made.elapsed;
            }
            State::Failed(fault) => {
                let (sentence, ways) = failure(*fault, &job.order);
                failures.push(Failing { clip: job.order.clip.clone(), sentence, ways });
            }
            State::Waiting | State::Running(_) => {}
        }
    }
    Some(Card::Batch {
        count: jobs.len(),
        preset,
        total: size_words(ByteSize::from_bytes(bytes)),
        took: time_text::clock(took),
        failures,
    })
}

/// The export of `queue` a way out acts on: the first failed one that offers `act`.
pub fn target(queue: &Queue, act: Act) -> Option<&Order> {
    queue.jobs().iter().find_map(|job| match job.state {
        State::Failed(fault) if failure(fault, &job.order).1.contains(&act) => Some(&job.order),
        _ => None,
    })
}

fn row(job: &Job) -> Row {
    match &job.state {
        State::Done(made) => Row::Done(size_words(made.bytes)),
        State::Failed(_) => Row::Failed,
        State::Waiting | State::Running(_) => Row::Waiting,
    }
}

/// Whether the export reads and mixes the sound before it encodes.
fn mixes(order: &Order) -> bool {
    order.make.as_ref().is_some_and(|make| matches!(make.sound, SoundAsk::Mix { .. }))
}

/// The size a size preset's export must fit.
fn size_limit(order: &Order) -> Option<ByteSize> {
    match order.make.as_ref()?.video {
        VideoAsk::Preset { limit: Limit::Size(size), .. } => Some(size),
        VideoAsk::Preset { .. } | VideoAsk::AsSource | VideoAsk::Recode { .. } => None,
    }
}

fn step_words(order: &Order, run: &Run) -> String {
    if run.is_cancelled {
        return "Cancelling".to_owned();
    }
    match (run.step, run.plan) {
        (None, _) => "Starting".to_owned(),
        (Some(ExportStep::Reading), _) => "Reading".to_owned(),
        (Some(ExportStep::Writing), _) => "Writing".to_owned(),
        (Some(ExportStep::Encoding), _) if run.pass > 1 => match size_limit(order) {
            Some(size) => format!("Encoding again to fit {}", size_words(size)),
            None => "Encoding again".to_owned(),
        },
        (Some(ExportStep::Encoding), Some(plan)) => {
            format!("Encoding {} at {}", shape(&plan), tenths_mbit(plan.video_bitrate))
        }
        (Some(ExportStep::Encoding), None) => "Encoding".to_owned(),
    }
}

/// A plan's picture and frame rate: "720p60".
fn shape(plan: &Plan) -> String {
    format!("{}p{}", plan.size.height, plan.frame_rate.rounded())
}

/// What a file became: "720p60, 18.9 MB".
fn result_words(plan: Option<&Plan>, bytes: ByteSize) -> String {
    match plan {
        Some(plan) => format!("{}, {}", shape(plan), size_words(bytes)),
        None => size_words(bytes),
    }
}

fn file_name(file: &std::path::Path) -> String {
    file.file_name().unwrap_or(file.as_os_str()).to_string_lossy().into_owned()
}

/// The decoder's own sentence for why the graphics card does not decode the clip
/// (`bsp_decode::DecodeError::sentence`), from what the worker sent of it.
fn decoder_sentence(why: Undecodable) -> &'static str {
    let error = match why {
        Undecodable::NoAdapter => DecodeError::NoAdapter,
        Undecodable::NoBackend { vendor } => DecodeError::NoBackend { vendor },
        // Every state of the runtime has the one sentence: update the driver.
        Undecodable::Driver => DecodeError::Runtime(RuntimeState::Missing),
        Undecodable::Refused { codec, full_chroma, bit_depth, lacks } => {
            let why = match lacks {
                DecodeLack::Codec => Refusal::Codec,
                DecodeLack::FullChroma => Refusal::FullChroma,
                DecodeLack::BitDepth => Refusal::BitDepth,
                DecodeLack::Size => Refusal::Size,
            };
            DecodeError::Refused { codec, full_chroma, bit_depth, why }
        }
        // The sentence names neither the backend nor the call that failed.
        Undecodable::Failed => DecodeError::Failed { backend: Backend::Nvdec, call: "", code: 0 },
    };
    error.sentence()
}

/// The sentence of a failed export and its ways out, the first one the card's primary button
/// (module doc).
pub fn failure(fault: Fault, order: &Order) -> (String, Vec<Act>) {
    let plain = |sentence: &str, ways: &[Act]| (sentence.to_owned(), ways.to_vec());
    match fault {
        Fault::Worker(ExportFailure::TooLong) => {
            (too_long(order), vec![Act::OpenInTrim, Act::EditPreset])
        }
        Fault::Worker(ExportFailure::NoCodec) => (no_codec(order), vec![Act::EditPreset]),
        Fault::Worker(ExportFailure::NoEncoder) => plain(
            "The graphics card's encoder is not available. Another program may be using it, or \
             the graphics driver is too old.",
            &[Act::TryAgain],
        ),
        Fault::Worker(ExportFailure::DiskFull) => plain(
            "The drive of the Exports folder is full. Nothing was left behind.",
            &[Act::TryAgain, Act::OpenFolder],
        ),
        Fault::Worker(ExportFailure::Destination) => (
            format!("The Exports folder cannot be made: {}.", order.folder.display()),
            vec![Act::ChangeFolder],
        ),
        Fault::Worker(ExportFailure::TenBit) => {
            plain("A 10-bit clip cannot be exported.", &[Act::ShowInFolder])
        }
        Fault::Worker(ExportFailure::Undecodable(Undecodable::Failed)) => {
            plain(decoder_sentence(Undecodable::Failed), &[Act::TryAgain])
        }
        Fault::Worker(ExportFailure::Undecodable(why)) => {
            plain(decoder_sentence(why), &[Act::ShowInFolder])
        }
        Fault::Worker(ExportFailure::Source) => plain(
            "The clip could not be read. It may be damaged or gone from its folder.",
            &[Act::ShowInFolder],
        ),
        // A preset's export leaves an overlay out that shows nothing and makes 4:2:0 of a 4:4:4
        // clip, and a cancelled export leaves the batch: these reach the card only from a
        // worker of another version.
        Fault::Worker(
            ExportFailure::FullChroma
            | ExportFailure::NoInput
            | ExportFailure::NothingToDraw
            | ExportFailure::Job
            | ExportFailure::Other
            | ExportFailure::Cancelled,
        )
        | Fault::Crashed => plain("The export stopped with an error.", &[Act::TryAgain]),
        Fault::NoWorker => plain(
            "Backspin Recorder.exe does the export and did not start. It belongs beside \
             Backspin.exe.",
            &[Act::TryAgain],
        ),
        Fault::NoPreset => plain("Its preset is gone. Choose another one.", &[Act::EditPreset]),
        Fault::NoName => plain(
            "Every name for this export is taken in the Exports folder. Move or delete some \
             exports.",
            &[Act::OpenFolder],
        ),
    }
}

/// "12:40 does not fit into 20 MB. Shorten it in Trim or use a larger preset."
fn too_long(order: &Order) -> String {
    let length = order.length.map_or_else(|| "The clip".to_owned(), time_text::clock);
    let limit = size_limit(order).map_or_else(|| "the preset's size".to_owned(), size_words);
    format!("{length} does not fit into {limit}. Shorten it in Trim or use a larger preset.")
}

/// "This graphics card does not encode AV1. Choose H.264 or HEVC in the preset."
fn no_codec(order: &Order) -> String {
    let codec = match order.make.as_ref().map(|make| make.video) {
        Some(VideoAsk::Preset { codec, .. } | VideoAsk::Recode { codec, .. }) => codec,
        Some(VideoAsk::AsSource) | None => {
            return "This graphics card does not encode the preset's codec. Choose another one \
                    in the preset."
                .to_owned();
        }
    };
    let others = match codec {
        VideoCodec::Av1 => [VideoCodec::H264, VideoCodec::Hevc],
        VideoCodec::Hevc => [VideoCodec::H264, VideoCodec::Av1],
        VideoCodec::H264 => [VideoCodec::Hevc, VideoCodec::Av1],
    };
    let [first, second] = others.map(VideoCodec::label);
    format!(
        "This graphics card does not encode {}. Choose {first} or {second} in the preset.",
        codec.label()
    )
}

#[cfg(test)]
mod tests {
    use bsp_ipc::{DecodeLack, ExportFailure, ExportStep, Undecodable, VideoAsk};
    use bsp_model::clip::VideoCodec;
    use ui_widgets::feedback::job_card::Act;

    use super::{Card, card, failure};
    use crate::app::exports::queue::tests::{at, done, file, order, progress};
    use crate::app::exports::queue::{Event, Fault, Order, Queue, Told};

    /// The words of the step of the card of `queue`, and the time left.
    fn running(queue: &Queue) -> (String, Option<String>) {
        match card(queue) {
            Some(Card::Running { step, left, .. }) => (step, left),
            other => panic!("an export runs: {other:?}"),
        }
    }

    #[test]
    fn the_running_card_says_what_the_worker_does_and_how_long_it_takes() {
        let mut queue = Queue::default();
        assert_eq!(card(&queue), None, "no export, no card");
        queue.step(at(0), Event::Add(vec![order("Ace")]));
        let id = queue.jobs()[0].id;
        let mut told = |millis, told| {
            queue.step(at(millis), Event::Told(id, told));
            running(&queue)
        };
        assert_eq!(told(0, progress(ExportStep::Reading, 1, 10, 2_880)).0, "Reading");
        // No plan was told: the step has no numbers to say.
        assert_eq!(told(0, progress(ExportStep::Encoding, 1, 0, 2_880)).0, "Encoding");
        let paced = told(3_000, progress(ExportStep::Encoding, 1, 180, 2_880));
        assert_eq!(paced.1.as_deref(), Some("0:45"), "60 frames a second, 2,700 to go");
        let again = told(60_000, progress(ExportStep::Encoding, 2, 0, 2_880));
        assert_eq!(again, ("Encoding again to fit 20 MB".to_owned(), None));
        assert_eq!(told(90_000, progress(ExportStep::Writing, 2, 0, 2_880)).0, "Writing");
        queue.step(at(90_000), Event::Cancel);
        assert_eq!(running(&queue).0, "Cancelling");
    }

    #[test]
    fn a_batch_of_several_presets_says_so_and_adds_its_files_up() {
        let mut queue = Queue::default();
        let youtube = Order { preset_name: "YouTube".to_owned(), ..order("Clutch") };
        queue.step(at(0), Event::Add(vec![order("Ace"), youtube]));
        for (clip, megabytes) in [("Ace", 19), ("Clutch", 74)] {
            let running = queue.jobs().iter().find(|job| job.order.clip == clip).unwrap().id;
            for told in [Told::Named(file(clip)), done(megabytes, 41), Told::Gone] {
                queue.step(at(0), Event::Told(running, told));
            }
        }
        let batch = Card::Batch {
            count: 2,
            preset: "Several presets".to_owned(),
            total: "93 MB".to_owned(),
            took: "1:22".to_owned(),
            failures: Vec::new(),
        };
        assert_eq!(card(&queue), Some(batch));
    }

    #[test]
    fn each_failure_says_what_happened_and_offers_its_ways_out() {
        let discord = order("Ace");
        let said = |reason| failure(Fault::Worker(reason), &discord);
        let too_long = "0:48 does not fit into 20 MB. Shorten it in Trim or use a larger preset.";
        let ways = vec![Act::OpenInTrim, Act::EditPreset];
        assert_eq!(said(ExportFailure::TooLong), (too_long.to_owned(), ways));
        assert_eq!(said(ExportFailure::DiskFull).1, [Act::TryAgain, Act::OpenFolder]);
        assert_eq!(said(ExportFailure::NoEncoder).1, [Act::TryAgain]);
        let folder = r"The Exports folder cannot be made: C:\Clips\Exports.";
        assert_eq!(said(ExportFailure::Destination), (folder.to_owned(), vec![Act::ChangeFolder]));
        let refused = |lacks| Undecodable::Refused {
            codec: VideoCodec::Hevc,
            full_chroma: true,
            bit_depth: 8,
            lacks,
        };
        let unreadable = [
            ExportFailure::TenBit,
            ExportFailure::Undecodable(refused(DecodeLack::FullChroma)),
            ExportFailure::Undecodable(Undecodable::Driver),
            ExportFailure::Source,
        ];
        for reason in unreadable {
            assert_eq!(said(reason).1, [Act::ShowInFolder], "{reason:?}: the clip itself");
        }
        // The decoder's own sentence; a decoder that failed on the way may work again.
        let card = said(ExportFailure::Undecodable(refused(DecodeLack::FullChroma))).0;
        assert_eq!(card, "This graphics card cannot decode HEVC in 4:4:4.");
        let card = said(ExportFailure::Undecodable(refused(DecodeLack::Size))).0;
        assert_eq!(card, "This graphics card cannot decode a picture this large.");
        let driver = said(ExportFailure::Undecodable(Undecodable::Driver)).0;
        assert_eq!(driver, "Update the graphics driver to play clips.");
        let failed = said(ExportFailure::Undecodable(Undecodable::Failed));
        assert_eq!(failed, ("The graphics card's decoder failed.".to_owned(), vec![Act::TryAgain]));
        // The codec the graphics card lacks, and the two it may have.
        let mut av1 = order("Ace");
        if let Some(VideoAsk::Preset { codec, .. }) = av1.make.as_mut().map(|make| &mut make.video)
        {
            *codec = VideoCodec::Av1;
        }
        let no_codec =
            "This graphics card does not encode AV1. Choose H.264 or HEVC in the preset.";
        let said = failure(Fault::Worker(ExportFailure::NoCodec), &av1);
        assert_eq!(said, (no_codec.to_owned(), vec![Act::EditPreset]));
        // What the app found itself.
        assert_eq!(failure(Fault::NoPreset, &discord).1, [Act::EditPreset]);
        assert_eq!(failure(Fault::NoName, &discord).1, [Act::OpenFolder]);
        for fault in [Fault::NoWorker, Fault::Crashed] {
            assert_eq!(failure(fault, &discord).1, [Act::TryAgain], "{fault:?}");
        }
    }
}

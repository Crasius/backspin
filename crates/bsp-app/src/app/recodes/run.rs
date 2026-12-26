//! One clip's re-encode on a thread of its own (`bsp-app-recode`): the export worker makes the
//! smaller video beside the clip, and the clip takes it in its place.
//!
//! 1. **Encode.** The worker (`super::super::exports::worker`) writes the video under a temp name
//!    beside the clip (`bsp_store::atomic::temp_path`, so both sit on one volume), every sound
//!    track copied as it is. What it tells comes to the window as [`Told`].
//! 2. **Weigh.** A result that is not smaller than the clip's video is thrown away and the clip
//!    stays as it is ([`Told::NotSmaller`]): the point of a re-encode is the space.
//! 3. **Check.** The new file is read back: a complete video and as many sound tracks as the
//!    clip has, else it is thrown away.
//! 4. **Swap.** The clip's input track is copied beside the new video, since every frame keeps
//!    its time, and `bsp_store::library::replace_video` puts both in the clip's place and
//!    writes the sidecar with the new video's facts, all or nothing. The clip keeps its id, its
//!    name, its markers and its place in the library.
//!
//! Every failure leaves the clip as it was and removes what the run wrote.

use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::ChildStdin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use bsp_ipc::{
    EXPORT_CANCEL, EXPORT_PAUSE, EXPORT_RESUME, ExportFailure, ExportJob, ExportNotice, SoundAsk,
    VideoAsk,
};
use bsp_model::settings::Recode;
use bsp_model::units::ByteSize;
use bsp_store::library::input::input_path;
use bsp_store::library::{ClipEntry, VideoChanged, read_entry, replace_video};

use super::super::exports::worker::{self, NotStarted};

/// What a run tells the window.
#[derive(Debug)]
pub enum Told {
    /// The share of the frames encoded, 0 to 1.
    Progress(f32),
    /// The clip holds the new video now; the size its video had before.
    Replaced(Box<ClipEntry>, ByteSize),
    /// The new video was not smaller; the clip is as it was.
    NotSmaller,
    /// Why the clip stays as it was, for the user.
    Failed(String),
    /// The user cancelled it; the clip is as it was.
    Cancelled,
}

/// A word to the running worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    Pause,
    Resume,
    Cancel,
}

/// How the window speaks to a run: the worker's input, or a test's stand-in.
pub trait Say: Send + Sync {
    fn say(&self, word: Word);
}

/// How a run tells the window.
pub type Tell = Arc<dyn Fn(Told) + Send + Sync>;

/// Starts runs: the shipped app's worker processes, or a test's fake.
pub trait Runs {
    /// Starts the run of the clip of `video` with `recode`; what it learns arrives through
    /// `tell`, one [`Told`] that ends it last.
    fn start(&mut self, video: PathBuf, recode: Recode, tell: Tell) -> Arc<dyn Say>;
}

/// The shipped app's runs: a thread and a worker process each, the job files in `job_dir`.
pub struct Processes {
    pub job_dir: PathBuf,
}

impl Runs for Processes {
    fn start(&mut self, video: PathBuf, recode: Recode, tell: Tell) -> Arc<dyn Say> {
        start(video, recode, self.job_dir.clone(), &tell)
    }
}

/// The worker's standard input, which the window speaks to and the run's thread brings once
/// the process stands; words said before are kept and written first. A cancel is remembered:
/// one said after the worker's last line still keeps the clip as it was.
#[derive(Default)]
pub struct Input(Mutex<(Option<ChildStdin>, Vec<Word>)>, AtomicBool);

impl Say for Input {
    fn say(&self, word: Word) {
        if word == Word::Cancel {
            self.1.store(true, Ordering::SeqCst);
        }
        let mut pipe = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match &mut pipe.0 {
            Some(stdin) => write_word(stdin, word),
            None => pipe.1.push(word),
        }
    }
}

impl Input {
    fn attach(&self, mut stdin: ChildStdin) {
        let mut pipe = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for word in pipe.1.drain(..) {
            write_word(&mut stdin, word);
        }
        pipe.0 = Some(stdin);
    }

    fn was_cancelled(&self) -> bool {
        self.1.load(Ordering::SeqCst)
    }
}

fn write_word(input: &mut impl Write, word: Word) {
    let line = match word {
        Word::Pause => EXPORT_PAUSE,
        Word::Resume => EXPORT_RESUME,
        Word::Cancel => EXPORT_CANCEL,
    };
    // A worker that is gone has ended already.
    let _gone = writeln!(input, "{line}").and_then(|()| input.flush());
}

/// Starts the run of the clip of `video` with `recode` on its own thread; what it learns goes
/// to `tell`, one [`Told`] that ends it last. The clip is read there, as it is on the disk then.
fn start(video: PathBuf, recode: Recode, job_dir: PathBuf, tell: &Tell) -> Arc<dyn Say> {
    let input = Arc::new(Input::default());
    let heard = Arc::clone(&input);
    let told = Arc::clone(tell);
    let thread = std::thread::Builder::new().name("bsp-app-recode".to_owned()).spawn(move || {
        let last = match read_entry(&video) {
            Ok(entry) => run(&entry, recode, &job_dir, &heard, &*told),
            Err(error) => Told::Failed(format!("The clip could not be read: {error}.")),
        };
        told(last);
    });
    if let Err(error) = thread {
        tracing::warn!(%error, "re-encode: no thread for the run");
        tell(Told::Failed("Backspin could not start the re-encode. Try again.".to_owned()));
    }
    input
}

/// The whole run (module doc); its last word.
fn run(
    entry: &ClipEntry,
    recode: Recode,
    job_dir: &Path,
    input: &Input,
    tell: &dyn Fn(Told),
) -> Told {
    let Ok(temp) = bsp_store::atomic::temp_path(&entry.video_path) else {
        return Told::Failed("The clip's file has no name to write beside.".to_owned());
    };
    let job = ExportJob {
        source: entry.video_path.clone(),
        destination: temp.clone(),
        range: None,
        video: VideoAsk::Recode {
            codec: recode.codec,
            rate: recode.rate,
            lines: recode.lines,
            fps: recode.fps,
        },
        sound: SoundAsk::copy_all(),
        overlay: None,
        cover: None,
    };
    let told = match encode(job_dir, &job, input, tell) {
        Ok(_) if input.was_cancelled() => Told::Cancelled,
        Ok(bytes) => swap(entry, &temp, bytes),
        Err(told) => told,
    };
    if !matches!(told, Told::Replaced(..)) {
        remove(&temp);
        remove(&input_path(&temp));
    }
    told
}

/// Runs the worker on `job` to its end; the new file's size, or the run's last word.
fn encode(
    job_dir: &Path,
    job: &ExportJob,
    input: &Input,
    tell: &dyn Fn(Told),
) -> Result<ByteSize, Told> {
    let (job_file, mut worker) = worker::start(job_dir, job).map_err(|not| {
        Told::Failed(match not {
            NotStarted::NoWorker => "The recorder's program is missing, so nothing can be \
                re-encoded. Reinstall Backspin."
                .to_owned(),
            NotStarted::NoJobFile => "Backspin could not write the job. Try again.".to_owned(),
        })
    })?;
    if let Some(stdin) = worker.stdin.take() {
        input.attach(stdin);
    }
    let mut last = Err(Told::Failed("The re-encode ended without a result. Try again.".to_owned()));
    if let Some(output) = worker.stdout.take() {
        for line in BufReader::new(output).lines() {
            let Ok(line) = line else { break };
            match ExportNotice::from_line(&line) {
                Some(ExportNotice::Progress { frames_done, frames, .. }) if frames > 0 => {
                    #[expect(clippy::cast_precision_loss, reason = "a bar's length")]
                    let part = frames_done.min(frames) as f32 / frames as f32;
                    tell(Told::Progress(part));
                }
                Some(ExportNotice::Done { bytes, .. }) => last = Ok(bytes),
                Some(ExportNotice::Failed { reason: ExportFailure::Cancelled, .. }) => {
                    last = Err(Told::Cancelled);
                }
                Some(ExportNotice::Failed { reason, detail }) => {
                    tracing::warn!(?reason, %detail, "re-encode: the worker failed");
                    last = Err(Told::Failed(sentence(reason)));
                }
                Some(_) | None => {}
            }
        }
    }
    if let Err(error) = worker.wait() {
        tracing::warn!(%error, "re-encode: the worker's end was not seen");
    }
    drop(job_file);
    if input.was_cancelled() && last.is_err() {
        return Err(Told::Cancelled);
    }
    last
}

/// Weighs, checks and swaps in the new video at `temp` of `bytes` (module doc, steps 2 to 4).
fn swap(entry: &ClipEntry, temp: &Path, bytes: ByteSize) -> Told {
    if bytes >= entry.size {
        return Told::NotSmaller;
    }
    let probe = match bsp_media::probe(temp) {
        Ok(probe) => probe,
        Err(error) => return unreadable(&error.to_string()),
    };
    let Some(video) = probe.video.filter(|_| !probe.truncated && probe.frames > 0) else {
        return unreadable("no complete video");
    };
    if probe.audio.len() != entry.sidecar.audio.len() {
        return unreadable("the sound tracks");
    }
    let companion = input_path(&entry.video_path);
    if companion.exists()
        && let Err(error) = std::fs::copy(&companion, input_path(temp))
    {
        tracing::warn!(%error, "re-encode: the input track was not copied");
        return Told::Failed(disk_sentence(&error));
    }
    let replaced = replace_video(entry, temp, |sidecar| {
        sidecar.video = bsp_model::clip::VideoInfo { hdr: sidecar.video.hdr, ..video };
        // Every frame keeps its time, so the markers and a kept trim stay as they are.
        sidecar.duration = probe.duration;
    });
    match replaced {
        Ok(new) => Told::Replaced(Box::new(new), entry.size),
        Err(error) => Told::Failed(swap_sentence(&error)),
    }
}

fn unreadable(what: &str) -> Told {
    tracing::warn!("re-encode: the new video read back wrong ({what}); the clip stays");
    Told::Failed(
        "The new video did not read back as it was written, so the clip stays as it is. Check \
         the drive and try again."
            .to_owned(),
    )
}

/// The plain reason the swap failed (UW-03), as the editor's cut words it.
fn swap_sentence(error: &io::Error) -> String {
    // ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION and ERROR_UNABLE_TO_REMOVE_REPLACED: a
    // program holds the video without the share to delete it.
    if matches!(error.raw_os_error(), Some(32 | 33 | 1175)) {
        "Another program has the clip open. Close it there and try again.".to_owned()
    } else if VideoChanged::is(error) {
        "The clip changed while it was re-encoded, so it stays as it is now.".to_owned()
    } else {
        disk_sentence(error)
    }
}

fn disk_sentence(error: &io::Error) -> String {
    if error.kind() == io::ErrorKind::StorageFull || matches!(error.raw_os_error(), Some(39 | 112))
    {
        "The drive is full. The clip stays as it is.".to_owned()
    } else {
        format!("The clip could not be replaced ({error}). It stays as it is.")
    }
}

/// The user's sentence for a worker's failure (UW-03).
fn sentence(reason: ExportFailure) -> String {
    let said = match reason {
        ExportFailure::FullChroma => {
            "The clip is recorded in 4:4:4, whose colour detail a re-encode would lose."
        }
        ExportFailure::TenBit => "A 10-bit clip can't be re-encoded.",
        ExportFailure::Undecodable(_) => "The graphics card can't decode this clip.",
        ExportFailure::NoEncoder => {
            "No hardware encoder is free. Close other programs that record and try again."
        }
        ExportFailure::NoCodec => "The graphics card doesn't encode the codec this template names.",
        ExportFailure::DiskFull => "The drive is full.",
        ExportFailure::Source => "The clip could not be read.",
        ExportFailure::Destination
        | ExportFailure::Job
        | ExportFailure::Cancelled
        | ExportFailure::NoInput
        | ExportFailure::NothingToDraw
        | ExportFailure::TooLong
        | ExportFailure::Other => "The re-encode failed.",
    };
    format!("{said} The clip stays as it is.")
}

fn remove(path: &Path) {
    if let Err(error) = std::fs::remove_file(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(%error, "re-encode: {} stays", path.display());
    }
}

#[cfg(test)]
mod tests {
    use bsp_media::test_support::{self, TempDir};
    use bsp_model::clip::{AudioTrackKind, Sidecar};
    use bsp_store::library;

    use super::*;

    /// A library clip of the real fixture with `tracks` sound tracks, a trim kept beside it and
    /// an input track; its sidecar says 1440p at 100 Mbit/s, as an old large clip would.
    fn clip(dir: &TempDir, tracks: &[AudioTrackKind]) -> ClipEntry {
        let video = dir.join("clip.mp4");
        test_support::write_clip(&video, tracks, None);
        let audio: Vec<String> = tracks
            .iter()
            .map(|kind| {
                let kind = serde_json::to_string(kind).unwrap();
                format!(r#"{{"kind":{kind},"sample_rate":48000,"channels":2}}"#)
            })
            .collect();
        let sidecar: Sidecar = serde_json::from_str(&format!(
            r#"{{"version":5,"id":"7","game":"test","game_name":"Test Game","kind":"auto",
            "created":1,"duration":30000000,"video":{{"codec":"hevc","width":2560,
            "height":1440,"frame_rate":{{"num":144,"den":1}},"bitrate":100000000}},
            "audio":[{}],"trim":{{"start":0,"end":10000000}}}}"#,
            audio.join(",")
        ))
        .unwrap();
        std::fs::write(input_path(&video), b"input track").unwrap();
        library::write_new(&sidecar, &video).unwrap()
    }

    /// What the worker made, beside the clip under its temp name.
    fn made(entry: &ClipEntry, tracks: &[AudioTrackKind]) -> PathBuf {
        let temp = bsp_store::atomic::temp_path(&entry.video_path).unwrap();
        test_support::write_clip(&temp, tracks, None);
        temp
    }

    #[test]
    fn a_smaller_video_takes_the_clips_place_with_its_input_track_and_new_facts() {
        let dir = TempDir::new("recode-swap");
        let kinds = [AudioTrackKind::Game, AudioTrackKind::Microphone];
        let entry = clip(&dir, &kinds);
        let temp = made(&entry, &kinds);
        let smaller = ByteSize::from_bytes(entry.size.as_bytes() - 1);
        let Told::Replaced(new, before) = swap(&entry, &temp, smaller) else {
            panic!("replaced");
        };
        assert_eq!((new.id, &new.video_path, before), (entry.id, &entry.video_path, entry.size));
        let read = library::read_entry(&entry.video_path).unwrap();
        let probe = bsp_media::probe(&entry.video_path).unwrap();
        assert_eq!(read.sidecar.video, probe.video.unwrap(), "the new video's facts");
        assert_eq!(read.sidecar.duration, probe.duration);
        assert_eq!(read.sidecar.trim, entry.sidecar.trim, "every frame keeps its time");
        assert_eq!(read.sidecar.audio, entry.sidecar.audio, "every sound track stays");
        let companion = std::fs::read(input_path(&entry.video_path)).unwrap();
        assert_eq!(companion, b"input track", "the input track stays with the clip");
        assert!(!temp.exists() && !input_path(&temp).exists(), "nothing left beside it");
    }

    /// The point of a re-encode is the space: a result as large as the clip is not taken.
    #[test]
    fn a_video_that_is_not_smaller_leaves_the_clip_as_it_was() {
        let dir = TempDir::new("recode-larger");
        let kinds = [AudioTrackKind::Game];
        let entry = clip(&dir, &kinds);
        let temp = made(&entry, &kinds);
        assert!(matches!(swap(&entry, &temp, entry.size), Told::NotSmaller));
        let read = library::read_entry(&entry.video_path).unwrap();
        assert_eq!(read.sidecar, entry.sidecar, "the sidecar is as it was");
    }

    #[test]
    fn a_video_that_lost_a_sound_track_leaves_the_clip_as_it_was() {
        let dir = TempDir::new("recode-tracks");
        let entry = clip(&dir, &[AudioTrackKind::Game, AudioTrackKind::System]);
        let temp = made(&entry, &[AudioTrackKind::Game]);
        let smaller = ByteSize::from_bytes(1);
        assert!(matches!(swap(&entry, &temp, smaller), Told::Failed(_)));
        let read = library::read_entry(&entry.video_path).unwrap();
        assert_eq!(read.sidecar, entry.sidecar);
        assert_eq!(read.size, entry.size, "the clip's own video");
    }

    /// A cancel said after the worker's last line still keeps the clip: the run reads it once the
    /// encode ended.
    #[test]
    fn a_cancel_said_after_the_worker_ended_is_still_heard() {
        let input = Input::default();
        input.say(Word::Pause);
        assert!(!input.was_cancelled());
        input.say(Word::Cancel);
        assert!(input.was_cancelled());
    }

    /// A cut while the clip was re-encoded wins: the re-encode of the video before it is not
    /// taken.
    #[test]
    fn a_clip_cut_meanwhile_is_not_replaced() {
        let dir = TempDir::new("recode-changed");
        let kinds = [AudioTrackKind::Game];
        let entry = clip(&dir, &kinds);
        let temp = made(&entry, &kinds);
        std::fs::write(&entry.video_path, b"cut meanwhile").unwrap();
        let smaller = ByteSize::from_bytes(1);
        let Told::Failed(sentence) = swap(&entry, &temp, smaller) else { panic!("refused") };
        assert!(sentence.contains("changed while it was re-encoded"), "{sentence}");
        assert_eq!(std::fs::read(&entry.video_path).unwrap(), b"cut meanwhile");
    }
}

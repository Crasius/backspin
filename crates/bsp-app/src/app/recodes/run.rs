//! One clip's re-encode on a thread of its own (`bsp-app-recode`): the export worker makes the
//! smaller video beside the clip, and the clip takes it in its place.
//!
//! 1. **Encode.** The worker (`super::super::exports::worker`), one for all clips of a batch, writes the
//!    video under a temp name beside the clip (`bsp_store::atomic::temp_path`, so both sit on one
//!    volume), every sound track copied as it is. What it tells comes to the window as [`Told`].
//! 2. **Weigh.** A result that is not smaller than the clip's video is thrown away and the clip
//!    stays as it is ([`Told::NotSmaller`]): the point of a re-encode is the space.
//! 3. **Check.** The new file is read back: a complete video and as many sound tracks as the
//!    clip has, else it is thrown away.
//! 4. **Swap.** `bsp_store::library::replace_video` puts the new video in the clip's place and
//!    writes the sidecar with its facts, all or nothing. The clip keeps its id, its name, its
//!    markers and its place in the library. Every frame keeps its time, so the input track stays
//!    where it is: no copy of the user's keys is made, which a program that dies would leave.
//!
//! Every failure leaves the clip as it was and removes what the run wrote. Until the new video is
//! whole, Windows does that for a program that dies, too (`bsp_model::unfinished`).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bsp_i18n::{Kept, kept, text};
use bsp_ipc::{ExportFailure, ExportJob, ExportNotice, SoundAsk, VideoAsk};
use bsp_model::clip::VideoInfo;
use bsp_model::settings::Recode;
use bsp_model::time::TimeSpan;
use bsp_model::units::ByteSize;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::{ClipEntry, VideoChanged, read_entry, replace_video};

pub(super) use super::super::exports::Word;
use super::super::exports::worker::{self, Kept as Between, Said};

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
    Failed(Kept),
    /// The user cancelled it; the clip is as it was.
    Cancelled,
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

    /// No run follows the last one now: nothing of it stays.
    fn rest(&mut self);
}

/// The shipped app's runs: a thread each, and one worker for those that follow each other.
pub struct Processes {
    library: Arc<Catalogue>,
    kept: Between,
}

impl Processes {
    pub fn new(library: Arc<Catalogue>) -> Self {
        Self { library, kept: Between::default() }
    }
}

impl Runs for Processes {
    /// The clip is read on the run's own thread, as it is on the disk then.
    fn start(&mut self, video: PathBuf, recode: Recode, tell: Tell) -> Arc<dyn Say> {
        let said = Arc::new(Said::over(&self.kept));
        let (heard, told, kept) = (Arc::clone(&said), Arc::clone(&tell), self.kept.clone());
        let library = Arc::clone(&self.library);
        let work = move || {
            let last = match read_entry(&video) {
                Ok(entry) => run(&library, (&entry, recode), (&kept, &heard), &*told),
                Err(error) => Told::Failed(kept!("clip_unread", error = error.to_string())),
            };
            told(last);
        };
        let thread = std::thread::Builder::new().name("bsp-app-recode".to_owned()).spawn(work);
        if let Err(error) = thread {
            tracing::warn!(%error, "re-encode: no thread for the run");
            tell(Told::Failed(text!("recode.no_start").into()));
        }
        said
    }

    fn rest(&mut self) {
        self.kept.end();
    }
}

impl Say for Said {
    fn say(&self, word: Word) {
        Self::say(self, word);
    }
}

/// The whole run (module doc); its last word.
fn run(
    library: &Catalogue,
    (entry, recode): (&ClipEntry, Recode),
    (kept, said): (&Between, &Said),
    tell: &dyn Fn(Told),
) -> Told {
    let Ok(temp) = bsp_store::atomic::temp_path(&entry.video_path) else {
        return Told::Failed(text!("recode.no_name").into());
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
        layers: None,
    };
    let made = encode(job, (kept, said), tell).and_then(|bytes| {
        if said.is_cancelled() { Err(Told::Cancelled) } else { check(entry, (&temp, bytes)) }
    });
    match made {
        Ok(facts) => swap(library, entry, (&temp, facts)),
        Err(told) => {
            remove(&temp);
            told
        }
    }
}

/// Has the worker do `job`; the new file's size, or the run's last word.
fn encode(
    job: ExportJob,
    (kept, said): (&Between, &Said),
    tell: &dyn Fn(Told),
) -> Result<ByteSize, Told> {
    let no_worker = |_| Told::Failed(text!("recode.no_worker").into());
    let mut worker = kept.ask(job, said).map_err(no_worker)?;
    let mut last = Err(Told::Failed(text!("recode.no_result").into()));
    while let Some(notice) = worker.hear() {
        match notice {
            ExportNotice::Progress { frames_done, frames, .. } if frames > 0 => {
                #[expect(clippy::cast_precision_loss, reason = "a bar's length")]
                let part = frames_done.min(frames) as f32 / frames as f32;
                tell(Told::Progress(part));
            }
            ExportNotice::Done { bytes, .. } => last = Ok(bytes),
            ExportNotice::Failed { reason: ExportFailure::Cancelled, .. } => {
                last = Err(Told::Cancelled);
            }
            ExportNotice::Failed { reason, detail } => {
                worker::log(reason, &detail);
                last = Err(Told::Failed(sentence(reason)));
            }
            ExportNotice::Started { .. } | ExportNotice::Progress { .. } => {}
        }
    }
    kept.keep(worker, said);
    if said.is_cancelled() && last.is_err() {
        return Err(Told::Cancelled);
    }
    last
}

/// Weighs and checks the new video at `temp` of `bytes` (module doc, steps 2 and 3); what is in it.
fn check(
    entry: &ClipEntry,
    (temp, bytes): (&Path, ByteSize),
) -> Result<(VideoInfo, TimeSpan), Told> {
    if bytes >= entry.size {
        return Err(Told::NotSmaller);
    }
    let probe = bsp_media::probe(temp).map_err(|error| unreadable(&error.to_string()))?;
    let video = probe.video.filter(|_| !probe.truncated && probe.frames > 0);
    let video = video.ok_or_else(|| unreadable("no complete video"))?;
    if probe.audio.len() == entry.sidecar.audio.len() {
        Ok((video, probe.duration))
    } else {
        Err(unreadable("the sound tracks"))
    }
}

/// Swaps in the new video at `temp` (module doc, step 4), which is the library's from here on.
fn swap(
    library: &Catalogue,
    entry: &ClipEntry,
    (temp, (video, duration)): (&Path, (VideoInfo, TimeSpan)),
) -> Told {
    let replaced = replace_video(library, entry, temp, |sidecar| {
        sidecar.video = VideoInfo { hdr: sidecar.video.hdr, ..video };
        // Every frame keeps its time, so the markers and a kept trim stay as they are.
        sidecar.duration = duration;
    });
    match replaced {
        Ok(new) => Told::Replaced(Box::new(new), entry.size),
        Err(error) => Told::Failed(swap_sentence(&error)),
    }
}

fn unreadable(what: &str) -> Told {
    tracing::warn!("re-encode: the new video read back wrong ({what}); the clip stays");
    Told::Failed(text!("recode.unread_back").into())
}

/// The plain reason the swap failed (UW-03), as the editor's cut words it.
fn swap_sentence(error: &io::Error) -> Kept {
    // ERROR_SHARING_VIOLATION and ERROR_LOCK_VIOLATION: a program holds the video without the
    // share to delete it.
    if matches!(error.raw_os_error(), Some(32 | 33)) {
        text!("recode.clip_open").into()
    } else if VideoChanged::is(error) {
        text!("recode.clip_changed").into()
    } else {
        disk_sentence(error)
    }
}

fn disk_sentence(error: &io::Error) -> Kept {
    if error.kind() == io::ErrorKind::StorageFull || matches!(error.raw_os_error(), Some(39 | 112))
    {
        text!("recode.full").into()
    } else {
        kept!("recode.not_replaced", error = error.to_string())
    }
}

/// The user's sentence for a worker's failure (UW-03).
fn sentence(reason: ExportFailure) -> Kept {
    let said = match reason {
        ExportFailure::FullChroma => {
            text!("recode.full_chroma")
        }
        ExportFailure::TenBit => text!("recode.ten_bit"),
        ExportFailure::Undecodable(_) => text!("recode.undecodable"),
        ExportFailure::NoEncoder => {
            text!("recode.no_encoder")
        }
        ExportFailure::NoCodec => text!("recode.no_codec"),
        ExportFailure::DiskFull => text!("recode.drive_full"),
        ExportFailure::Source => text!("recode.unread"),
        ExportFailure::Destination
        | ExportFailure::Cancelled
        | ExportFailure::TooLong
        | ExportFailure::Film(_)
        | ExportFailure::Other => text!("recode.failed"),
    };
    kept!("recode.stays", why = &Kept::from(said))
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
    use std::os::windows::fs::OpenOptionsExt as _;

    use bsp_media::test_support::{self, TempDir};
    use bsp_model::clip::{AudioTrackKind, Sidecar};
    use bsp_store::library::input::input_path;
    use bsp_store::{AppPaths, library as clips};

    use super::*;

    /// The library whose clips folder is `dir`.
    fn library(dir: &TempDir) -> Arc<Catalogue> {
        let clips = dir.join("clip.mp4").with_file_name("");
        Catalogue::of(&AppPaths::new(dir.join("config"), dir.join("local"), clips))
    }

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
        clips::write_new(&library(dir), &sidecar, &video).unwrap()
    }

    /// What the worker made, beside the clip under its temp name.
    fn made(entry: &ClipEntry, tracks: &[AudioTrackKind]) -> PathBuf {
        let temp = bsp_store::atomic::temp_path(&entry.video_path).unwrap();
        test_support::write_clip(&temp, tracks, None);
        temp
    }

    /// Steps 2 to 4 for the new video at `temp` of `bytes`.
    fn taken(dir: &TempDir, entry: &ClipEntry, (temp, bytes): (&Path, ByteSize)) -> Told {
        check(entry, (temp, bytes))
            .map_or_else(|told| told, |facts| swap(&library(dir), entry, (temp, facts)))
    }

    /// Regression: the clip's input track was copied beside the new video and put in with it. A
    /// program that died meanwhile left the user's keys in a hidden file nobody looked at again.
    #[test]
    fn a_smaller_video_takes_the_clips_place_and_the_input_track_stays_where_it_is() {
        let dir = TempDir::new("recode-swap");
        let kinds = [AudioTrackKind::Game, AudioTrackKind::Microphone];
        let entry = clip(&dir, &kinds);
        let temp = made(&entry, &kinds);
        let smaller = ByteSize::from_bytes(entry.size.as_bytes() - 1);
        // Others may read it, and nobody may rename it, write it or delete it.
        let video = entry.video_path.clone();
        let track = std::fs::OpenOptions::new().read(true).share_mode(1).open(input_path(&video));
        let Told::Replaced(new, before) = taken(&dir, &entry, (&temp, smaller)) else {
            panic!("replaced");
        };
        drop(track.unwrap());
        assert_eq!((new.id, &new.video_path, before), (entry.id, &entry.video_path, entry.size));
        let read = clips::read_entry(&entry.video_path).unwrap();
        let probe = bsp_media::probe(&entry.video_path).unwrap();
        assert_eq!(read.sidecar.video, probe.video.unwrap(), "the new video's facts");
        assert_eq!(read.sidecar.duration, probe.duration);
        assert_eq!(read.sidecar.trim, entry.sidecar.trim, "every frame keeps its time");
        assert_eq!(read.sidecar.audio, entry.sidecar.audio, "every sound track stays");
        assert_eq!(std::fs::read(input_path(&video)).unwrap(), b"input track");
        assert!(!read.sidecar.input_removed);
        let beside = std::fs::read_dir(dir.path()).unwrap().map(|own| own.unwrap().path());
        assert_eq!(beside.filter(|own| own.is_file()).count(), 3, "nothing left beside it");
    }

    /// The point of a re-encode is the space: a result as large as the clip is not taken.
    #[test]
    fn a_video_that_is_not_smaller_leaves_the_clip_as_it_was() {
        let dir = TempDir::new("recode-larger");
        let kinds = [AudioTrackKind::Game];
        let entry = clip(&dir, &kinds);
        let temp = made(&entry, &kinds);
        assert!(matches!(taken(&dir, &entry, (&temp, entry.size)), Told::NotSmaller));
        let read = clips::read_entry(&entry.video_path).unwrap();
        assert_eq!(read.sidecar, entry.sidecar, "the sidecar is as it was");
    }

    #[test]
    fn a_video_that_lost_a_sound_track_leaves_the_clip_as_it_was() {
        let dir = TempDir::new("recode-tracks");
        let entry = clip(&dir, &[AudioTrackKind::Game, AudioTrackKind::System]);
        let temp = made(&entry, &[AudioTrackKind::Game]);
        let smaller = ByteSize::from_bytes(1);
        assert!(matches!(taken(&dir, &entry, (&temp, smaller)), Told::Failed(_)));
        let read = clips::read_entry(&entry.video_path).unwrap();
        assert_eq!(read.sidecar, entry.sidecar);
        assert_eq!(read.size, entry.size, "the clip's own video");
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
        let Told::Failed(sentence) = taken(&dir, &entry, (&temp, smaller)) else {
            panic!("refused")
        };
        assert!(sentence.said().contains("changed while it was re-encoded"), "{sentence:?}");
        assert_eq!(std::fs::read(&entry.video_path).unwrap(), b"cut meanwhile");
    }
}

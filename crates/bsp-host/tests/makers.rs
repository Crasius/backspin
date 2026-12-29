//! Backspin's own add-ons that make something of clips, in a real host with the recorder's worker:
//! a drawn evening of three clips goes in, and what comes out is a file that is looked at.
//!
//! They need the graphics card and what cargo builds elsewhere, so they run when asked for, one
//! after another (`--test-threads=1`):
//!
//! ```text
//! cargo build -p bsp-recorder
//! cargo build --release -p sample-clips
//! cd addons; cargo build --release --target wasm32-wasip1 -p highlights -p best-of-day
//!     -p clean-microphone -p send-to-phone
//! ```
//!
//! What they made stays in `target/tmp/made`, to be watched.

#![expect(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod support;

use std::path::{Path, PathBuf};
use std::process::Command;

use backspin_contract::clip::ClipId;
use backspin_contract::link::{About, FromHost, ToHost, Who};
use backspin_contract::op::{Fault, Media, MediaOp, Op, Target};
use backspin_contract::package::{Package, Permission};
use backspin_contract::place::Place as Where;
use backspin_contract::{Blob, decode, encode};
use bsp_host::{Host, Librarian, Library, MediaWork, Pictures, Seams, StudioWork, Work};
use bsp_media::Mp4File;
use bsp_media::sound::SoundReader;
use bsp_model::clip::{AudioTrackKind, ClipKind, VideoCodec};
use bsp_store::AppPaths;
use bsp_store::library::{self, ClipEntry};
use bsp_store::packages::{Choice, Choices};
use bsp_wasm::Limits;
use serde_json::{Value, json};
use support::{App, Place};

/// The name the copy for a phone stays under.
const COPY: &str = "for-a-phone";
/// Eight in the evening of 28 December 2026.
const EVENING: i64 = 1_798_488_000_000;
/// The length of each clip and when somebody falls in it, in milliseconds.
const CLIPS: [(i64, &[i64]); 3] =
    [(10_000, &[3_500, 6_000]), (10_000, &[3_000, 4_600, 6_400]), (8_000, &[4_000])];

fn repository() -> PathBuf {
    PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../..")
}

/// The clips' videos, drawn once and kept for the next run.
#[expect(clippy::disallowed_methods, reason = "a test has nothing to do before they are there")]
fn videos() -> Vec<PathBuf> {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("evening");
    let videos: Vec<PathBuf> =
        (1..=CLIPS.len()).map(|number| folder.join(format!("{number}.mp4"))).collect();
    #[expect(clippy::cast_precision_loss, reason = "a few seconds")]
    let seconds = |millis: i64| millis as f64 / 1_000.0;
    let ask = |((length, falls), file): (&(i64, &[i64]), &PathBuf)| {
        let moments: Vec<f64> = falls.iter().map(|at| seconds(*at)).collect();
        json!({ "file": file, "game": "cs2", "seconds": seconds(*length), "seed": falls.len() + 6,
            "moments": moments })
    };
    let plan: Vec<Value> = CLIPS.iter().zip(&videos).map(ask).collect();
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("plan.json");
    std::fs::write(&file, serde_json::to_vec(&plan).unwrap()).unwrap();
    let mut draw = Command::new(repository().join("target/release/sample-clips.exe"));
    assert!(draw.arg(file).status().unwrap().success());
    videos
}

/// Puts the evening into the library of `place`.
fn play(place: &Place) {
    let folder = place.paths.clips_dir().join("cs2");
    std::fs::create_dir_all(&folder).unwrap();
    for ((number, (length, falls)), video) in (1_i64..).zip(CLIPS).zip(videos()) {
        let fall = |at: &i64| json!({ "kind": "kill", "at": at * 10_000, "source": "game_api", "confidence": 100 });
        let markers: Vec<Value> = falls.iter().map(fall).collect();
        let sound = |kind| json!({ "kind": kind, "sample_rate": 48_000, "channels": 2 });
        let sidecar = json!({
            "version": 8,
            "id": format!("{number:032x}"),
            "game": "cs2",
            "game_name": "Counter-Strike 2",
            "kind": "auto",
            "created": EVENING + number * 600_000,
            "duration": length * 10_000,
            "video": { "codec": "h264", "width": 1_280, "height": 720,
                "frame_rate": { "num": 60, "den": 1 }, "bitrate": 10_000_000 },
            "audio": [sound("game"), sound("microphone")],
            "markers": markers,
            "title": format!("Clip {number}"),
        });
        std::fs::copy(video, folder.join(format!("{number}.mp4"))).unwrap();
        let file = folder.join(format!("{number}.json"));
        std::fs::write(file, serde_json::to_vec(&sidecar).unwrap()).unwrap();
    }
}

/// The studio, of which each copy to share is kept: the add-on's own goes once it has no use for it.
struct Watched(StudioWork);

impl MediaWork for Watched {
    fn begin(&mut self, paths: AppPaths, library: Library, desk: Librarian, pictures: Pictures) {
        self.0.begin(paths, library, desk, pictures);
    }

    fn run(&self, op: MediaOp, work: &Work) -> Result<Blob, Fault> {
        let is_copy = matches!(op, MediaOp::Portable { .. });
        let made = self.0.run(op, work)?;
        if is_copy {
            let Ok(Media::Temp(name)) = decode(&made.0) else { panic!("{made:?}") };
            keep(&self.0.temp_file(work.addon(), &name).unwrap().0, COPY);
        }
        Ok(made)
    }

    fn temp_file(&self, addon: &str, name: &str) -> Option<(PathBuf, Vec<ClipId>)> {
        self.0.temp_file(addon, name)
    }

    fn forget(&self, addon: &str) {
        self.0.forget(addon);
    }
}

/// The add-on `id` in a host with the evening, just after its menu entry was picked for `clips`.
struct Picked {
    place: Place,
    _host: Host,
    app: App,
}

fn pick(id: &str, entry: &Where, clips: &[u128]) -> Picked {
    let place = Place::new(id);
    play(&place);
    let modules = repository().join("addons/target/wasm32-wasip1/release");
    let module = std::fs::read(modules.join(format!("{}.wasm", id.replace('-', "_")))).unwrap();
    let package: Package = place.package(id, &module, None);
    // Nothing of a test listens in the network at home.
    let choice = Choice { refused: vec![Permission::HomeNetwork], ..Choice::default() };
    let mut choices = Choices::default();
    choices.addons.insert(id.to_owned(), choice);
    choices.save(&place.paths).unwrap();
    let host = PathBuf::from(env!("CARGO_BIN_EXE_backspin-host"));
    let studio = StudioWork::new(host.with_file_name("backspin-recorder.exe"));
    let media = Box::new(Watched(studio));
    let host = place.host(Limits::default(), Seams { media, ..Seams::default() });
    let app = place.app(Who::App);
    app.start(id);
    let added = package.setup.contributions.iter().find(|own| own.place == *entry).unwrap();
    app.send(ToHost::Run {
        addon: id.to_owned(),
        contribution: added.id.clone(),
        about: About::Clips(clips.iter().copied().map(ClipId).collect()),
    });
    Picked { place, _host: host, app }
}

impl Picked {
    /// The clip the add-on says it made, once it says so; a copy of its video stays as `name`.
    fn made(&self, name: &str) -> ClipEntry {
        let made = self.app.until(|notice| match notice {
            FromHost::Ask { ask, op: Op::Tell { opens, .. }, .. } => {
                self.app.answer(ask, encode(&()));
                let Some(Target::Clip { clip, .. }) = opens else { panic!("{opens:?}") };
                Some(clip)
            }
            FromHost::Failed { text, .. } => panic!("{text}"),
            _ => None,
        });
        let found = library::scan(&self.place.paths).entries;
        let entry = found.into_iter().find(|entry| entry.id.as_u128() == made.0).unwrap();
        assert_eq!(entry.sidecar.kind, ClipKind::Export);
        keep(&entry.video_path, name);
        entry
    }
}

/// Where a video that was made stays.
fn kept(name: &str) -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("made").join(format!("{name}.mp4"))
}

fn keep(video: &Path, name: &str) {
    let to = kept(name);
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::copy(video, to).unwrap();
}

fn markers(entry: &ClipEntry) -> Vec<i64> {
    entry.sidecar.markers.iter().map(|marker| marker.at.as_millis()).collect()
}

/// `count` samples of a track from `from` on, both sides one after the other.
fn sound(video: &Path, kind: AudioTrackKind, from: u64, count: usize) -> Vec<f32> {
    let mut reader = SoundReader::open(video, kind).unwrap().unwrap();
    let mut samples = vec![0.0_f32; count];
    reader.read(from, &mut samples).unwrap();
    samples
}

fn loudness(samples: &[f32]) -> f32 {
    let squares: f32 = samples.iter().map(|sample| sample * sample).sum();
    #[expect(clippy::cast_precision_loss, reason = "a second of samples")]
    let count = samples.len() as f32;
    (squares / count).sqrt()
}

#[test]
#[ignore = "gpu: the export worker, and the modules of addons/ (module doc)"]
fn highlights_join_the_evening_behind_a_title() {
    let picked = pick("highlights", &Where::GroupMenu, &[1, 2, 3]);
    let film = picked.made("highlights");
    assert!(film.sidecar.title.as_deref().unwrap().starts_with("Highlights, "));
    // The title, then 0.5 to 8 s of the first clip, 0 to 8.4 s of the second, 1 to 6 s of the third.
    assert_eq!(film.sidecar.duration.as_millis(), 2_500 + 7_500 + 8_400 + 5_000);
    assert_eq!(markers(&film), [5_500, 8_000, 13_000, 14_600, 16_400, 21_400]);
    let tracks: Vec<_> = film.sidecar.audio.iter().map(|track| track.kind).collect();
    assert_eq!(tracks, [AudioTrackKind::Game, AudioTrackKind::Microphone]);
}

#[test]
#[ignore = "gpu: the export worker, and the modules of addons/ (module doc)"]
fn the_play_of_the_day_is_the_longest_run_behind_a_title() {
    let picked = pick("best-of-day", &Where::GroupMenu, &[1, 2, 3]);
    let play = picked.made("play-of-the-day");
    assert!(play.sidecar.title.as_deref().unwrap().starts_with("Play of the day, "));
    // Three seconds of title, and the whole second clip: 4 s before and after leave nothing out.
    assert_eq!(play.sidecar.duration.as_millis(), 3_000 + 10_000);
    assert_eq!(markers(&play), [6_000, 7_600, 9_400]);
}

#[test]
#[ignore = "gpu: the export worker, and the modules of addons/ (module doc)"]
fn a_cleaned_microphone_is_quiet_between_words_and_the_game_stays() {
    let picked = pick("clean-microphone", &Where::ClipMenu, &[1]);
    let copy = picked.made("clean-microphone");
    let before = videos().swap_remove(0);
    // The third second: the filter has heard the room, and nobody speaks before the first fall.
    let of = |video: &Path, kind| sound(video, kind, 2 * 48_000, 48_000);
    let microphone = AudioTrackKind::Microphone;
    let (noisy, clean) = (of(&before, microphone), of(&copy.video_path, microphone));
    let (noisy, clean) = (loudness(&noisy), loudness(&clean));
    assert!(clean < noisy / 3.0, "{noisy} to {clean}");
    // A decoder makes up noise of its own, so two readings differ by a breath.
    let (was, is) = (of(&before, AudioTrackKind::Game), of(&copy.video_path, AudioTrackKind::Game));
    let apart: Vec<f32> = was.iter().zip(&is).map(|(was, is)| was - is).collect();
    assert!(loudness(&apart) < 5e-3, "{}", loudness(&apart));
    assert_eq!(copy.sidecar.duration.as_millis(), CLIPS[0].0);
}

#[test]
#[ignore = "gpu: the export worker, and the modules of addons/ (module doc)"]
fn a_phone_gets_a_copy_it_can_play() {
    let copy = kept(COPY);
    let _none = std::fs::remove_file(&copy);
    let picked = pick("send-to-phone", &Where::ClipMenu, &[3]);
    // The copy is made before the add-on offers it, which it may not here.
    picked.app.until(|notice| matches!(notice, FromHost::Failed { .. }).then_some(()));
    let file = Mp4File::open(&copy).unwrap();
    assert_eq!(file.tracks().len(), 2, "a picture and one track of sound");
    let config = &file.tracks()[0].spec.as_video().unwrap().config;
    assert_eq!((config.codec(), file.samples(0).len()), (VideoCodec::H264, 480));
}

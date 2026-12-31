//! What the studio makes of an operation, with a stand-in for the export worker: the job it gets,
//! what it says back, and what lies in the library and in the folders afterwards.

#![expect(clippy::unwrap_used, clippy::unwrap_in_result, reason = "a test fails by panicking")]

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

use backspin_contract::Blob;
use backspin_contract::clip::{ClipId, Span, secs};
use backspin_contract::limits;
use backspin_contract::op::{
    Compose, Cover, Fault, FaultKind, Media, MediaOp, Part, Samples, Track,
};
use backspin_contract::view::{Kind, Node, Picture, TextStyle};
use bsp_ipc::test_support::{self, Side};
use bsp_ipc::{Asked, ExportFailure, ExportNotice, MediaNotice, ToWorker, Worker};
use bsp_media::sound::SoundReader;
use bsp_media::test_support::{TempDir, write_clip};
use bsp_model::clip::{AudioTrackKind, ClipKind, InputOverlay, Sidecar};
use bsp_model::media_job::{MediaJob, MediaMade, PlacedPart};
use bsp_model::time::{ManualClock, TimeSpan};
use bsp_model::units::ByteSize;
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::picture::{self, Stamp};
use bsp_store::library::{ClipEntry, ClipName, read_entry, write_new};
use bsp_studio::worker::Program;
use bsp_studio::{Cancel, Library, Made, Studio, Work};

const ADDON: &str = "matches";
const NOTHING: [&str; 0] = [];

/// Clips and pictures in a folder.
struct Folder {
    dir: PathBuf,
    clips: HashMap<ClipId, ClipEntry>,
    added: Mutex<Vec<ClipEntry>>,
    pictures: Mutex<HashMap<String, Vec<u8>>>,
}

impl Library for Folder {
    fn catalogue(&self) -> Arc<Catalogue> {
        let own = |name| self.dir.join(name);
        Catalogue::of(&AppPaths::new(own("config"), own("local"), self.dir.clone()))
    }

    fn clip(&self, clip: ClipId) -> Result<ClipEntry, Fault> {
        let missing = || Fault { kind: FaultKind::Missing, text: "no such clip".to_owned() };
        self.clips.get(&clip).cloned().ok_or_else(missing)
    }

    fn place(&self, sidecar: &Sidecar) -> io::Result<ClipName> {
        ClipName::take(&self.dir, sidecar.title.as_deref().unwrap_or("new"))
    }

    fn added(&self, entry: ClipEntry) {
        self.added.lock().unwrap().push(entry);
    }

    fn picture(&self, addon: &str, picture: &Picture) -> Option<Vec<u8>> {
        let Picture::Kept(name) = picture else { return None };
        assert_eq!(addon, ADDON);
        self.pictures.lock().unwrap().get(name).cloned()
    }

    fn keep_picture(&self, _addon: &str, name: &str, picture: Vec<u8>) -> Result<(), Fault> {
        self.pictures.lock().unwrap().insert(name.to_owned(), picture);
        Ok(())
    }
}

/// The clip `id`: three seconds with two sound tracks and kills at one and at two seconds.
fn clip(dir: &Path, id: u128, facets: &str) -> ClipEntry {
    let video = dir.join(format!("clip {id}.mp4"));
    write_clip(&video, &[AudioTrackKind::Game, AudioTrackKind::Microphone], None);
    let kill =
        |at: i64| format!(r#"{{"kind":"kill","at":{at},"source":"game_api","confidence":100}}"#);
    let text = format!(
        r#"{{"version":7,"id":"{id:032x}","game":"cs2","game_name":"Counter-Strike 2",
        "kind":"auto","created":1,"began":5,"duration":30000000,"title":"Its own","favourite":true,
        "tags":["best"],"facets":[{facets}],
        "video":{{"codec":"av1","width":320,"height":180,"frame_rate":{{"num":30,"den":1}},
        "bitrate":1000000}},"markers":[{},{}]}}"#,
        kill(10_000_000),
        kill(20_000_000),
    );
    let clips = video.with_file_name("");
    let paths = AppPaths::new(clips.join("config"), clips.join("local"), clips);
    write_new(&Catalogue::of(&paths), &serde_json::from_str(&text).unwrap(), &video).unwrap()
}

/// `clip` with a picture over it.
fn with_film(mut clip: ClipEntry) -> ClipEntry {
    let films = r#"{"all":[{"id":"0000000a","of":"beside/picture","title":"Logo","on":true,
        "place":{"x":8600,"y":1700,"height":2200},"size":[512,256],"source":{"picture":{}}}]}"#;
    let films = serde_json::from_str(films).unwrap();
    clip.sidecar.overlay = Some(InputOverlay { films, ..InputOverlay::default() });
    fs::write(&clip.sidecar_path, serde_json::to_vec(&clip.sidecar).unwrap()).unwrap();
    fs::write(clip.video_path.with_extension("film-0000000a"), "logo").unwrap();
    clip
}

type Act = dyn Fn() -> io::Result<Worker> + Send + Sync;

/// The stand-in: starts the worker the test says.
struct Stand(Box<Act>);

impl Program for Stand {
    fn start(&self, _: Option<&ClipName>) -> io::Result<Worker> {
        (self.0)()
    }
}

/// Workers that do what `does` says with the job.
fn acting(does: impl Fn(Asked, &mut Side) + Send + Sync + 'static) -> Box<Act> {
    let does = Arc::new(does);
    Box::new(move || {
        let does = Arc::clone(&does);
        test_support::worker(move |mut side| {
            let job = side.job();
            does(job, &mut side);
        })
    })
}

fn studio(dir: &TempDir, clips: &[ClipEntry], act: Box<Act>) -> (Arc<Studio>, Arc<Folder>) {
    let known = clips.iter().map(|clip| (ClipId(clip.id.as_u128()), clip.clone())).collect();
    let library = Arc::new(Folder {
        dir: dir.path().to_path_buf(),
        clips: known,
        added: Mutex::default(),
        pictures: Mutex::default(),
    });
    let own = Arc::clone(&library);
    let clock = Arc::new(ManualClock::default());
    let studio = Studio::new(own, Box::new(Stand(act)), clock, dir.join("on its way"));
    (Arc::new(studio.unwrap()), library)
}

fn run(studio: &Studio, op: MediaOp, cancel: &Cancel) -> Result<Made, Fault> {
    studio.run(op, Work { addon: ADDON, cancel, told: &|_| {} })
}

fn files(dir: &Path) -> Vec<String> {
    let names = fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name());
    let mut names: Vec<String> = names.map(|name| name.into_string().unwrap()).collect();
    names.sort();
    names
}

fn part(clip: &ClipEntry, from: i64, to: i64) -> Part {
    Part { clip: ClipId(clip.id.as_u128()), from: Span(from), to: Span(to) }
}

fn hns(millis: i64) -> TimeSpan {
    TimeSpan::from_millis(millis)
}

#[test]
#[expect(clippy::too_many_lines, reason = "one video from the job to the library")]
fn a_video_from_parts_is_a_clip_with_its_moments_its_cover_and_nothing_left_beside_it() {
    let dir = TempDir::new("studio-compose");
    let (map, a, b) = (
        r#"{"kind":"map","value":"Ancient"}"#,
        r#"{"kind":"map","value":"Ancient"},{"kind":"result","value":"won"}"#,
        "",
    );
    let clips =
        [with_film(clip(dir.path(), 1, a)), clip(dir.path(), 2, map), clip(dir.path(), 3, b)];
    let jobs: Arc<Mutex<Vec<MediaJob>>> = Arc::default();
    let seen = Arc::clone(&jobs);
    let video = clips[0].sidecar.video;
    let act = move |job, side: &mut Side| {
        let Asked::Media(job) = job else { panic!("{job:?}") };
        let MediaJob::Compose(compose) = &job else { panic!("{job:?}") };
        fs::write(&compose.destination, "a video").unwrap();
        // Two seconds of cover, then the parts, each a frame shorter than asked at its start.
        let made = MediaMade {
            duration: hns(4_500),
            bytes: ByteSize::from_bytes(7),
            video,
            tracks: vec![AudioTrackKind::Game],
            parts: vec![
                Some(PlacedPart { at: hns(2_000), from: hns(500), to: hns(1_500) }),
                None,
                Some(PlacedPart { at: hns(3_000), from: hns(1_500), to: hns(3_000) }),
            ],
        };
        seen.lock().unwrap().push(job);
        side.tell(&MediaNotice::Progress(250));
        side.tell(&MediaNotice::Made(made));
    };
    let (studio, library) = studio(&dir, &clips, acting(act));
    let title = Kind::text("Best of today", TextStyle::Title);
    let view = Box::new(Node::from(title));
    let draw = MediaOp::Draw { name: "cover".to_owned(), view, size: [1_280, 720] };
    assert_eq!(run(&studio, draw, &Cancel::default()), Ok(Made::Nothing));
    let view = Box::new(Node { children: vec![Node::default(); limits::NODES], ..Node::default() });
    let large = MediaOp::Draw { name: "large".to_owned(), view, size: [1_280, 720] };
    let refused = run(&studio, large, &Cancel::default()).unwrap_err();
    assert!(refused.text.contains("too large"), "{refused}");

    let compose = Compose {
        title: " Highlights ".to_owned(),
        game: "cs2".to_owned(),
        parts: vec![
            part(&clips[0], 500, 1_500),
            part(&clips[1], 9_000, 9_500),
            part(&clips[1], 1_500, 3_000),
        ],
        cover: Some(Cover {
            picture: Picture::Kept("cover".to_owned()),
            length: secs(2),
            is_clip_picture: true,
        }),
        tracks: Some(vec![Track::Game]),
        fade_out: Span(500),
    };
    let heard = Mutex::new(Vec::new());
    let told = |part: f32| heard.lock().unwrap().push(part);
    let cancel = Cancel::default();
    let work = Work { addon: ADDON, cancel: &cancel, told: &told };
    let Made::Clip(id) = studio.run(MediaOp::Compose(compose.clone()), work).unwrap() else {
        panic!("no clip")
    };
    assert_eq!(heard.into_inner().unwrap(), [0.25]);

    let jobs = std::mem::take(&mut *jobs.lock().unwrap());
    let [MediaJob::Compose(job)] = jobs.as_slice() else { panic!("{jobs:?}") };
    assert_eq!((job.parts[2].from, job.parts[2].to), (hns(1_500), hns(3_000)));
    assert_eq!(job.parts[2].video, clips[1].video_path);
    assert_eq!((&job.tracks, job.fade_out), (&Some(vec![AudioTrackKind::Game]), hns(500)));
    let cover = job.cover.as_ref().unwrap();
    assert_eq!(cover.length, hns(2_000));
    assert!(!cover.picture.exists(), "the cover's file went with the job");

    let added = library.added.lock().unwrap().clone();
    let entry = read_entry(&dir.join("Highlights.mp4")).unwrap();
    assert_eq!(added, std::slice::from_ref(&entry));
    let sidecar = &entry.sidecar;
    assert_eq!(id, ClipId(entry.id.as_u128()));
    assert_eq!((sidecar.kind, sidecar.duration), (ClipKind::Export, hns(4_500)));
    assert_eq!(sidecar.title.as_deref(), Some("Highlights"));
    assert_eq!((sidecar.favourite, sidecar.tags.len(), sidecar.audio.len()), (false, 0, 1));
    assert_eq!((sidecar.source_clip, sidecar.began), (Some(clips[0].id), None), "at no one time");
    assert!(sidecar.films().is_empty(), "each lies over the clip it was laid over");
    let moments: Vec<_> =
        sidecar.markers.iter().map(|marker| (marker.kind.as_str(), marker.at)).collect();
    assert_eq!(moments, [("kill", hns(2_500)), ("kill", hns(3_500))]);
    assert!(sidecar.kinds.iter().any(|kind| kind.id == "kill"));
    let facets: Vec<_> = sidecar.facets.iter().map(|facet| facet.value.as_str()).collect();
    assert_eq!(facets, ["Ancient"], "what both clips say");
    let shown = picture::read_stored(&entry.video_path, Stamp::of(&entry)).unwrap();
    assert_eq!(picture::decode(&shown, 5_000).unwrap().width, picture::PICTURE_WIDTH);
    assert_eq!(files(&dir.join("on its way").join(ADDON)), NOTHING);

    // The same name again cannot become a clip; what is there stays as it is.
    let mut other = compose;
    other.parts = vec![part(&clips[2], 0, 100), Part::default()];
    let missing = run(&studio, MediaOp::Compose(other), &Cancel::default()).unwrap_err();
    assert_eq!(missing.kind, FaultKind::Missing);
}

#[test]
fn a_cancel_ends_the_video_and_leaves_nothing() {
    let dir = TempDir::new("studio-cancel");
    let clips = [clip(dir.path(), 1, "")];
    let before = files(dir.path());
    let (started, starts) = channel();
    let (word, words) = channel();
    // It says nothing until it is cancelled.
    let act = move |_, side: &mut Side| {
        started.send(()).unwrap();
        word.send(side.hear()).unwrap();
        let reason = ExportFailure::Cancelled;
        side.tell(&MediaNotice::Failed { reason, detail: String::new() });
    };
    let (studio, _) = studio(&dir, &clips, acting(act));
    let parts = vec![part(&clips[0], 0, 1_000)];
    let compose = MediaOp::Compose(Compose { parts, ..Compose::default() });
    let cancel = Cancel::default();
    std::thread::scope(|scope| {
        let running = scope.spawn(|| run(&studio, compose.clone(), &cancel));
        starts.recv().unwrap();
        cancel.cancel();
        assert_eq!(words.recv().unwrap(), Some(ToWorker::Cancel));
        assert!(running.join().unwrap().is_err());
    });
    assert!(run(&studio, compose, &cancel).is_err());
    assert!(starts.try_recv().is_err(), "what is cancelled before it begins starts no worker");
    studio.forget(ADDON);
    let mut after = files(dir.path());
    after.retain(|name| name != "on its way");
    assert_eq!(after, before);
    assert_eq!(files(&dir.join("on its way")), NOTHING);
}

#[test]
fn a_copy_gets_the_sound_an_addon_wrote_and_keeps_its_own_where_it_wrote_none() {
    let dir = TempDir::new("studio-sound");
    let clips = [with_film(clip(dir.path(), 1, ""))];
    let id = ClipId(1);
    let video = clips[0].sidecar.video;
    let sounds: Arc<Mutex<Vec<Vec<f32>>>> = Arc::default();
    let seen = Arc::clone(&sounds);
    let act = move |job, side: &mut Side| {
        let Asked::Media(MediaJob::Resound(job)) = job else { panic!("{job:?}") };
        assert_eq!(job.track, AudioTrackKind::Microphone);
        let sound = fs::read(&job.sound).unwrap();
        let sound = sound.as_chunks::<4>().0.iter().map(|sample| f32::from_le_bytes(*sample));
        seen.lock().unwrap().push(sound.collect());
        fs::copy(&job.source, &job.destination).unwrap();
        let made = MediaMade {
            duration: hns(3_000),
            bytes: ByteSize::from_bytes(fs::metadata(&job.destination).unwrap().len()),
            video,
            tracks: vec![AudioTrackKind::Game, AudioTrackKind::Microphone],
            parts: Vec::new(),
        };
        side.tell(&MediaNotice::Made(made));
    };
    let (studio, _) = studio(&dir, &clips, acting(act));
    let cancel = Cancel::default();
    let track = Track::Microphone;
    let read = |from, count| {
        let op = MediaOp::ReadSound { clip: id, track, from, count };
        let Made::Samples(samples) = run(&studio, op, &cancel).unwrap() else { panic!("none") };
        samples
    };
    let copy = || MediaOp::CopyWithSound { clip: id, track, title: "Clean".to_owned() };
    assert!(run(&studio, copy(), &cancel).is_err(), "nothing was written");
    assert_eq!(read(0, 1_000).total, 144_000);
    assert_eq!(read(143_900, 1_000).data.0.len(), 400, "to the end and no further");
    let none = MediaOp::ReadSound { clip: id, track: Track::Others, from: 0, count: 5 };
    assert_eq!(run(&studio, none, &cancel), Ok(Made::Samples(Samples::default())));

    let quiet = |from: u64, count: usize, level: f32| {
        let data = Blob(level.to_le_bytes().repeat(count));
        let samples = Samples { data, total: 144_000 };
        run(&studio, MediaOp::WriteSound { clip: id, track, from, samples }, &cancel).unwrap();
    };
    // Out of order, over each other, and past the end.
    quiet(90_000, 100_000, 0.25);
    quiet(10_000, 20_000, 0.5);
    quiet(20_000, 20_000, 0.75);
    let Ok(Made::Clip(made)) = run(&studio, copy(), &cancel) else { panic!("no copy") };
    let sound = sounds.lock().unwrap().remove(0);
    let mut own = vec![0.0; 144_000];
    let mut reader =
        SoundReader::open(&clips[0].video_path, AudioTrackKind::Microphone).unwrap().unwrap();
    reader.read(0, &mut own).unwrap();
    own[10_000..20_000].fill(0.5);
    own[20_000..40_000].fill(0.75);
    own[90_000..].fill(0.25);
    assert_eq!(sound.len(), own.len());
    let off = sound.iter().zip(&own).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(off < 1e-4, "{off}");

    let entry = read_entry(&dir.join("Clean.mp4")).unwrap();
    assert_eq!(ClipId(entry.id.as_u128()), made);
    assert_eq!(entry.sidecar.markers, clips[0].sidecar.markers);
    assert_eq!(entry.sidecar.began, clips[0].sidecar.began);
    assert_eq!(entry.sidecar.films(), clips[0].sidecar.films());
    assert_eq!(fs::read(dir.join("Clean.film-0000000a")).unwrap(), b"logo");
    assert_eq!((entry.sidecar.tags.len(), entry.sidecar.favourite), (1, false));
    assert_eq!(files(&dir.join("on its way").join(ADDON)), NOTHING);
}

/// Regression: the worker opens a video by its name. A clip that got another name before that, while
/// a third one took the old name, was made of that one's video with its own details and input.
#[test]
fn what_was_made_while_another_clip_took_the_name_is_no_clip() {
    let dir = TempDir::new("studio-name-taken");
    let clips = [clip(dir.path(), 1, "")];
    let (own, sidecar) = (clips[0].video_path.clone(), clips[0].sidecar_path.clone());
    let video = clips[0].sidecar.video;
    let swap = move || {
        let away = own.with_file_name("away.mp4");
        fs::rename(&own, &away).unwrap();
        fs::rename(&sidecar, away.with_extension("json")).unwrap();
        fs::write(&own, "another video").unwrap();
        let other = fs::read_to_string(away.with_extension("json")).unwrap();
        let other = other.replace(&format!("{:032x}", 1), &format!("{:032x}", 9));
        fs::write(&sidecar, other).unwrap();
    };
    let swap = Mutex::new(Some(swap));
    let act = move |job, side: &mut Side| {
        // The second time the name is another clip's already.
        if let Some(swap) = swap.lock().unwrap().take() {
            swap();
        }
        match job {
            Asked::Export(job) => {
                fs::write(&job.destination, "small").unwrap();
                let (duration, elapsed) = (hns(3_000), hns(10));
                let bytes = ByteSize::from_bytes(5);
                side.tell(&ExportNotice::Done { frames: 90, duration, elapsed, bytes, passes: 1 });
            }
            Asked::Media(MediaJob::Compose(job)) => {
                fs::write(&job.destination, "a video").unwrap();
                side.tell(&MediaNotice::Made(MediaMade {
                    duration: hns(1_000),
                    bytes: ByteSize::from_bytes(7),
                    video,
                    tracks: Vec::new(),
                    parts: vec![Some(PlacedPart { at: hns(0), from: hns(0), to: hns(1_000) })],
                }));
            }
            other @ Asked::Media(_) => panic!("{other:?}"),
        }
    };
    let (studio, library) = studio(&dir, &clips, acting(act));
    let compose = Compose {
        title: "Highlights".to_owned(),
        parts: vec![part(&clips[0], 0, 1_000)],
        ..Compose::default()
    };
    let portable = MediaOp::Portable { clip: ClipId(1), max_height: 1_080, max_bytes: None };
    for op in [MediaOp::Compose(compose), portable] {
        let failed = run(&studio, op, &Cancel::default()).unwrap_err();
        assert!(failed.text.contains("another name"), "{failed}");
    }
    assert!(library.added.lock().unwrap().is_empty());
    let left = files(dir.path());
    // `local` is the catalogue's.
    let clips = ["away.json", "away.mp4", "clip 1.json", "clip 1.mp4"];
    assert_eq!(left, [&clips[..], &["local", "on its way"]].concat());
    assert_eq!(files(&dir.join("on its way").join(ADDON)), NOTHING);
}

#[test]
fn a_copy_to_share_is_a_file_of_the_addon_until_it_ends() {
    let dir = TempDir::new("studio-portable");
    let clips = [clip(dir.path(), 1, "")];
    let act = |job, side: &mut Side| {
        let Asked::Export(job) = job else { panic!("{job:?}") };
        fs::write(&job.destination, "small").unwrap();
        let failed = |reason| ExportNotice::Failed { reason, detail: "ten minutes".to_owned() };
        let is_long = matches!(
            job.video,
            bsp_ipc::protocol::export::VideoAsk::Preset {
                limit: bsp_model::settings::Limit::Size(_),
                ..
            }
        );
        if is_long {
            fs::remove_file(&job.destination).unwrap();
            return side.tell(&failed(ExportFailure::TooLong));
        }
        let done = ExportNotice::Done {
            frames: 90,
            duration: hns(3_000),
            elapsed: hns(10),
            bytes: ByteSize::from_bytes(5),
            passes: 1,
        };
        side.tell(&done);
    };
    let (studio, _) = studio(&dir, &clips, acting(act));
    let portable = |max_bytes| MediaOp::Portable { clip: ClipId(1), max_height: 1_080, max_bytes };
    let made = run(&studio, portable(None), &Cancel::default()).unwrap();
    let Made::File(Media::Temp(name)) = made else { panic!("{made:?}") };
    let (file, of) = studio.temp(ADDON, &name).unwrap();
    assert_eq!(of, ClipId(1));
    assert_eq!(fs::read_to_string(&file).unwrap(), "small");
    assert!(studio.temp("another", &name).is_none());
    assert!(studio.temp(ADDON, "../../clip 1.mp4").is_none());
    let long = run(&studio, portable(Some(10)), &Cancel::default()).unwrap_err();
    assert!(long.text.contains("too long") && long.text.contains("ten minutes"), "{long}");

    let give_back = MediaOp::GiveBack { name };
    assert_eq!(run(&studio, give_back, &Cancel::default()), Ok(Made::Nothing));
    assert!(!file.exists());

    let Ok(Made::File(Media::Temp(name))) = run(&studio, portable(None), &Cancel::default()) else {
        panic!("no copy")
    };
    let (file, _) = studio.temp(ADDON, &name).unwrap();
    // It is as large as all of them may be: no other copy, and no track of sound either.
    fs::File::options().write(true).open(&file).unwrap().set_len(2 << 30).unwrap();
    let (clip, track) = (ClipId(1), Track::Microphone);
    let samples = Samples { data: Blob(vec![0; 4]), total: 1 };
    let sound = MediaOp::WriteSound { clip, track, from: 0, samples };
    for more in [portable(Some(1)), sound] {
        assert_eq!(run(&studio, more, &Cancel::default()).unwrap_err().kind, FaultKind::Full);
    }
    studio.forget(ADDON);
    assert!(!file.exists());
}

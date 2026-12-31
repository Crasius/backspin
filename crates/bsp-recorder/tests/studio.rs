//! What add-ons make from clips, whole: the host's studio, this crate's own program as its export
//! worker, the graphics card, and files a library reads.

#![expect(clippy::unwrap_used, clippy::unwrap_in_result, reason = "a test fails by panicking")]

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use backspin_contract::Blob;
use backspin_contract::clip::{ClipId, Span, secs};
use backspin_contract::op::{
    Compose, Cover, Fault, FaultKind, Media, MediaOp, Part, Samples, Track,
};
use backspin_contract::view::{Kind, Node, Picture, TextStyle};
use bsp_media::Mp4File;
use bsp_media::sound::SoundReader;
use bsp_media::test_support::{TempDir, write_clip, write_nal_clip};
use bsp_model::clip::{AudioTrackKind, ClipKind, Sidecar, VideoCodec};
use bsp_model::time::{ManualClock, TimeSpan};
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::picture::{self, Stamp};
use bsp_store::library::{ClipEntry, ClipName, read_entry, write_new};
use bsp_studio::worker::Recorder;
use bsp_studio::{Cancel, Library, Made, Studio, Work};

struct Folder {
    dir: PathBuf,
    clips: HashMap<ClipId, ClipEntry>,
    kept: Mutex<HashMap<String, Vec<u8>>>,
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

    fn added(&self, _entry: ClipEntry) {}

    fn picture(&self, _addon: &str, picture: &Picture) -> Option<Vec<u8>> {
        let Picture::Kept(name) = picture else { return None };
        self.kept.lock().unwrap().get(name).cloned()
    }

    fn keep_picture(&self, _addon: &str, name: &str, picture: Vec<u8>) -> Result<(), Fault> {
        self.kept.lock().unwrap().insert(name.to_owned(), picture);
        Ok(())
    }
}

/// A clip of `codec`, three seconds at thirty frames.
fn clip(dir: &TempDir, id: u128, codec: VideoCodec) -> ClipEntry {
    let video = dir.join(&format!("clip {id}.mp4"));
    let kinds = [AudioTrackKind::Game, AudioTrackKind::Microphone];
    if codec == VideoCodec::Av1 {
        write_clip(&video, &kinds, None);
    } else {
        write_nal_clip(&video, codec);
    }
    let text = format!(
        r#"{{"version":7,"id":"{id:032x}","game":"cs2","game_name":"Counter-Strike 2",
        "kind":"auto","created":1,"duration":30000000,
        "video":{{"codec":"av1","width":320,"height":180,"frame_rate":{{"num":30,"den":1}},
        "bitrate":1000000}},"markers":[{{"kind":"kill","at":10000000,"source":"game_api",
        "confidence":100}}]}}"#
    );
    let clips = video.with_file_name("");
    let paths = AppPaths::new(clips.join("config"), clips.join("local"), clips);
    write_new(&Catalogue::of(&paths), &serde_json::from_str(&text).unwrap(), &video).unwrap()
}

fn run(studio: &Studio, op: MediaOp) -> Made {
    let told = Mutex::new(vec![0.0]);
    let tell = |part| told.lock().unwrap().push(part);
    let made = studio.run(op, Work { addon: "test", cancel: &Cancel::default(), told: &tell });
    let told = told.into_inner().unwrap();
    assert!(told.is_sorted() && told.iter().all(|part| (0.0..=1.0).contains(part)), "{told:?}");
    made.unwrap()
}

#[test]
#[ignore = "gpu: the export worker's hardware encoder and decoder"]
fn an_addon_gets_a_video_a_copy_and_other_sound_from_the_real_worker() {
    let dir = TempDir::new("studio-whole");
    let clips = [clip(&dir, 1, VideoCodec::Av1), clip(&dir, 2, VideoCodec::H264)];
    let known = clips.iter().map(|clip| (ClipId(clip.id.as_u128()), clip.clone())).collect();
    let folder = dir.path().to_path_buf();
    let library = Arc::new(Folder { dir: folder, clips: known, kept: Mutex::default() });
    let recorder = Recorder(PathBuf::from(env!("CARGO_BIN_EXE_backspin-recorder")));
    let own = dir.join("on its way");
    let studio = Studio::new(
        Arc::<Folder>::clone(&library),
        Box::new(recorder),
        Arc::new(ManualClock::default()),
        own,
    )
    .unwrap();

    let words = Kind::text("Best of today", TextStyle::Display);
    let moment = Kind::Picture(Picture::ClipAt { clip: ClipId(1), at: secs(1) });
    let children = vec![moment.into(), words.into()];
    let view = Box::new(Node { children, ..Node::from(Kind::Stack) });
    run(&studio, MediaOp::Draw { name: "cover".to_owned(), view, size: [1_280, 720] });
    let cover = picture::decode(&library.kept.lock().unwrap()["cover"], 1_280).unwrap();
    let lit = cover.pixels.as_chunks::<4>().0.iter().filter(|pixel| pixel[..3] != [14; 3]);
    assert!(lit.count() > 1_280 * 600, "the clip's frame fills it");
    let part = |id, from, to| Part { clip: ClipId(id), from: Span(from), to: Span(to) };
    let compose = Compose {
        title: "Best of today".to_owned(),
        parts: vec![part(1, 500, 2_500), part(2, 0, 1_000)],
        cover: Some(Cover {
            picture: Picture::Kept("cover".to_owned()),
            length: secs(1),
            is_clip_picture: true,
        }),
        fade_out: Span(300),
        ..Compose::default()
    };
    let Made::Clip(id) = run(&studio, MediaOp::Compose(compose)) else { panic!("no clip") };
    let entry = read_entry(&dir.join("Best of today.mp4")).unwrap();
    assert_eq!((ClipId(entry.id.as_u128()), entry.sidecar.kind), (id, ClipKind::Export));
    assert_eq!(entry.sidecar.duration, TimeSpan::from_secs(4));
    let at: Vec<_> = entry.sidecar.markers.iter().map(|marker| marker.at.as_millis()).collect();
    assert_eq!(at, [1_500], "a second of cover, and the clip from its half second on");
    let file = Mp4File::open(&entry.video_path).unwrap();
    assert_eq!(file.samples(0).len(), 120);
    assert!(picture::read_stored(&entry.video_path, Stamp::of(&entry)).is_some());

    let small = MediaOp::Portable { clip: ClipId(1), max_height: 720, max_bytes: Some(400_000) };
    let Made::File(Media::Temp(name)) = run(&studio, small) else { panic!("no copy") };
    let (copy, of) = studio.temp("test", &name).unwrap();
    assert_eq!(of, ClipId(1), "a copy names its clip");
    assert!(copy.metadata().unwrap().len() <= 400_000);
    let file = Mp4File::open(&copy).unwrap();
    assert_eq!(file.tracks().len(), 2, "a picture and one track of sound");
    let config = &file.tracks()[0].spec.as_video().unwrap().config;
    assert_eq!(config.codec(), VideoCodec::H264);

    let track = Track::Microphone;
    let samples = Samples { data: Blob(vec![0; 144_000 * 4]), total: 144_000 };
    run(&studio, MediaOp::WriteSound { clip: ClipId(1), track, from: 0, samples });
    let quiet = MediaOp::CopyWithSound { clip: ClipId(1), track, title: "Quiet".to_owned() };
    assert!(matches!(run(&studio, quiet), Made::Clip(_)));
    let loudest = |kind| {
        let mut reader = SoundReader::open(&dir.join("Quiet.mp4"), kind).unwrap().unwrap();
        let mut sound = vec![0.0f32; 144_000];
        reader.read(0, &mut sound).unwrap();
        sound.iter().fold(0.0, |most: f32, sample| most.max(sample.abs()))
    };
    assert!(loudest(AudioTrackKind::Microphone) < 0.001);
    assert!(loudest(AudioTrackKind::Game) > 0.05);
}

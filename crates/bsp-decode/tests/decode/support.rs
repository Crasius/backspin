//! The fixture clips as the player reads them: written to a file by bsp-media and read back sample
//! by sample, so every test sends what the player sends.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use bsp_decode::HostPicture;
use bsp_decode::test_support::Fixture;
use bsp_media::test_support::{TempDir, write_clip, write_full_chroma_clip, write_nal_clip};
use bsp_media::{Mp4File, VideoConfig};
use bsp_model::clip::VideoCodec;
use md5::{Digest, Md5};

pub const FIXTURES: [Fixture; 4] = [Fixture::Av1, Fixture::Hevc, Fixture::H264, Fixture::Hevc444];

/// A fixture clip on disk and its video track read back.
pub struct Clip {
    pub path: PathBuf,
    pub config: VideoConfig,
    pub samples: Vec<Vec<u8>>,
    /// Each keyframe's sample alone, for a decoder that starts there; empty for other frames.
    pub starts: Vec<Vec<u8>>,
    pub keyframes: Vec<bool>,
    /// The folder of a clip that a test wrote.
    _dir: Option<TempDir>,
}

impl Clip {
    pub fn of(fixture: Fixture) -> Self {
        // Tests run in parallel: each clip gets a folder of its own.
        static CLIPS: AtomicUsize = AtomicUsize::new(0);
        let n = CLIPS.fetch_add(1, Ordering::Relaxed);
        let dir = TempDir::new(&format!("decode-{fixture:?}-{n}"));
        let path = dir.join("clip.mp4");
        write(fixture, &path);
        Self { _dir: Some(dir), ..Self::read(path) }
    }

    /// The clip at `path`.
    pub fn read(path: PathBuf) -> Self {
        let file = Mp4File::open(&path).unwrap();
        let track = file.video_track().unwrap();
        let config = file.track(track).unwrap().spec.as_video().unwrap().config.clone();
        let infos = file.samples(track);
        let (mut samples, mut starts) = (Vec::new(), Vec::new());
        for (index, info) in infos.iter().enumerate() {
            let (mut sample, mut start) = (Vec::new(), Vec::new());
            file.read_sample(track, index, &mut sample).unwrap();
            if info.keyframe {
                file.read_start(track, index, &mut start).unwrap();
            }
            samples.push(sample);
            starts.push(start);
        }
        let keyframes = infos.iter().map(|info| info.keyframe).collect();
        Self { path, config, samples, starts, keyframes, _dir: None }
    }

    /// The `index`th sample, as the player hands it to the decoder (it may be rewritten).
    pub fn sample(&self, index: usize) -> Vec<u8> {
        self.samples[index].clone()
    }
}

fn write(fixture: Fixture, path: &Path) {
    match fixture {
        Fixture::Av1 => drop(write_clip(path, &[], None)),
        Fixture::Hevc => drop(write_nal_clip(path, VideoCodec::Hevc)),
        Fixture::H264 => drop(write_nal_clip(path, VideoCodec::H264)),
        Fixture::Hevc444 => drop(write_full_chroma_clip(path)),
    }
}

/// The MD5 of a picture's planes in lower-case hex, as `ffmpeg -f framemd5` lists it.
pub fn md5_of(picture: &HostPicture) -> String {
    Md5::digest(&picture.data).iter().fold(String::new(), |mut hex, byte| {
        write!(hex, "{byte:02x}").unwrap();
        hex
    })
}

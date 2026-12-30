//! The real-MP4 fixtures for the tests of bsp-media and the crates above it (rule `testing`,
//! test-support): the committed streams of `tests/fixtures/` (`tests/fixtures/README.md`), split
//! into the samples the writers take, and written as clips and fragmented recordings in temp
//! folders. Only tests turn the `test-support` feature on; the shipped build never has it.
//!
//! The streams are a raw AV1 OBU stream with temporal delimiters, as an encoder emits it (320x180,
//! [`FPS`] fps, [`FRAMES`] frames, a keyframe every 30), and an ADTS AAC stream (48 kHz stereo,
//! [`PRIMING`] samples of priming as the native AAC encoder of `ffmpeg` writes them). They are
//! read once per test process, from this crate's folder whichever crate's test asks.
//!
//! [`nal_fixture`] is the same for HEVC and H.264: the streams NVENC itself wrote ([`NAL_FRAMES`]
//! frames of 320x180 at [`FPS`] fps, a keyframe every 30), as clips through [`write_nal_clip`].

use std::fs;
use std::io::{BufRead as _, BufReader, Read as _};
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use bsp_model::clip::{AudioTrackKind, VideoCodec};
use bsp_model::time::TimeSpan;
use bsp_model::units::FrameRate;

use crate::codec::av1::{OBU_SEQUENCE_HEADER, OBU_TEMPORAL_DELIMITER, is_sync_sample, obus};
use crate::codec::{Units, nal, sample_of};
use crate::{
    AudioSpec, ClipSummary, ClipTrack, ClipWriter, Durability, FragmentWriter, RecordingSummary,
    Sample, TrackSpec, VideoSpec, Window,
};

/// The fixture's frame rate.
pub const FPS: u32 = 30;
/// The fixture's video frames.
pub const FRAMES: usize = 90;
/// The priming delay of the fixture's AAC stream, in samples.
pub const PRIMING: u32 = 1024;
/// Samples per AAC frame.
pub const AAC_FRAME: u32 = 1024;

pub struct Fixture {
    pub video: TrackSpec,
    /// Temporal units as the encoder emits them, temporal delimiter first.
    pub frames: Vec<Vec<u8>>,
    pub keyframes: Vec<bool>,
    /// The AAC stream as a game track.
    pub audio: TrackSpec,
    /// The `AudioSpecificConfig` of the AAC stream.
    pub asc: [u8; 2],
    pub aac: Vec<Vec<u8>>,
}

/// `tests/fixtures/` of this crate, found at run time from the manifest folder of the crate
/// whose tests run (a sibling under `crates/`; rule `testing`, Placement): a path compiled in
/// with `env!` would name the checkout that built a seeded target folder.
pub fn fixtures_dir() -> PathBuf {
    let tested = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    Path::new(&tested).join("../bsp-media/tests/fixtures")
}

/// The fixture, read on first use.
pub fn fixture() -> &'static Fixture {
    static FIXTURE: OnceLock<Fixture> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        let obu = fs::read(fixtures_dir().join("testsrc.obu")).unwrap();
        let frames = split_temporal_units(&obu);
        let keyframes = frames.iter().map(|tu| is_sync_sample(tu).unwrap()).collect();
        let header =
            obus(&frames[0]).map(Result::unwrap).find(|o| o.kind == OBU_SEQUENCE_HEADER).unwrap();
        let video = TrackSpec::Video(
            VideoSpec::from_encoder(VideoCodec::Av1, header.raw, FrameRate::fps(FPS)).unwrap(),
        );
        let (asc, aac) = split_adts(&fs::read(fixtures_dir().join("sine.aac")).unwrap());
        let audio = TrackSpec::Audio(AudioSpec::new(AudioTrackKind::Game, &asc, PRIMING).unwrap());
        Fixture { video, frames, keyframes, audio, asc, aac }
    })
}

impl Fixture {
    /// The length of a frame in video ticks.
    pub fn frame_ticks(&self) -> i64 {
        i64::from(self.video.as_video().unwrap().frame_duration())
    }

    /// Every video sample, pts on a timeline where frame 0 sits at 0.
    pub fn video_samples(&self) -> Vec<Sample<'_>> {
        let d = self.frame_ticks();
        (0..self.frames.len())
            .map(|i| Sample {
                data: &self.frames[i],
                pts: i64::try_from(i).unwrap() * d,
                duration: u32::try_from(d).unwrap(),
                keyframe: self.keyframes[i],
            })
            .collect()
    }

    /// AAC samples stamped so that the content after the priming starts at 0, like the video.
    pub fn audio_samples(&self) -> Vec<Sample<'_>> {
        (0..self.aac.len())
            .map(|i| Sample {
                data: &self.aac[i],
                pts: i64::try_from(i).unwrap() * i64::from(AAC_FRAME) - i64::from(PRIMING),
                duration: AAC_FRAME,
                keyframe: true,
            })
            .collect()
    }

    /// The AAC stream as a track of `kind`.
    pub fn audio_track(&self, kind: AudioTrackKind) -> TrackSpec {
        TrackSpec::Audio(AudioSpec::new(kind, &self.asc, PRIMING).unwrap())
    }
}

/// The frames of a [`NalFixture`].
pub const NAL_FRAMES: usize = 36;

/// An HEVC or H.264 stream as NVENC wrote it (`tests/fixtures/README.md`).
pub struct NalFixture {
    pub video: TrackSpec,
    /// The parameter sets NVENC hands out for the session, an Annex B byte stream.
    pub header: Vec<u8>,
    /// Access units as the encoder emits them: Annex B, the parameter sets on keyframes.
    pub frames: Vec<Vec<u8>>,
    pub keyframes: Vec<bool>,
}

/// The fixture stream of `codec` (HEVC or H.264).
pub fn nal_fixture(codec: VideoCodec) -> NalFixture {
    // The AV1 fixture is `fixture()`.
    let name = match codec {
        VideoCodec::Hevc => Some("hevc_320x180_36.bin"),
        VideoCodec::H264 => Some("h264_320x180_36.bin"),
        VideoCodec::Av1 => None,
    };
    nal_fixture_of(codec, name.unwrap())
}

/// The 4:4:4 fixture stream: HEVC in the format range extensions profile.
pub fn full_chroma_fixture() -> NalFixture {
    nal_fixture_of(VideoCodec::Hevc, "hevc444_320x180_36.bin")
}

fn nal_fixture_of(codec: VideoCodec, name: &str) -> NalFixture {
    // The header, then each access unit, every one behind its length in four bytes.
    let file = fs::read(fixtures_dir().join(name)).unwrap();
    let mut units = nal::sample_units(&file).map(|unit| unit.unwrap().to_vec());
    let header = units.next().unwrap();
    let frames: Vec<Vec<u8>> = units.collect();
    let sets = nal::annex_b_units(&header).count();
    let keyframes = frames.iter().map(|unit| nal::annex_b_units(unit).count() > sets).collect();
    let video =
        TrackSpec::Video(VideoSpec::from_encoder(codec, &header, FrameRate::fps(FPS)).unwrap());
    NalFixture { video, header, frames, keyframes }
}

impl NalFixture {
    /// The MP4 sample of every frame.
    pub fn samples(&self) -> Vec<Vec<u8>> {
        let codec = self.video.as_video().unwrap().config.codec();
        let sample = |frame: &Vec<u8>| sample_of(codec, frame, &mut Units::default()).to_vec();
        self.frames.iter().map(sample).collect()
    }
}

/// The fixture stream of `codec` as a clip with the sine as its game track, cut to the video's
/// length.
pub fn write_nal_clip(path: &Path, codec: VideoCodec) -> ClipSummary {
    write_nal_fixture(path, &nal_fixture(codec))
}

/// The 4:4:4 fixture stream as a clip, like [`write_nal_clip`].
pub fn write_full_chroma_clip(path: &Path) -> ClipSummary {
    write_nal_fixture(path, &full_chroma_fixture())
}

fn write_nal_fixture(path: &Path, nal: &NalFixture) -> ClipSummary {
    let fx = fixture();
    let data = nal.samples();
    let ticks = i64::from(nal.video.as_video().unwrap().frame_duration());
    let video: Vec<Sample<'_>> = (0..data.len())
        .map(|i| Sample {
            data: &data[i],
            pts: i64::try_from(i).unwrap() * ticks,
            duration: u32::try_from(ticks).unwrap(),
            keyframe: nal.keyframes[i],
        })
        .collect();
    let end = i64::try_from(data.len()).unwrap() * 48_000 / i64::from(FPS);
    let audio: Vec<Sample<'_>> =
        fx.audio_samples().into_iter().filter(|sample| sample.pts < end).collect();
    let tracks = [
        ClipTrack { spec: &nal.video, samples: &video },
        ClipTrack { spec: &fx.audio, samples: &audio },
    ];
    ClipWriter { tracks: &tracks, window: None, created: None }.write(path).unwrap()
}

/// The presentation time of fixture frame `n`, rounded to the nearest 100 ns like the reader.
pub fn frames(n: i64) -> TimeSpan {
    let fps = i64::from(FPS);
    TimeSpan::from_hns((n * 10_000_000 + fps / 2) / fps)
}

/// The fixture as a clip: its video and one sine track per entry of `kinds`, presented in
/// `window` (all by default).
pub fn write_clip(path: &Path, kinds: &[AudioTrackKind], window: Option<Window>) -> ClipSummary {
    let fx = fixture();
    let video = fx.video_samples();
    let audio = fx.audio_samples();
    let specs: Vec<TrackSpec> = kinds.iter().map(|&kind| fx.audio_track(kind)).collect();
    let mut tracks = vec![ClipTrack { spec: &fx.video, samples: &video }];
    tracks.extend(specs.iter().map(|spec| ClipTrack { spec, samples: &audio }));
    ClipWriter { tracks: &tracks, window, created: None }.write(path).unwrap()
}

/// Pushes the fixture's video and its game track in arrival order (by time, audio first on
/// ties).
pub fn push_fixture(writer: &mut FragmentWriter) {
    let fx = fixture();
    let video = fx.video_samples();
    let audio = fx.audio_samples();
    let (mut v, mut a) = (0, 0);
    while v < video.len() || a < audio.len() {
        // Compare in seconds: video ticks are 1/90000, audio ticks 1/48000.
        let video_first = a >= audio.len()
            || (v < video.len()
                && i128::from(video[v].pts) * 48_000 < i128::from(audio[a].pts) * 90_000);
        if video_first {
            writer.push(0, video[v]).unwrap();
            v += 1;
        } else {
            writer.push(1, audio[a]).unwrap();
            a += 1;
        }
    }
}

/// A writer for the fixture's video and game track.
pub fn recording_writer(path: &Path, durability: Durability) -> FragmentWriter {
    let fx = fixture();
    FragmentWriter::create(path, &[fx.video.clone(), fx.audio.clone()], durability, None).unwrap()
}

/// The fixture as a finished fragmented recording (one fragment per second).
pub fn record(path: &Path) -> RecordingSummary {
    let mut writer = recording_writer(path, Durability::ProcessCrash);
    push_fixture(&mut writer);
    writer.finish().unwrap()
}

/// The fixture as a fragmented recording cut inside its last fragment, the way a crash leaves
/// it.
pub fn write_cut_recording(path: &Path) {
    let full = path.with_extension("full.mp4");
    record(&full);
    let bytes = fs::read(&full).unwrap();
    let last = *moof_offsets(&bytes).last().unwrap();
    fs::write(path, &bytes[..last + 200]).unwrap();
}

/// Splits a low-overhead OBU stream at its temporal delimiters, keeping each delimiter.
pub fn split_temporal_units(stream: &[u8]) -> Vec<Vec<u8>> {
    let mut units: Vec<Vec<u8>> = Vec::new();
    for obu in obus(stream) {
        let obu = obu.unwrap();
        if obu.kind == OBU_TEMPORAL_DELIMITER || units.is_empty() {
            units.push(Vec::new());
        }
        units.last_mut().unwrap().extend_from_slice(obu.raw);
    }
    units
}

/// Splits an ADTS stream into raw AAC frames and builds the `AudioSpecificConfig` from its header.
fn split_adts(stream: &[u8]) -> ([u8; 2], Vec<Vec<u8>>) {
    let mut frames = Vec::new();
    let mut asc = [0; 2];
    let mut pos = 0;
    while pos + 7 <= stream.len() {
        let h = &stream[pos..pos + 7];
        assert_eq!((h[0], h[1] & 0xF0), (0xFF, 0xF0), "ADTS sync at {pos}");
        let protection_absent = h[1] & 1 == 1;
        let profile = h[2] >> 6;
        let index = (h[2] >> 2) & 0x0F;
        let channels = ((h[2] & 1) << 2) | (h[3] >> 6);
        let length =
            (usize::from(h[3] & 0x03) << 11) | (usize::from(h[4]) << 3) | usize::from(h[5] >> 5);
        let header = if protection_absent { 7 } else { 9 };
        let config =
            (u16::from(profile + 1) << 11) | (u16::from(index) << 7) | (u16::from(channels) << 3);
        asc = config.to_be_bytes();
        frames.push(stream[pos + header..pos + length].to_vec());
        pos += length;
    }
    (asc, frames)
}

/// The top-level boxes of a file, in order: their offset and type.
fn walk_boxes(bytes: &[u8]) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos + 8 <= bytes.len() {
        let size32 = u32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap());
        let size = match size32 {
            0 => bytes.len() - pos,
            1 => usize::try_from(u64::from_be_bytes(bytes[pos + 8..pos + 16].try_into().unwrap()))
                .unwrap(),
            n => usize::try_from(n).unwrap(),
        };
        out.push((pos, String::from_utf8_lossy(&bytes[pos + 4..pos + 8]).into_owned()));
        pos += size;
    }
    out
}

/// The top-level box types of a file, in order.
pub fn top_level_boxes(bytes: &[u8]) -> Vec<String> {
    walk_boxes(bytes).into_iter().map(|(_, kind)| kind).collect()
}

/// The offset of every top-level `moof`.
pub fn moof_offsets(bytes: &[u8]) -> Vec<usize> {
    walk_boxes(bytes).into_iter().filter(|(_, kind)| kind == "moof").map(|(at, _)| at).collect()
}

/// A folder under the system temp folder, removed on drop; `name` and the process id keep the
/// tests of one run apart.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("bsp-fixture-{name}-{}", std::process::id()));
        let _fresh = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// The names of what is in it, hidden or not.
    pub fn names(&self) -> Vec<String> {
        let all = fs::read_dir(&self.0).unwrap();
        let mut all: Vec<_> =
            all.map(|own| own.unwrap().file_name().into_string().unwrap()).collect();
        all.sort();
        all
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _cleanup = fs::remove_dir_all(&self.0);
    }
}

/// The folder of a test that [`killed_at_work`] starts.
const DIR: &str = "BSP_TEST_DIR";

/// Starts the ignored test `test` of this test program in a process of its own, which works in `dir`
/// ([`work_dir`]), and kills it once it is [`at_work`]. What `look` says of the folder just before.
pub fn killed_at_work<T>(test: &str, dir: &TempDir, look: impl FnOnce() -> T) -> T {
    /// `CREATE_NO_WINDOW`.
    const NO_WINDOW: u32 = 0x0800_0000;
    let mut own = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--ignored", "--nocapture"])
        .env(DIR, dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .creation_flags(NO_WINDOW)
        .spawn()
        .unwrap();
    let mut says = BufReader::new(own.stdout.take().unwrap());
    let mut line = String::new();
    while !line.contains(AT_WORK) {
        line.clear();
        assert_ne!(says.read_line(&mut line).unwrap(), 0, "{test} came to its end");
    }
    let seen = look();
    own.kill().unwrap();
    own.wait().unwrap();
    seen
}

/// Where a test that [`killed_at_work`] started works.
pub fn work_dir() -> PathBuf {
    std::env::var_os(DIR).expect("another test starts this one").into()
}

const AT_WORK: &str = "at work";

/// Says that this test is in the middle of its work, and waits there for its end.
#[expect(clippy::print_stdout, reason = "the test that started this one reads it")]
pub fn at_work() -> ! {
    println!("{AT_WORK}");
    // It ends with whoever started it, too.
    let _ended = std::io::stdin().read_to_end(&mut Vec::new());
    std::process::exit(1)
}

//! The fixture as clips in the library: bsp-media's real MP4 (`bsp_media::test_support`) with a
//! sidecar beside it, and the shots' sample clip made of the same frames.
//!
//! **Clip ids.** Each fixture clip gets an id of its own ([`unique`]): a sidecar write takes the
//! session-wide lock named after the clip's id (`bsp_store::library`'s `ClipLock`), and with one id
//! for every rig the walkthroughs running in parallel, and those of other test processes, queued
//! behind each other's writes until one gave up after the lock's bound; the stage then put the
//! file's value back and a walkthrough waited for a pad that never came.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bsp_media::test_support::{AAC_FRAME, FPS, PRIMING, fixture, write_clip};
use bsp_media::{ClipTrack, ClipWriter, Sample};
use bsp_model::clip::{
    AudioTrackInfo, AudioTrackKind, ClipKind, ClipMarker, Sidecar, Trim, VideoCodec, VideoInfo,
};
use bsp_model::event::{Confidence, EventSource};
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, WallTime};
use bsp_model::units::{Bitrate, ByteSize, FrameRate};
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::films::shelf::Shelf;
use bsp_store::library::{ClipEntry, input, write_new};

/// The rig's wall clock: 22:30 in the user's time zone (UTC+1).
pub const NOW: WallTime = WallTime::from_unix_millis(1_794_000_600_000);
/// The sample clip's "yesterday 23:06", read at [`NOW`].
const BOARD_CREATED: WallTime = WallTime::from_unix_millis(1_793_916_360_000);
/// The sample clip: 56 s at the fixture's 30 fps.
pub const BOARD_FRAMES: usize = 1680;
const BOARD_SECONDS: u32 = 56;
/// The sample clip's "412 MB".
pub const BOARD_SIZE: u64 = 412_000_000;
/// The sample clip's moments' times.
pub const BOARD_MOMENTS: [i64; 5] = [12_400, 17_400, 26_400, 32_500, 40_000];
/// The sample clip's moments' kinds: kill, headshot, kill, headshot, round won.
pub const BOARD_KINDS: [&str; 5] = ["kill", "headshot", "kill", "headshot", "round_win"];
/// The kills of [`streak_clip`]: 0:29, 0:31, 0:37 and 0:42.
pub const STREAK_KILLS: [i64; 4] = [29_000, 31_000, 37_000, 42_000];

/// The library whose clips folder is `dir`.
pub fn library(dir: &Path) -> Arc<Catalogue> {
    Catalogue::of(&paths(dir))
}

/// Where the looks of the settings have the pictures of the user, in the same app.
pub fn shelf(dir: &Path) -> Shelf {
    Shelf::of(&paths(dir))
}

fn paths(dir: &Path) -> AppPaths {
    AppPaths::new(dir.join("config"), dir.join("local"), dir.to_owned())
}

/// The id of a fixture clip asked for as `id`: unique to this process and this call (module doc,
/// Clip ids), with `id` in its low bits so two clips of one test stay apart as they were asked.
fn unique(id: u128) -> ClipId {
    static MADE: AtomicU32 = AtomicU32::new(0);
    let made = MADE.fetch_add(1, Ordering::Relaxed);
    ClipId::from_u128((u128::from(std::process::id()) << 96) | (u128::from(made) << 32) | id)
}

/// A marker of the kind `kind` at `millis`.
fn marker(kind: &str, millis: i64) -> ClipMarker {
    valued(kind, 0, millis)
}

/// A marker of the kind `kind` that carries `value`: a streak's count.
fn valued(kind: &str, value: u32, millis: i64) -> ClipMarker {
    ClipMarker {
        kind: kind.to_owned(),
        value,
        lead: TimeSpan::ZERO,
        at: TimeSpan::from_millis(millis),
        source: EventSource::GameApi,
        confidence: Confidence::CERTAIN,
        label: None,
    }
}

fn audio(kinds: &[AudioTrackKind]) -> Vec<AudioTrackInfo> {
    kinds.iter().map(|&kind| AudioTrackInfo { kind, sample_rate: 48_000, channels: 2 }).collect()
}

/// An auto clip of CS2 titled "Mirage" with a kill at 1 s and an assist at 2 s.
pub fn sidecar(id: u128, kinds: &[AudioTrackKind]) -> Sidecar {
    let markers = vec![marker("kill", 1_000), marker("assist", 2_000)];
    marked(id, kinds, markers)
}

/// [`sidecar`] with `markers` for its moments, described as a clip from before its own kinds
/// reads them (`bsp_model::clip::kinds`).
fn marked(id: u128, kinds: &[AudioTrackKind], markers: Vec<ClipMarker>) -> Sidecar {
    let mut sidecar = Sidecar {
        overlay: None,
        version: 1,
        id: unique(id),
        game: GameId::new("cs2"),
        game_name: "Counter-Strike 2".to_owned(),
        kind: ClipKind::Auto,
        created: WallTime::from_unix_millis(1_794_000_000_000),
        began: None,
        duration: TimeSpan::from_secs(3),
        video: VideoInfo {
            codec: VideoCodec::Av1,
            width: 320,
            height: 180,
            frame_rate: FrameRate::fps(FPS),
            bitrate: Bitrate::from_mbps(1),
            hdr: false,
        },
        audio: audio(kinds),
        markers: Vec::new(),
        kinds: Vec::new(),
        title: Some("Mirage".to_owned()),
        favourite: false,
        trim: None,
        labels: Vec::new(),
        source_clip: None,
        facets: Vec::new(),
        copies: Vec::new(),
        brought_back: false,
        moved_from: Vec::new(),
        interrupted: None,
        input_removed: false,
        ext: std::collections::BTreeMap::new(),
        collections: Vec::new(),
        rounds: Vec::new(),
        matches: Vec::new(),
        tags: Vec::new(),
    };
    sidecar.keep_markers(markers);
    sidecar
}

/// The fixture clip `name` in `dir` with game and microphone audio and its sidecar, as the
/// library lists it.
pub fn clip_entry(dir: &Path, name: &str, id: u128) -> ClipEntry {
    clip_entry_of(dir, name, id, &[AudioTrackKind::Game, AudioTrackKind::Microphone])
}

/// The fixture clip `name` in `dir` with the audio tracks `kinds`.
pub fn clip_entry_of(dir: &Path, name: &str, id: u128, kinds: &[AudioTrackKind]) -> ClipEntry {
    let path = dir.join(format!("{name}.mp4"));
    write_clip(&path, kinds, None);
    write_new(&library(dir), &sidecar(id, kinds), &path).unwrap()
}

/// Writes a synthetic input track (`bsp_input::synthetic`) beside `entry`'s video: the lead, then
/// `seconds` of the clip, from `seed`.
pub fn add_input(entry: &ClipEntry, seconds: u32, seed: u64) {
    let lead = bsp_input::file::LEAD_MS.div_ceil(1000);
    let track = bsp_input::synthetic::file(seconds + lead, seed);
    std::fs::write(input::input_path(&entry.video_path), track).unwrap();
}

/// [`add_input`] from a session with a keyboard with analog keys: the same mouse and keys, and
/// the press depth of `bsp_input::synthetic::depths` (Shift held at 40 % from 0.2 s on).
pub fn add_input_with_depth(entry: &ClipEntry, seconds: u32, seed: u64) {
    let lead = bsp_input::file::LEAD_MS.div_ceil(1000);
    let track = bsp_input::synthetic::file_with_depth(seconds + lead, seed);
    std::fs::write(input::input_path(&entry.video_path), track).unwrap();
}

/// Writes an input track beside `entry`'s video in which the user chats: W is held from before the
/// video's start, Enter opens the chat half a second into the video, a W is typed and Enter sends
/// it 2.1 s into the video; W is held again from 2.3 s to 2.6 s. The typing guard holds from before
/// the video's start until that second Enter (`bsp_input::guard`: the trip erases the two seconds
/// before it, and two Enters more than 1.5 s apart are no burst).
pub fn add_guarded_input(entry: &ClipEntry, seconds: u32) {
    use bsp_input::synthetic::{CAPTURE, ORIGIN, at, header};
    use bsp_input::{InputLog, KeyReport, MouseReport, Track};
    use bsp_model::clip::overlay::KeyPos;

    let lead = bsp_input::file::LEAD_MS;
    let end = lead + seconds * 1000 + 3000;
    let (mut writer, reader) = InputLog::start(ORIGIN, TimeSpan::from_secs(i64::from(end / 1000)));
    writer.set_capture(ORIGIN, CAPTURE);
    writer.set_focus(ORIGIN, true);
    let enter = (KeyPos::ENTER, 0x0D);
    let w = (KeyPos::W, 0x57);
    let presses = [
        (500, w, true),
        (900, w, false),
        (lead - 1000, w, true),
        (lead + 500, enter, true),
        (lead + 550, enter, false),
        (lead + 700, w, true),
        (lead + 760, w, false),
        (lead + 2100, enter, true),
        (lead + 2150, enter, false),
        (lead + 2300, w, true),
        (lead + 2600, w, false),
    ];
    let mut next = presses.iter().peekable();
    for t in 0..end {
        while let Some((_, (key, vkey), down)) = next.next_if(|(when, ..)| *when == t) {
            writer.key(at(t), KeyReport::of(*key, *vkey, *down));
        }
        if t.is_multiple_of(4) {
            writer.mouse(at(t), MouseReport::moved(3, -1));
        }
        if t.is_multiple_of(100) {
            writer.tick(at(t));
        }
    }
    writer.tick(at(end));
    let mut track = Track::default();
    reader.copy(ORIGIN, ORIGIN, at(end), &mut track);
    let bytes = bsp_input::file::write(Vec::new(), header(&track), &track).unwrap();
    std::fs::write(input::input_path(&entry.video_path), bytes).unwrap();
}

/// The fixture clip `name` in `dir` whose sidecar keeps `trim`.
pub fn trimmed_entry(dir: &Path, name: &str, id: u128, trim: Trim) -> ClipEntry {
    let kinds = [AudioTrackKind::Game, AudioTrackKind::Microphone];
    let path = dir.join(format!("{name}.mp4"));
    write_clip(&path, &kinds, None);
    let sidecar = Sidecar { trim: Some(trim), ..sidecar(id, &kinds) };
    write_new(&library(dir), &sidecar, &path).unwrap()
}

/// The fixture clip `name` in `dir` whose moments meet: a kill at 1 s, then at 2 s a kill, the
/// 2K it makes (no moment of its own; `moments`, Listed) and a round won, as the trackers emit
/// them (`moments`, Groups).
pub fn merged_entry(dir: &Path, name: &str, id: u128) -> ClipEntry {
    let markers = vec![
        marker("kill", 1_000),
        marker("kill", 2_000),
        valued("multi_kill", 2, 2_000),
        marker("round_win", 2_000),
    ];
    entry_with(dir, name, id, markers)
}

/// The fixture clip `name` in `dir` without a moment, as a manual clip has none.
pub fn quiet_entry(dir: &Path, name: &str, id: u128) -> ClipEntry {
    entry_with(dir, name, id, Vec::new())
}

/// The fixture clip `name` in `dir` with game and microphone audio and `markers` for its moments.
fn entry_with(dir: &Path, name: &str, id: u128, markers: Vec<ClipMarker>) -> ClipEntry {
    let kinds = [AudioTrackKind::Game, AudioTrackKind::Microphone];
    let path = dir.join(format!("{name}.mp4"));
    write_clip(&path, &kinds, None);
    write_new(&library(dir), &marked(id, &kinds, markers), &path).unwrap()
}

/// The Viewer's and Trim's sample clip in `dir`: "Triple on B site", made yesterday at 23:06, 56 s
/// of the fixture's frames over and over with game and microphone audio, five moments and three
/// tags, listed at 412 MB, its sidecar keeping `trim`.
pub fn board_clip(dir: &Path, id: u128, trim: Option<Trim>) -> ClipEntry {
    board_clip_of(dir, id, trim, BOARD_KINDS)
}

/// [`board_clip`] whose moments, at the sample clip's times, are of `moments`' kinds.
pub fn board_clip_of(dir: &Path, id: u128, trim: Option<Trim>, moments: [&str; 5]) -> ClipEntry {
    let markers =
        moments.into_iter().zip(BOARD_MOMENTS).map(|(kind, at)| marker(kind, at)).collect();
    board_clip_with(dir, id, trim, markers)
}

/// A streak clip on the sample clip's video: a headshot at each of [`STREAK_KILLS`] and, at the
/// same time, the count it makes ("6K" to "9K"), as the trackers emit them.
pub fn streak_clip(dir: &Path, id: u128) -> ClipEntry {
    let markers = STREAK_KILLS
        .into_iter()
        .zip(6..)
        .flat_map(|(at, count)| [marker("headshot", at), valued("multi_kill", count, at)])
        .collect();
    board_clip_with(dir, id, None, markers)
}

/// A clip on the sample clip's video with two kills a second apart, and seven kills in a rush, three of them
/// headshots.
pub fn rush_clip(dir: &Path, id: u128) -> ClipEntry {
    let rush = ["kill", "headshot", "kill", "kill", "headshot", "headshot", "kill"];
    let markers = ["kill", "kill"].into_iter().zip([9_000, 9_900]);
    let markers = markers.chain(rush.into_iter().zip((30_000..).step_by(500)));
    let markers = markers.map(|(kind, at)| marker(kind, at)).collect();
    board_clip_with(dir, id, None, markers)
}

/// [`board_clip`] with `markers` for its moments.
fn board_clip_with(
    dir: &Path,
    id: u128,
    trim: Option<Trim>,
    markers: Vec<ClipMarker>,
) -> ClipEntry {
    let path = dir.join("Triple on B site.mp4");
    write_board_video(&path);
    let kinds = [AudioTrackKind::Game, AudioTrackKind::Microphone];
    let sidecar = Sidecar {
        created: BOARD_CREATED,
        duration: TimeSpan::from_secs(i64::from(BOARD_SECONDS)),
        title: Some("Triple on B site".to_owned()),
        tags: ["ace-attempt", "mirage", "highlight"].map(str::to_owned).to_vec(),
        trim,
        ..marked(id, &kinds, markers)
    };
    let entry = write_new(&library(dir), &sidecar, &path).unwrap();
    ClipEntry { size: ByteSize::from_bytes(BOARD_SIZE), ..entry }
}

/// The fixture's 90 frames over and over (each run starts on its keyframe) and its AAC frames
/// as one game and one microphone track, [`BOARD_FRAMES`] long.
fn write_board_video(path: &Path) {
    let fx = fixture();
    let ticks = fx.frame_ticks();
    let video: Vec<Sample<'_>> = (0..BOARD_FRAMES)
        .map(|k| {
            let i = k % fx.frames.len();
            Sample {
                data: &fx.frames[i],
                pts: i64::try_from(k).unwrap() * ticks,
                duration: u32::try_from(ticks).unwrap(),
                keyframe: fx.keyframes[i],
            }
        })
        .collect();
    // The priming frame, then enough for the whole video.
    let frames = (BOARD_SECONDS * 48_000).div_ceil(AAC_FRAME) + 1;
    let audio: Vec<Sample<'_>> = (0..frames)
        .map(|n| Sample {
            data: &fx.aac[usize::try_from(n).unwrap() % fx.aac.len()],
            pts: i64::from(n) * i64::from(AAC_FRAME) - i64::from(PRIMING),
            duration: AAC_FRAME,
            keyframe: true,
        })
        .collect();
    let specs = [fx.audio_track(AudioTrackKind::Game), fx.audio_track(AudioTrackKind::Microphone)];
    let tracks = [
        ClipTrack { spec: &fx.video, samples: &video },
        ClipTrack { spec: &specs[0], samples: &audio },
        ClipTrack { spec: &specs[1], samples: &audio },
    ];
    ClipWriter { tracks: &tracks, window: None, created: None }.write(path).unwrap();
}

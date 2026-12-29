//! `demo-library <sample-clips.exe> <programs folder>`: an invented library for the prototype
//! (`scripts/v2.ps1`), so there is something to look at and nothing of anybody's in it.
//!
//! - **Only another profile.** Without `BACKSPIN_PROFILE` it ends at once: the user's own clips,
//!   settings and add-ons are not its business.
//! - **The videos** are drawn by the program `sample-clips` from a plan this one writes: which
//!   game, how long, and when something happens.
//! - **The data** comes from the add-ons themselves ([`cs2::sample`], [`league_of_legends::sample`]):
//!   they play invented matches through and give the clips with what they wrote on them. [`more`]
//!   adds clips of games without such an add-on, and [`input`] what mouse and keyboard did.
//! - **A library that is there stays**: only a folder without clips is filled. An add-on nobody
//!   chose about yet is switched on every time, so a new one is there after the next build.

mod input;
mod more;

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use backspin::test::Sample;
use backspin_contract::Blob;
use backspin_contract::clip::{Clip, Origin, Time};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use bsp_model::clip::{SIDECAR_VERSION, Sidecar};
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, WallTime};
use bsp_model::units::{Bitrate, FrameRate};
use bsp_store::packages::{self, Choices};
use bsp_store::{AppPaths, library};
use serde::Deserialize;
use serde_json::{Value, json, to_value};

/// How many programs draw at once; each keeps six threads busy.
const AT_ONCE: usize = 3;

type Done<T = ()> = Result<T, Box<dyn Error>>;

fn main() -> ExitCode {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let done = match args.as_slice() {
        [videos, programs] => fill(videos, programs),
        _ => Err("usage: demo-library <sample-clips.exe> <programs folder>".into()),
    };
    let Err(error) = done else { return ExitCode::SUCCESS };
    // Without a console there is nobody to read it; the exit code says enough then.
    let _unread = writeln!(std::io::stderr(), "demo-library: {error}");
    ExitCode::FAILURE
}

fn fill(videos: &Path, programs: &Path) -> Done {
    if bsp_model::profile::profile().is_none() {
        return Err("set BACKSPIN_PROFILE: this never touches the Backspin you use".into());
    }
    let paths = AppPaths::for_user()?;
    switch_on(&paths, programs)?;
    if has_clips(paths.clips_dir()) {
        say(&format!("The library in {} stays as it is.", paths.clips_dir().display()));
        return Ok(());
    }
    let samples = samples(now());
    for (addon, sample) in &samples {
        for (name, value) in &sample.saved {
            save(&paths, addon, name, value)?;
        }
    }
    let clips: Vec<_> = samples.into_iter().flat_map(|(_, sample)| sample.clips).collect();
    say(&format!("Drawing {} clips. This happens once and takes a few minutes.", clips.len()));
    // Every sample counts its clips from one; the library needs ids of its own.
    let numbered: Vec<_> = (1_u128..).zip(clips).collect();
    let files: Vec<_> = numbered.iter().map(|(id, clip)| file_of(&paths, *id, clip)).collect();
    let drawn = draw(videos, &paths, &numbered, &files)?;
    for ((id, clip), file) in numbered.iter().zip(&files) {
        let video = drawn.iter().find(|own| own.file == *file);
        let video = video.ok_or_else(|| format!("{} was not drawn", file.display()))?;
        // Before the clip's data: a start that ends in between writes both again.
        let hands = input::file(clip, u32::try_from(video.duration_ms)?, u32::try_from(*id)?)?;
        fs::write(library::input::input_path(file), hands)?;
        library::write_new(&sidecar(*id, clip, video)?, file)?;
    }
    say(&format!("The library in {} is ready.", paths.clips_dir().display()));
    Ok(())
}

/// Whether a clip is there: a video with its data. Videos alone are left from a start that was
/// interrupted, and the next one goes on with them.
fn has_clips(folder: &Path) -> bool {
    let inside = |folder: &Path| fs::read_dir(folder).into_iter().flatten().flatten();
    let files = inside(folder).flat_map(|game| inside(&game.path()));
    files.map(|file| file.path()).any(|file| file.extension().is_some_and(|own| own == "json"))
}

/// What each add-on would have made of two weeks of evenings, and the clips of other games.
fn samples(now: Time) -> Vec<(&'static str, Sample)> {
    vec![
        ("cs2", cs2::sample::sample(now)),
        ("league-of-legends", league_of_legends::sample::sample(now)),
        ("", Sample { clips: more::clips(now), saved: Vec::new() }),
    ]
}

#[expect(clippy::disallowed_methods, reason = "the library ends a moment ago")]
fn now() -> Time {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    Time(since.map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(i64::MAX)))
}

/// Where the add-on host looks for a saved value of `addon`.
fn save(paths: &AppPaths, addon: &str, name: &str, value: &Blob) -> Done {
    let folder = paths.addon_data_dir(addon).join("saved");
    fs::create_dir_all(&folder)?;
    fs::write(folder.join(packages::file_name(name)), &value.0)?;
    Ok(())
}

/// Every add-on the user has not chosen about is on: the prototype is there to be looked at.
fn switch_on(paths: &AppPaths, programs: &Path) -> Done {
    let (mut choices, _) = Choices::load(paths, false);
    for found in packages::find(paths, programs) {
        if found.is_ours {
            choices.addons.entry(found.package.id).or_default().is_on.get_or_insert(true);
        }
    }
    Ok(choices.save(paths)?)
}

fn file_of(paths: &AppPaths, id: u128, clip: &Clip) -> PathBuf {
    paths.clips_dir().join(&clip.game).join(format!("{} {id:03}.mp4", clip.game))
}

/// A video as `sample-clips` says it is.
#[derive(Deserialize)]
struct Drawn {
    file: PathBuf,
    duration_ms: i64,
    width: u32,
    height: u32,
    fps: u32,
    bitrate: u32,
}

/// Has the videos drawn, [`AT_ONCE`] programs at a time.
fn draw(
    videos: &Path,
    paths: &AppPaths,
    clips: &[(u128, Clip)],
    files: &[PathBuf],
) -> Done<Vec<Drawn>> {
    let asks = clips.iter().zip(files).map(|((id, clip), file)| {
        let seconds = |millis: i64| TimeSpan::from_millis(millis).as_secs_f64();
        let moments: Vec<f64> = clip.moments.iter().map(|own| seconds(own.at.0)).collect();
        json!({
            "file": file,
            "game": clip.game,
            "seconds": seconds(clip.length.0),
            "seed": id,
            "moments": moments,
        })
    });
    let mut plans = vec![Vec::new(); AT_ONCE];
    for (at, ask) in asks.enumerate() {
        if let Some(plan) = plans.get_mut(at % AT_ONCE) {
            plan.push(ask);
        }
    }
    fs::create_dir_all(paths.local_dir())?;
    let mut running = Vec::new();
    for (at, plan) in plans.iter().enumerate() {
        let file = paths.local_dir().join(format!("demo-library-{at}.json"));
        fs::write(&file, serde_json::to_vec(plan)?)?;
        let mut program = Command::new(videos);
        program.arg(&file).stdout(Stdio::piped()).stderr(Stdio::inherit());
        let program = program.spawn().map_err(|error| format!("{}: {error}", videos.display()))?;
        running.push((program, file));
    }
    let mut drawn = Vec::new();
    let mut is_whole = true;
    // The pipe of the others holds what they say until it is their turn: a line for each file.
    for (program, plan) in running {
        let done = program.wait_with_output()?;
        is_whole &= done.status.success();
        for line in String::from_utf8(done.stdout)?.lines().filter(|line| line.starts_with('{')) {
            drawn.push(serde_json::from_str(line)?);
        }
        fs::remove_file(plan)?;
    }
    if is_whole {
        return Ok(drawn);
    }
    Err("not every video was drawn; start again, those that are there stay".into())
}

/// The clip as the recorder would have written it. It is put together as the JSON a file holds,
/// so reading it back fills in the kinds of its moments.
fn sidecar(id: u128, clip: &Clip, video: &Drawn) -> Done<Sidecar> {
    let length = TimeSpan::from_millis(video.duration_ms);
    let (kind, ends) = match clip.origin {
        Origin::Hotkey => ("manual", true),
        Origin::Auto => ("auto", true),
        Origin::Recording => ("recording", false),
        Origin::Export => ("export", false),
        Origin::Newer => return Err("a clip of an unknown origin".into()),
    };
    // The recorder writes down when it saved such a clip, which is its end.
    let created = clip.created.0 + if ends { video.duration_ms } else { 0 };
    let markers = clip.moments.iter().map(|own| {
        json!({
            "kind": own.kind,
            "value": own.count,
            "at": TimeSpan::from_millis(own.at.0),
            "source": "game_api",
            "confidence": 100,
        })
    });
    let markers: Vec<Value> = markers.collect();
    let known = ["mode", "map", "scenario"];
    let facets = clip.session.iter().filter(|(name, _)| known.contains(&name.as_str()));
    let facets: Vec<Value> =
        facets.map(|(kind, value)| json!({ "kind": kind, "value": value })).collect();
    let known_facts = clip.facts.iter().map(|(name, fact)| (name, BASE64.encode(&fact.0)));
    let known_facts: BTreeMap<&String, String> = known_facts.collect();
    let sound = |kind| json!({ "kind": kind, "sample_rate": 48_000, "channels": 2 });
    let written = json!({
        "version": SIDECAR_VERSION,
        "id": to_value(ClipId::from_u128(id))?,
        "game": clip.game,
        "game_name": more::name_of(&clip.game),
        "kind": kind,
        "created": to_value(WallTime::from_unix_millis(created))?,
        "duration": to_value(length)?,
        "video": {
            "codec": "h264",
            "width": video.width,
            "height": video.height,
            "frame_rate": to_value(FrameRate::fps(video.fps))?,
            "bitrate": to_value(Bitrate::from_bps(video.bitrate))?,
        },
        "audio": [sound("game"), sound("microphone")],
        "markers": markers,
        "title": (!clip.title.is_empty()).then_some(&clip.title),
        "favourite": clip.favourite,
        "tags": clip.tags,
        "facets": facets,
        "ext": known_facts,
    });
    Ok(serde_json::from_value(written)?)
}

fn say(line: &str) {
    // Nobody is left to tell when the terminal is gone.
    let _gone = writeln!(std::io::stdout(), "{line}");
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use bsp_input::sample::Buttons;
    use bsp_model::clip::kinds;

    use super::*;

    #[test]
    fn every_invented_clip_reads_as_one_of_the_recorder_and_keeps_what_its_add_on_knows() {
        let now = Time(1_790_000_000_000);
        for (addon, sample) in samples(now) {
            assert!(!sample.clips.is_empty(), "{addon}");
            for clip in sample.clips {
                let video = Drawn {
                    file: PathBuf::new(),
                    duration_ms: clip.length.0,
                    width: 1280,
                    height: 720,
                    fps: 60,
                    bitrate: 10_000_000,
                };
                let written = sidecar(7, &clip, &video).unwrap();
                assert_eq!(written.ext.len(), clip.facts.len());
                assert_ne!(more::name_of(&clip.game), clip.game, "a name people know");
                for marker in &written.markers {
                    let kind = kinds::find(&written.kinds, &marker.kind);
                    assert!(kind.is_some(), "{}: {} has no words", clip.game, marker.kind);
                    assert!(marker.at <= written.duration, "{}: {:?}", clip.game, marker);
                }
                assert!(clip.created.0 < now.0);
            }
        }
    }

    #[test]
    fn every_invented_clip_has_input_as_long_as_its_video_with_a_click_at_each_kill() {
        for clip in samples(Time(1_790_000_000_000)).into_iter().flat_map(|(_, own)| own.clips) {
            let length = u32::try_from(clip.length.0).unwrap();
            let bytes = input::file(&clip, length, 7).unwrap();
            let (header, track) = bsp_input::file::read(&mut Cursor::new(bytes)).unwrap();
            let last = track.mouse.last().unwrap().t_ms;
            assert!(last.abs_diff(header.lead_ms + length) < 100, "{}: {last}", clip.game);
            assert_eq!(track.keys.is_empty(), clip.game == "kovaaks", "{}", clip.game);
            for kill in clip.moments.iter().filter(|own| own.kind == "kill") {
                let at = header.lead_ms + u32::try_from(kill.at.0).unwrap();
                let near = track.mouse.iter().filter(|own| own.t_ms.abs_diff(at) < 10);
                let is_down = near.into_iter().any(|own| own.buttons.contains(Buttons::LEFT));
                assert!(is_down, "{}: no click at {at}", clip.game);
            }
        }
    }
}

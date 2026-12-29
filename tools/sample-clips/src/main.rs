//! Makes the videos of a demo library (`sample-clips <plan.json>`): abstract game scenes drawn
//! frame by frame, with sound, encoded by the graphics card as Backspin's own exports are.
//!
//! The plan is a list of [`Ask`]s. A file that is there already stays as it is. For each file one
//! line of JSON goes to standard output ([`Said`]), with what a sidecar says about a video; the
//! data of the library is the caller's.
//!
//! A file that ends in `.jpg` gets one frame, that of its first moment: a picture for the shots of a
//! wall, without the graphics card and without a line of output.
//!
//! Nothing here is footage or a picture of a game: every frame is polygons of this program, and a
//! game's id only picks the kind of scene and its colours ([`brush::Look`]). The same line of a
//! plan makes the same pictures every time.

#![forbid(unsafe_code)]
#![expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "pixels, frames and samples of short videos of 1280 by 720"
)]
#![expect(clippy::print_stdout, clippy::print_stderr, reason = "a command line tool")]

mod arena;
mod brush;
mod range;
mod shooter;
mod sound;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::sync_channel;
use std::thread;

use bsp_engine::export::drawn::{self, Drawn};
use bsp_model::clip::{AudioTrackKind, VideoCodec};
use bsp_model::units::{Bitrate, FrameRate, FrameSize};
use serde::{Deserialize, Serialize};

use crate::brush::{Brush, HIGH, Kind, Look, WIDE};

const FPS: u32 = 60;
const BITRATE: Bitrate = Bitrate::from_mbps(10);
/// Drawing a frame takes several times as long as encoding it.
const PAINTERS: usize = 6;

/// One video of the plan.
#[derive(Debug, Deserialize)]
pub struct Ask {
    pub file: PathBuf,
    /// The game's id (`cs2`).
    pub game: String,
    pub seconds: f32,
    /// Two of one game with other seeds are other places.
    #[serde(default)]
    pub seed: u32,
    /// When something happens, in seconds.
    #[serde(default)]
    pub moments: Vec<f32>,
}

/// What a file is, whether it was made now or before.
#[derive(Debug, Serialize)]
struct Said<'a> {
    file: &'a PathBuf,
    duration_ms: u64,
    bytes: u64,
    width: u32,
    height: u32,
    fps: u32,
    bitrate: u64,
}

/// How many frames `ask` has.
fn frames(ask: &Ask) -> usize {
    (ask.seconds.clamp(1.0, 60.0) * FPS as f32).round() as usize
}

/// A frame of `ask` at `time` seconds.
fn frame(ask: &Ask, look: &Look, time: f32) -> Vec<u8> {
    let mut brush = Brush::new();
    let scene = brush::Scene { seed: ask.seed, time, moments: &ask.moments };
    match look.kind {
        Kind::Shooter => shooter::draw(&mut brush, look, &scene),
        Kind::Arena => arena::draw(&mut brush, look, &scene),
        Kind::Range => range::draw(&mut brush, look, &scene),
    }
    brush.finish()
}

fn make(ask: &Ask) -> Result<(), String> {
    let look = Look::of(&ask.game);
    let frames = frames(ask);
    let sounds = vec![
        (AudioTrackKind::Game, sound::game(ask, look.kind)),
        (AudioTrackKind::Microphone, sound::microphone(ask)),
    ];
    let video = Drawn {
        destination: &ask.file,
        codec: VideoCodec::H264,
        size: FrameSize::new(WIDE, HIGH),
        frame_rate: FrameRate::fps(FPS),
        bitrate: BITRATE,
        frames,
        sounds: &sounds,
    };
    thread::scope(|scope| {
        // Each painter draws every sixth frame; taken in turn they come in order.
        let come: Vec<_> = (0..PAINTERS)
            .map(|first| {
                let (send, come) = sync_channel(2);
                let look = &look;
                scope.spawn(move || {
                    for at in (first..frames).step_by(PAINTERS) {
                        // Nobody takes more once the encoder has failed.
                        if send.send(frame(ask, look, at as f32 / FPS as f32)).is_err() {
                            return;
                        }
                    }
                });
                come
            })
            .collect();
        let mut draw = |at: usize| come.get(at % PAINTERS).and_then(|come| come.recv().ok());
        drawn::run(&video, &mut draw).map(|_| ()).map_err(|error| error.to_string())
    })
}

/// Whether `ask` wants one frame as a picture.
fn is_still(ask: &Ask) -> bool {
    ask.file.extension().is_some_and(|extension| extension == "jpg")
}

fn make_still(ask: &Ask) -> Result<(), String> {
    let time = ask.moments.first().copied().unwrap_or(1.0);
    let pixels = frame(ask, &Look::of(&ask.game), time);
    let picture = image::RgbaImage::from_raw(WIDE, HIGH, pixels).ok_or("the frame is cut short")?;
    let picture = image::DynamicImage::ImageRgba8(picture).into_rgb8();
    picture.save(&ask.file).map_err(|error| error.to_string())
}

/// Tells of the file of `ask`. Its length is the plan's, which is how it was made.
fn say(ask: &Ask) -> Result<(), String> {
    let bytes = std::fs::metadata(&ask.file).map_err(|error| error.to_string())?.len();
    let duration_ms = frames(ask) as u64 * 1_000 / u64::from(FPS);
    let said = Said {
        file: &ask.file,
        duration_ms,
        bytes,
        width: WIDE,
        height: HIGH,
        fps: FPS,
        bitrate: bytes * 8_000 / duration_ms.max(1),
    };
    println!("{}", serde_json::to_string(&said).map_err(|error| error.to_string())?);
    Ok(())
}

fn main() -> ExitCode {
    let Some(plan) = std::env::args_os().nth(1) else {
        eprintln!("sample-clips <plan.json>");
        return ExitCode::FAILURE;
    };
    let read = std::fs::read(&plan).map_err(|error| error.to_string());
    let asks = read.and_then(|text| {
        serde_json::from_slice::<Vec<Ask>>(&text).map_err(|error| error.to_string())
    });
    let asks = match asks {
        Ok(asks) => asks,
        Err(error) => {
            eprintln!("The plan does not read: {error}");
            return ExitCode::FAILURE;
        }
    };
    let mut is_whole = true;
    for ask in &asks {
        let is_there = ask.file.exists();
        let made = match (is_still(ask), is_there) {
            (true, true) => Ok(()),
            (true, false) => make_still(ask),
            (false, true) => say(ask),
            (false, false) => make(ask).and_then(|()| say(ask)),
        };
        if let Err(error) = made {
            eprintln!("{}: {error}", ask.file.display());
            is_whole = false;
        }
    }
    if is_whole { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

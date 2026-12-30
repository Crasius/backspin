//! [`Player`]: the facade the editor and the library drive. Every method returns at once; the
//! decode thread does the work and the next drawn frame shows the result.
//!
//! - **State.** [`PlayerState`]: empty, loading (until the clip is described and its first frame
//!   decoded), ready (paused), playing (at a [`Rate`], `transport`), ended (paused at the end) or
//!   failed with a reason.
//! - **The cursor** is the sample the player stands on: the target of the last seek or step. Steps
//!   count from it, so quick steps add up even before their frames arrive.
//! - **Generations.** Every seek, play and pause starts a generation; frames of an older one are
//!   dropped on arrival, so no stale frame ever reaches the screen.
//! - **Audio tracks** keep their volume and mute per clip; the caller restores the user's
//!   preference after [`Player::open`] or [`Player::open_source`] (the tracks appear with the
//!   clip).
//! - **The listening level** ([`Listening`]) and **the speed** ([`Speed`]) belong to the player,
//!   not the clip: they stay across [`Player::close`] and [`Player::open`]; the level goes to each
//!   clip's mixer as it opens, the speed to each sound segment as it starts.

mod env;
mod frames;
mod inbox;
mod reverse;
#[cfg(test)]
mod tests;
mod transport;
mod view;

use std::cell::Cell;
use std::path::Path;
use std::sync::Arc;

use bsp_decode::Gpu;
use bsp_model::time::{TimeSpan, Timestamp};

use crate::audio::gain;
use crate::audio::shared::Shared;
use crate::clock::{AudioReading, Timeline};
use crate::decode::{ClipSource, Command, DecodeThread};
use crate::rate::{Rate, Speed};
use crate::render::{GlSurface, Surface};
use crate::seek::VideoIndex;
use crate::state::{AudioTrack, ClipInfo, FailReason, Listening, PlayerState, Shown};
use crate::step_ring::Step;
pub use env::Env;
use frames::Frames;
pub use view::set_display_hz;

/// How long the pointer rests on a scrub position before the exact frame is decoded. Our budget:
/// above the 100 ms between two pointer moves of a slow drag.
pub const REST: TimeSpan = TimeSpan::from_millis(120);

#[derive(Clone, Copy, Debug)]
struct Scrub {
    at: TimeSpan,
    since: Timestamp,
}

pub struct Player {
    env: Env,
    surface: Box<dyn Surface>,
    /// The GPU its clips decode on; `None` for the process's (`bsp_decode::process`).
    gpu: Option<Gpu>,
    decode: Option<DecodeThread>,
    state: PlayerState,
    clip: Option<ClipInfo>,
    audio: Option<Arc<Shared>>,
    tracks: Vec<AudioTrack>,
    listening: Listening,
    timeline: Cell<Timeline>,
    /// The rate while playing.
    rate: Rate,
    /// The user's speed; it scales every rate (`rate` module doc).
    speed: Speed,
    generation: u64,
    epoch: u64,
    cursor: usize,
    frames: Frames,
    scrub: Option<Scrub>,
    /// Playing backwards: the sample asked of the decode thread and not yet on screen.
    asked: Option<usize>,
    /// A forward play at this rate that waits for its first picture (`transport`, The first
    /// picture).
    held: Option<Rate>,
    /// Too little of the clip lies ahead at its source ([`Player::set_starved`]).
    starved: bool,
    /// A seek asked for before the clip was described.
    start_at: Option<TimeSpan>,
    /// The GL objects go at the next paint.
    release: bool,
    /// The frame and the pass that asked the surface for that last (`view`, Release).
    released_in: Option<(u64, u64)>,
}

impl Player {
    /// A player that draws through egui's GL context and decodes on the process's GPU.
    pub fn new(env: Env) -> Self {
        Self::with_surface(env, Box::new(GlSurface::default()))
    }

    /// A player that draws through `surface` and decodes on the process's GPU.
    pub fn with_surface(env: Env, surface: Box<dyn Surface>) -> Self {
        Self::build(env, surface, None)
    }

    /// A player that draws through `surface` and decodes on `gpu` (tests: the pattern backend
    /// and its refusals, `bsp_decode::test_support`).
    pub fn with_gpu(env: Env, surface: Box<dyn Surface>, gpu: Gpu) -> Self {
        Self::build(env, surface, Some(gpu))
    }

    fn build(env: Env, surface: Box<dyn Surface>, gpu: Option<Gpu>) -> Self {
        Self {
            env,
            surface,
            gpu,
            decode: None,
            state: PlayerState::Empty,
            clip: None,
            audio: None,
            tracks: Vec::new(),
            listening: Listening::default(),
            timeline: Cell::new(Timeline::new(TimeSpan::ZERO)),
            rate: Rate::Paused,
            speed: Speed::NORMAL,
            generation: 0,
            epoch: 0,
            cursor: 0,
            frames: Frames::new(),
            scrub: None,
            asked: None,
            held: None,
            starved: false,
            start_at: None,
            release: false,
            released_in: None,
        }
    }

    /// Opens the file at `path` in place of the current clip; the first frame shows when it is
    /// decoded.
    pub fn open(&mut self, path: &Path) {
        self.open_source(ClipSource::File(path.to_path_buf()));
    }

    /// Opens `clip` in place of the current clip, like [`Player::open`]: a file, or the bytes of
    /// a clip that is not on this PC ([`ClipSource`]). The decode thread does every read, so a
    /// source that waits for its bytes never holds the UI.
    pub fn open_source(&mut self, clip: ClipSource) {
        self.close();
        let env = &self.env;
        let spawned = DecodeThread::spawn(
            clip,
            env.sound,
            self.gpu.clone(),
            Arc::clone(&env.clock),
            Arc::clone(&env.wake),
        );
        match spawned {
            Ok(decode) => {
                self.decode = Some(decode);
                self.state = PlayerState::Loading;
            }
            Err(error) => {
                tracing::warn!(%error, "player: no decode thread");
                self.state = PlayerState::Failed(FailReason::Decoder);
            }
        }
    }

    /// Closes the clip: the decode thread ends and every frame goes (UM-02).
    pub fn close(&mut self) {
        if let Some(audio) = &self.audio {
            audio.pause();
        }
        self.release |= self.decode.is_some() || self.surface.has_picture();
        self.decode = None;
        self.clip = None;
        self.audio = None;
        self.tracks.clear();
        self.timeline.set(Timeline::new(TimeSpan::ZERO));
        self.rate = Rate::Paused;
        self.generation = 0;
        self.epoch = 0;
        self.cursor = 0;
        self.frames.clear();
        self.scrub = None;
        self.asked = None;
        self.held = None;
        self.starved = false;
        self.start_at = None;
        self.state = PlayerState::Empty;
    }

    pub fn state(&self) -> PlayerState {
        self.state
    }

    /// Whether a play holds the clock and the sound until its first picture is queued
    /// (`transport`, The first picture).
    pub fn waits_for_picture(&self) -> bool {
        self.held.is_some()
    }

    /// Says whether too little of the clip lies ahead of the position at its source: a
    /// forward play holds while it is so (`transport`, A starved source). Whoever sets it
    /// clears it, in a frame of its own: a held play asks for none. A clip that closes clears it
    /// too.
    pub fn set_starved(&mut self, starved: bool) {
        transport::starve(self, starved);
    }

    pub fn clip(&self) -> Option<&ClipInfo> {
        self.clip.as_ref()
    }

    pub fn duration(&self) -> TimeSpan {
        self.clip.as_ref().map_or(TimeSpan::ZERO, |clip| clip.duration)
    }

    /// The playback position now.
    pub fn position(&self) -> TimeSpan {
        let mut timeline = self.timeline.get();
        let position = timeline.read(self.env.clock.now(), self.reading().as_ref());
        self.timeline.set(timeline);
        position
    }

    /// The rate the clip plays at; [`Rate::Paused`] whenever it does not play.
    pub fn rate(&self) -> Rate {
        if self.state == PlayerState::Playing { self.rate } else { Rate::Paused }
    }

    /// The frame on screen.
    pub fn shown(&self) -> Option<Shown> {
        let index = self.frames.shown()?;
        let at = self.video()?.time(index)?;
        Some(Shown { index, at })
    }

    /// When the output last took the mix, on the injected clock; `None` before its first take.
    /// A test that drives the clock waits for this to reach the clock's moment before it draws
    /// (`audio::device`, the null output).
    #[cfg(feature = "test-support")]
    pub fn sound_taken_at(&self) -> Option<Timestamp> {
        self.reading().map(|reading| reading.stamp)
    }

    pub fn tracks(&self) -> &[AudioTrack] {
        &self.tracks
    }

    /// Sets track `track`'s volume, 0 to 1.
    pub fn set_volume(&mut self, track: usize, volume: f32) {
        if let Some(entry) = self.tracks.get_mut(track) {
            entry.volume = volume.clamp(0.0, 1.0);
            self.apply_gain(track);
        }
    }

    pub fn set_muted(&mut self, track: usize, muted: bool) {
        if let Some(entry) = self.tracks.get_mut(track) {
            entry.muted = muted;
            self.apply_gain(track);
        }
    }

    /// What the user hears of the mix (module doc).
    pub fn listening(&self) -> Listening {
        self.listening
    }

    /// Sets the listening level; the open clip's mixer ramps to it at its next buffer.
    pub fn set_listening(&mut self, listening: Listening) {
        self.listening = listening.with_volume(listening.volume);
        self.apply_listening();
    }

    /// The gain the mixer applies after the tracks' mix: the open clip's mixer's, else the one
    /// the next clip's mixer gets.
    pub fn listening_gain(&self) -> f32 {
        self.audio.as_ref().map_or_else(|| self.listening.gain(), |audio| audio.master())
    }

    /// Plays at `rate` from the position (J, K, L; module doc of `transport`): forward from the
    /// beginning once the clip ended, backward not at all from its start. [`Rate::Paused`]
    /// pauses.
    pub fn set_rate(&mut self, rate: Rate) {
        transport::set_rate(self, rate);
    }

    /// The user's speed (`rate` module doc).
    pub fn speed(&self) -> Speed {
        self.speed
    }

    /// Plays at `speed` from now on: a playing clip goes on from its position at the new speed,
    /// at the rate it plays at.
    pub fn set_speed(&mut self, speed: Speed) {
        transport::set_speed(self, speed);
    }

    /// Whether the clip sounds as it plays now: normal play at a speed with sound.
    pub fn sounds(&self) -> bool {
        self.rate().sounds(self.speed)
    }

    /// Normal play from the cursor, with sound; at the end, from the beginning.
    pub fn play(&mut self) {
        self.set_rate(Rate::Forward1);
    }

    /// Stops on the frame on screen; playing backwards, on the frame at the position.
    pub fn pause(&mut self) {
        self.set_rate(Rate::Paused);
    }

    /// Shows exactly the frame at `at`; a playing clip plays on from there at its rate.
    pub fn seek(&mut self, at: TimeSpan) {
        let Some(video) = self.video() else {
            if self.state == PlayerState::Loading {
                self.start_at = Some(at);
            }
            return;
        };
        self.scrub = None;
        match self.state {
            PlayerState::Playing => transport::seek_playing(self, at, &video),
            PlayerState::Ready | PlayerState::Ended => {
                self.state = PlayerState::Ready;
                self.set_position(at);
                self.cursor = video.sample_at(at);
                self.request(at, true, &video);
            }
            PlayerState::Empty | PlayerState::Loading | PlayerState::Failed(_) => {}
        }
    }

    /// Follows a dragged playhead: the keyframe before `at` at once, the exact frame once the
    /// pointer rests for [`REST`]. Pauses a playing clip.
    pub fn scrub(&mut self, at: TimeSpan) {
        self.pause();
        let Some(video) = self.paused_video() else { return };
        self.set_position(at);
        self.cursor = video.sample_at(at);
        if self.frames.held(self.cursor).is_some() {
            // The exact frame is at hand: no keyframe first, no rest to wait for.
            self.show_sample(self.cursor, true);
            self.scrub = None;
            return;
        }
        self.request(at, false, &video);
        self.scrub = Some(Scrub { at, since: self.env.clock.now() });
    }

    /// Steps `delta` frames from the cursor (negative: back). Pauses a playing clip.
    pub fn step(&mut self, delta: i32) {
        self.pause();
        let Some(video) = self.paused_video() else { return };
        self.scrub = None;
        let (Step::Hit(target) | Step::Miss(target)) = self.frames.step(self.cursor, delta, &video)
        else {
            return;
        };
        self.cursor = target;
        self.set_position(video.time(target).unwrap_or(TimeSpan::ZERO));
        self.show_sample(target, true);
    }

    /// Draws the frame on screen into `rect`, as large as the clip's aspect allows and centred;
    /// nothing outside the frame is painted. Asks for the next repaint while playing.
    pub fn show(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        view::show(self, ui, rect);
    }

    /// Takes what the decode thread sent and moves the clock on; [`Player::show`] calls it.
    /// Call it on frames that do not draw the player.
    pub fn update(&mut self) {
        let received = inbox::receive(self);
        let released = transport::release(self);
        let consumed = self.state == PlayerState::Playing && inbox::advance(self);
        if let Some(scrub) = self.scrub
            && self.env.clock.now().since(scrub.since) >= REST
        {
            self.scrub = None;
            if let Some(video) = self.paused_video() {
                self.request(scrub.at, true, &video);
            }
        }
        if (received || released || consumed)
            && let Some(decode) = &self.decode
        {
            decode.unpark();
        }
        // After the read of the clock and the sound: the null output's take never meets it.
        #[cfg(feature = "test-support")]
        if let Some(audio) = &self.audio {
            audio.null_look(&self.env.wake);
        }
    }

    fn video(&self) -> Option<Arc<VideoIndex>> {
        self.clip.as_ref().map(|clip| Arc::clone(&clip.index))
    }

    /// The video index once the player is paused on a clip; an ended clip counts as paused.
    fn paused_video(&mut self) -> Option<Arc<VideoIndex>> {
        if !matches!(self.state, PlayerState::Ready | PlayerState::Ended) {
            return None;
        }
        self.state = PlayerState::Ready;
        self.video()
    }

    fn reading(&self) -> Option<AudioReading> {
        self.audio.as_ref().and_then(|audio| audio.reading())
    }

    fn set_position(&self, at: TimeSpan) {
        let mut timeline = self.timeline.get();
        timeline.seek(at, self.env.clock.now(), self.epoch);
        self.timeline.set(timeline);
    }

    fn apply_gain(&self, track: usize) {
        let entry = self.tracks.get(track);
        if let (Some(audio), Some(entry)) = (&self.audio, entry)
            && let Some(slot) = entry.info.slot
        {
            audio.set_gain(slot, gain(entry.volume, entry.muted));
        }
    }

    fn apply_listening(&self) {
        if let Some(audio) = &self.audio {
            audio.set_master(self.listening.gain());
        }
    }

    fn send(&self, command: Command) {
        if let Some(decode) = &self.decode {
            decode.send(command);
        }
    }

    /// Paused: shows the frame for `at` (`exact` false: the keyframe before it).
    fn request(&mut self, at: TimeSpan, exact: bool, video: &VideoIndex) {
        if let Some(plan) = video.plan(at, exact) {
            self.show_sample(plan.target, exact);
        }
    }

    /// Paused: shows sample `target`, from the ring or from the decode thread.
    fn show_sample(&mut self, target: usize, exact: bool) {
        if self.frames.shown() == Some(target) {
            return;
        }
        if let Some(picture) = self.frames.held(target).cloned() {
            self.frames.show(target, picture);
            return;
        }
        self.generation += 1;
        self.send(Command::Show { generation: self.generation, target, exact });
    }
}

//! [`Core`]: the player without its picture's way to the screen: what it plays, where it stands and
//! what shows next. Its owner moves it on with `super::turn` (`super::pump`, or the interface under
//! a test's clock); no method waits for anything.
//!
//! - **State.** [`PlayerState`]: empty, loading (until the clip is described and its first frame
//!   decoded), ready (paused), playing (at a [`Rate`], `transport`), ended (paused at the end) or
//!   failed with a reason.
//! - **The cursor** is the sample the player stands on: the target of the last seek or step. Steps
//!   count from it, so quick steps add up even before their frames arrive.
//! - **Generations.** Every seek, play and pause starts a generation; frames of an older one are
//!   dropped on arrival, so no stale frame ever reaches the screen.
//! - **Audio tracks** keep their volume and mute per clip; the caller restores the user's
//!   preference after the clip opened (the tracks appear with it).
//! - **The listening level** ([`Listening`]) and **the speed** ([`Speed`]) belong to the player,
//!   not the clip: they stay across [`Core::close`] and [`Core::open`]; the level goes to each
//!   clip's mixer as it opens, the speed to each sound segment as it starts.

use std::cell::Cell;
use std::sync::Arc;

use bsp_decode::Gpu;
use bsp_model::time::{TimeSpan, Timestamp};

use super::beside::Followers;
use super::frames::Frames;
use super::rest::{self, Rest};
use super::turn::{Glance, Marks, News, Word};
use super::{Env, beside, transport, turn};
use crate::audio::gain;
use crate::audio::shared::Shared;
use crate::clock::{AudioReading, Timeline};
use crate::decode::{ClipSource, Command, DecodeThread, Wake};
use crate::rate::{Rate, Speed};
use crate::seek::VideoIndex;
use crate::share::Share;
use crate::state::{AudioTrack, ClipInfo, FailReason, Listening, PlayerState, Shown};
use crate::step_ring::Step;

/// How long the pointer rests on a scrub position before the exact frame is decoded. Our budget:
/// above the 100 ms between two pointer moves of a slow drag.
pub const REST: TimeSpan = TimeSpan::from_millis(120);

/// A forward play that waits for its first picture (`transport`, The first picture).
#[derive(Clone, Copy, Debug)]
pub(super) struct Held {
    pub(super) rate: Rate,
    /// It is on its way to the screen.
    pub(super) first: Option<usize>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Scrub {
    pub(super) at: TimeSpan,
    pub(super) since: Timestamp,
}

pub(super) struct Core {
    pub(super) env: Env,
    /// The GPU its clips decode on; `None` for the process's (`bsp_decode::open`).
    pub(super) gpu: Option<Gpu>,
    pub(super) decode: Option<DecodeThread>,
    pub(super) state: PlayerState,
    pub(super) clip: Option<Arc<ClipInfo>>,
    pub(super) audio: Option<Arc<Shared>>,
    pub(super) tracks: Vec<AudioTrack>,
    pub(super) listening: Listening,
    pub(super) timeline: Cell<Timeline>,
    /// The rate while playing.
    pub(super) rate: Rate,
    /// The user's speed; it scales every rate (`rate` module doc).
    pub(super) speed: Speed,
    pub(super) generation: u64,
    pub(super) epoch: u64,
    pub(super) cursor: usize,
    pub(super) frames: Frames,
    pub(super) scrub: Option<Scrub>,
    /// Playing backwards: the sample asked of the decode thread and not yet on screen.
    pub(super) asked: Option<usize>,
    pub(super) held: Option<Held>,
    /// Too little of the clip lies ahead at its source (`Player::set_starved`).
    pub(super) starved: bool,
    /// A seek asked for before the clip was described.
    pub(super) start_at: Option<TimeSpan>,
    /// Where a forward play ends before the clip does ([`Core::set_stop`]).
    pub(super) stop_at: Option<TimeSpan>,
    /// Counts the clips opened and closed: whoever drove an older one hears that it is over.
    pub(super) clip_number: u64,
    /// Whether the decoder and the pictures are there (`super::rest`).
    pub(super) rest: Rest,
    /// The place for its decoder.
    pub(super) share: Share,
    /// How often the device was lost since a picture showed.
    pub(super) losses: u32,
    /// When the player tries it with another one by itself.
    pub(super) tries_at: Option<Timestamp>,
    /// Nobody sees the player.
    pub(super) is_unseen: bool,
    /// Its clip failed while it played ([`rest::fail`]).
    pub(super) broke_off: bool,
    /// How often the position jumped.
    pub(super) jumps: u64,
    pub(super) followers: Followers,
    pub(super) news: News,
}

impl Core {
    pub(super) fn new(env: Env, gpu: Option<Gpu>) -> Self {
        Self {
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
            stop_at: None,
            clip_number: 0,
            rest: Rest::No,
            share: env.decoder.share(),
            losses: 0,
            tries_at: None,
            is_unseen: false,
            broke_off: false,
            jumps: 0,
            followers: Followers::default(),
            news: News::default(),
            env,
        }
    }

    /// Opens `clip` in place of the current one ([`ClipSource`]). The decode thread does every read, so
    /// a source that waits for its bytes holds nobody else; `wake` hears when it has a result. While another
    /// player has the place for a decoder it opens without a picture.
    pub(super) fn open(&mut self, clip: ClipSource, wake: Wake) {
        self.close();
        self.share = self.share.for_clip(Arc::clone(&wake));
        self.share.takes_if_free();
        let env = &self.env;
        let gpu = (self.gpu.clone(), self.share.clone());
        let spawned = DecodeThread::spawn(clip, env.sound, gpu, Arc::clone(&env.clock), wake);
        match spawned {
            Ok(decode) => {
                self.decode = Some(decode);
                self.state = PlayerState::Loading;
                rest::follow(self);
            }
            Err(error) => {
                tracing::warn!(%error, "player: no decode thread");
                rest::fail(self, FailReason::Decoder);
            }
        }
    }

    /// Closes the clip: the decode thread ends and every frame goes (UM-02).
    pub(super) fn close(&mut self) {
        self.clip_number += 1;
        if let Some(audio) = &self.audio {
            audio.pause();
        }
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
        self.stop_at = None;
        self.rest = Rest::No;
        (self.losses, self.tries_at) = (0, None);
        self.broke_off = false;
        self.state = PlayerState::Empty;
        beside::part(self);
    }

    pub(super) fn state(&self) -> PlayerState {
        self.state
    }

    /// Whether a play holds the clock and the sound until its first picture is on the screen
    /// (`transport`, The first picture).
    pub(super) fn waits_for_picture(&self) -> bool {
        self.held.is_some()
    }

    /// Says whether too little of the clip lies ahead of the position at its source: a
    /// forward play holds while it is so (`transport`, A starved source). Whoever sets it
    /// clears it, in a frame of its own: a held play asks for none. A clip that closes clears it
    /// too.
    pub(super) fn set_starved(&mut self, starved: bool) {
        transport::starve(self, starved);
    }

    pub(super) fn is_starved(&self) -> bool {
        self.starved
    }

    pub(super) fn clip(&self) -> Option<&Arc<ClipInfo>> {
        self.clip.as_ref()
    }

    pub(super) fn duration(&self) -> TimeSpan {
        self.clip.as_ref().map_or(TimeSpan::ZERO, |clip| clip.duration)
    }

    /// The playback position now.
    pub(super) fn position(&self) -> TimeSpan {
        let mut timeline = self.timeline.get();
        let position = timeline.read(self.env.clock.now(), self.reading().as_ref());
        self.timeline.set(timeline);
        position
    }

    /// How often the position jumped, over and over from nothing.
    pub(super) fn jumps(&self) -> u32 {
        #[expect(clippy::cast_possible_truncation, reason = "it only has to be another one")]
        let jumps = self.jumps as u32;
        jumps
    }

    /// The rate the clip plays at; [`Rate::Paused`] whenever it does not play.
    pub(super) fn rate(&self) -> Rate {
        if self.state == PlayerState::Playing { self.rate } else { Rate::Paused }
    }

    /// Whether it stands, and what it stands on is on the screen.
    pub(super) fn is_at_rest(&self) -> bool {
        matches!(self.state, PlayerState::Ready | PlayerState::Ended)
            && self.scrub.is_none()
            && self.frames.accepted() == Some(self.cursor)
    }

    /// The frame on screen.
    pub(super) fn shown(&self) -> Option<Shown> {
        let index = self.frames.accepted()?;
        let at = self.video()?.time(index)?;
        Some(Shown { index, at })
    }

    /// When the output last took the mix of the segment the clock follows, on the injected clock;
    /// `None` before its first take of it. Its takes before that move no position: the output runs
    /// before the segment of a play begins, and the position stands until then.
    /// A test that drives the clock waits for this to reach the clock's moment before it draws
    /// (`audio::device`, the null output).
    #[cfg(feature = "test-support")]
    pub(super) fn sound_taken_at(&self) -> Option<Timestamp> {
        self.reading().filter(|reading| reading.epoch == self.epoch).map(|reading| reading.stamp)
    }

    pub(super) fn tracks(&self) -> &[AudioTrack] {
        &self.tracks
    }

    /// Sets track `track`'s volume, 0 to 1.
    pub(super) fn set_volume(&mut self, track: usize, volume: f32) {
        if let Some(entry) = self.tracks.get_mut(track) {
            entry.volume = volume.clamp(0.0, 1.0);
            self.apply_gain(track);
        }
    }

    pub(super) fn set_muted(&mut self, track: usize, muted: bool) {
        if let Some(entry) = self.tracks.get_mut(track) {
            entry.muted = muted;
            self.apply_gain(track);
        }
    }

    /// What the user hears of the mix (module doc).
    pub(super) fn listening(&self) -> Listening {
        self.listening
    }

    /// Sets the listening level; the open clip's mixer ramps to it at its next buffer.
    pub(super) fn set_listening(&mut self, listening: Listening) {
        self.listening = listening.with_volume(listening.volume);
        self.apply_listening();
    }

    /// The gain the mixer applies after the tracks' mix: the open clip's mixer's, else the one
    /// the next clip's mixer gets.
    pub(super) fn listening_gain(&self) -> f32 {
        self.audio.as_ref().map_or_else(|| self.listening.gain(), |audio| audio.master())
    }

    /// Plays at `rate` from the position (J, K, L; module doc of `transport`): forward from the
    /// beginning once the clip ended, backward not at all from its start. [`Rate::Paused`]
    /// pauses.
    pub(super) fn set_rate(&mut self, rate: Rate) {
        transport::set_rate(self, rate);
    }

    /// The user's speed (`rate` module doc).
    pub(super) fn speed(&self) -> Speed {
        self.speed
    }

    /// Plays at `speed` from now on: a playing clip goes on from its position at the new speed,
    /// at the rate it plays at.
    pub(super) fn set_speed(&mut self, speed: Speed) {
        transport::set_speed(self, speed);
    }

    /// Whether the clip sounds as it plays now: normal play at a speed with sound.
    pub(super) fn sounds(&self) -> bool {
        self.rate().sounds(self.speed)
    }

    /// Normal play from the cursor, with sound; at the end, from the beginning.
    pub(super) fn play(&mut self) {
        self.set_rate(Rate::Forward1);
    }

    /// Stops on the frame on screen; playing backwards, on the frame at the position.
    pub(super) fn pause(&mut self) {
        self.set_rate(Rate::Paused);
    }

    /// Shows exactly the frame at `at`; a playing clip plays on from there at its rate.
    pub(super) fn seek(&mut self, at: TimeSpan) {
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
                if self.frames.chosen() != Some(self.cursor) {
                    self.frames.unchoose();
                }
                self.request(at, true, &video);
            }
            PlayerState::Empty | PlayerState::Loading | PlayerState::Failed(_) => {}
        }
    }

    /// Follows a dragged playhead: the keyframe before `at` at once, the exact frame once the
    /// pointer rests for [`REST`]. Pauses a playing clip.
    pub(super) fn scrub(&mut self, at: TimeSpan) {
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
    pub(super) fn step(&mut self, delta: i32) {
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

    /// Whether the clip that had `number` is still the open one.
    pub(super) fn holds(&self, number: u64) -> bool {
        self.clip_number == number
    }

    pub(super) fn clip_number(&self) -> u64 {
        self.clip_number
    }

    /// A frame of the interface begins: it hears again of what changes from now on.
    pub(super) fn look(&mut self) {
        rest::follow(self);
        let over = self.shown().map(|shown| shown.at);
        self.news.look((Glance::of(self), self.position()), turn::head(self), over);
    }

    /// Has the interface hear of these `marks` while playing, or of every picture. Whether that is sooner than
    /// whoever moves the player on knows of.
    pub(super) fn watch(&mut self, marks: Option<Marks>) -> bool {
        if self.news.marks == marks {
            return false;
        }
        let before = turn::next_turn(self);
        self.news.watch(marks);
        let next = turn::next_turn(self);
        next.is_some_and(|next| before.is_none_or(|before| next < before))
            || self.news.is_new(Glance::of(self))
    }

    /// Has a forward play end at `at`, as at the clip's end; none lets it play to that.
    pub(super) fn set_stop(&mut self, at: Option<TimeSpan>) {
        self.stop_at = at;
    }

    /// Where a forward play ends.
    pub(super) fn stop_at(&self) -> Option<TimeSpan> {
        self.stop_at
    }

    /// Whether anybody sees the player. Unseen its sound plays on, and no picture is decoded for it.
    pub(super) fn set_unseen(&mut self, is_unseen: bool) {
        self.is_unseen = is_unseen;
    }

    pub(super) fn is_unseen(&self) -> bool {
        self.is_unseen
    }

    /// Whether the decoder is gone (`super::rest`).
    pub(super) fn is_resting(&self) -> bool {
        self.rest != Rest::No
    }

    /// Whether the picture chosen with this `number` for the clip with that one is still to be shown.
    pub(super) fn wants(&self, clip: u64, number: u64) -> bool {
        self.holds(clip) && self.frames.wants(number)
    }

    /// [`Self::accept`], if `clip` is still the open one.
    pub(super) fn accepted(&mut self, clip: u64, index: usize) -> Word {
        if self.holds(clip) { self.accept(index) } else { Word::Nothing }
    }

    /// The desktop took frame `index`: the interface may name it from now on. What it has to hear of it.
    pub(super) fn accept(&mut self, index: usize) -> Word {
        self.losses = 0;
        self.frames.accept(index);
        transport::release(self);
        beside::tell(self);
        turn::took(self)
    }

    /// Up to where pictures show for a forward play at `position`: the one at the stop is no part of it
    /// any more.
    pub(super) fn due_by(&self, position: TimeSpan) -> TimeSpan {
        const LEAST: TimeSpan = TimeSpan::from_hns(1);
        self.stop_at.map_or(position, |stop| position.min(stop - LEAST))
    }

    pub(super) fn video(&self) -> Option<Arc<VideoIndex>> {
        self.clip.as_ref().map(|clip| Arc::clone(&clip.index))
    }

    /// The video index once the player is paused on a clip; an ended clip counts as paused.
    pub(super) fn paused_video(&mut self) -> Option<Arc<VideoIndex>> {
        if !matches!(self.state, PlayerState::Ready | PlayerState::Ended) {
            return None;
        }
        self.state = PlayerState::Ready;
        self.video()
    }

    pub(super) fn reading(&self) -> Option<AudioReading> {
        self.audio.as_ref().and_then(|audio| audio.reading())
    }

    pub(super) fn set_position(&mut self, at: TimeSpan) {
        self.jumps += 1;
        let mut timeline = self.timeline.get();
        timeline.seek(at, self.env.clock.now(), self.epoch);
        self.timeline.set(timeline);
    }

    pub(super) fn apply_gain(&self, track: usize) {
        let entry = self.tracks.get(track);
        if let (Some(audio), Some(entry)) = (&self.audio, entry)
            && let Some(slot) = entry.info.slot
        {
            audio.set_gain(slot, gain(entry.volume, entry.muted));
        }
    }

    pub(super) fn apply_listening(&self) {
        if let Some(audio) = &self.audio {
            audio.set_master(self.listening.gain());
        }
    }

    pub(super) fn send(&self, command: Command) {
        if let Some(decode) = &self.decode {
            decode.send(command);
        }
    }

    /// Paused: shows the frame for `at` (`exact` false: the keyframe before it).
    pub(super) fn request(&mut self, at: TimeSpan, exact: bool, video: &VideoIndex) {
        if let Some(plan) = video.plan(at, exact) {
            self.show_sample(plan.target, exact);
        }
    }

    /// Paused: shows sample `target`, from the ring or from the decode thread.
    pub(super) fn show_sample(&mut self, target: usize, exact: bool) {
        if self.is_resting() || self.frames.chosen() == Some(target) {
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

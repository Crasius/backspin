//! [`Player`]: the facade the editor and the library drive. Every method returns at once; the
//! decode thread does the work, and the pictures reach the screen without the interface.
//!
//! - **Whose thread.** An open clip has a thread of its own (`pump`) that follows the clock, shows each
//!   picture when it is due and ends the play. The interface tells it what the user wants and draws the
//!   place the film stands in ([`Player::show`]); it need not draw again for a new picture.
//! - **What the interface sees** ([`Player::state`], [`Player::clip`], [`Player::shown`] and the like) is
//!   the player as it was when the frame began ([`Player::update`]) or at the last command, so a frame of
//!   the interface sees one player from its top to its bottom. The position alone runs on.
//! - **News** (`core`). The interface is woken for another state and for the first picture, and while the
//!   clip plays as often as it says ([`Player::watch`]). What changed since its frame began counts,
//!   commands too: what the frame drew before them is old.
//! - **One place for a decoder** (`crate::share`). What the user does to a clip takes it from the player that
//!   has it ([`Player::take_over`]), which stands still by itself then; what opens or moves a clip without the
//!   user ([`Player::open`], [`Player::bring`]) takes it only while nobody has it. What the user began and what
//!   is still to come of it is wanted for as long as [`Player::holds`] says so.
//! - **Videos over the clip** follow it on threads of their own (`beside`).
//! - **By hand** (`Player::with_surface`): under a test's clock no thread runs. The interface moves the
//!   same `core` on and asks for the frame at which the next picture is due.

mod beside;
mod core;
mod env;
mod frames;
mod head;
mod inbox;
mod pump;
mod rest;
mod reverse;
#[cfg(test)]
mod tests;
mod transport;
mod turn;
mod view;

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bsp_decode::Gpu;
use bsp_model::time::TimeSpan;
#[cfg(feature = "test-support")]
use bsp_model::time::Timestamp;
use egui::{CornerRadius, Rect, Ui};
use ui_shell::film::{Film, Place};

use self::core::Core;
pub use self::core::REST;
use crate::decode::ClipSource;
use crate::rate::{Rate, Speed};
use crate::share::Turn;
use crate::state::{AudioTrack, ClipInfo, FailReason, Listening, PlayerState, Shown};
#[cfg(feature = "test-support")]
use crate::surface::Surface;
pub use beside::{Beside, Film as FilmBeside};
pub use env::Env;
pub use head::Head;
pub use turn::Marks;

/// A clip player (module doc).
pub struct Player {
    core: Arc<Mutex<Core>>,
    way: Way,
    seen: Seen,
}

/// How the pictures reach the screen.
enum Way {
    /// On the clip's own thread.
    Film(Film),
    #[cfg(feature = "test-support")]
    ByHand(view::ByHand),
}

/// The player as the interface sees it (module doc).
struct Seen {
    state: PlayerState,
    clip: Option<Arc<ClipInfo>>,
    tracks: Vec<AudioTrack>,
    is_held: bool,
    is_at_rest: bool,
    position: TimeSpan,
    jumps: u32,
    shown: Option<Shown>,
    rate: Rate,
    speed: Speed,
    listening: Listening,
}

impl Player {
    /// A player whose film stands at `place` in the window, decoding on the process's GPUs
    /// (`bsp_decode::open`). Where no test holds the hardware (feature `test-support`) it runs by
    /// hand and shows nothing.
    pub fn new(env: Env, place: Place) -> Self {
        #[cfg(feature = "test-support")]
        if !bsp_decode::test_support::is_hardware_held() {
            return Self::with_surface(env, Box::new(crate::surface::Nowhere));
        }
        Self::build(env, None, Way::Film(Film::new(place)))
    }

    /// A player by hand (module doc) whose pictures go to `surface`.
    #[cfg(feature = "test-support")]
    pub fn with_surface(env: Env, surface: Box<dyn Surface>) -> Self {
        Self::build(env, None, Way::ByHand(view::ByHand::new(surface)))
    }

    /// [`Player::with_surface`], decoding on `gpu`: the pattern backend and its refusals
    /// (`bsp_decode::test_support`).
    #[cfg(feature = "test-support")]
    pub fn with_gpu(env: Env, surface: Box<dyn Surface>, gpu: Gpu) -> Self {
        Self::build(env, Some(gpu), Way::ByHand(view::ByHand::new(surface)))
    }

    fn build(env: Env, gpu: Option<Gpu>, way: Way) -> Self {
        let core = Core::new(env, gpu);
        let seen = Seen::of(&core);
        Self { core: Arc::new(Mutex::new(core)), way, seen }
    }

    /// The user wants this one's pictures: it has the place for a decoder from now on, and the player that had
    /// it stands still at its last picture. What they began now is wanted for as long as that [`Turn`] holds.
    pub fn take_over(&mut self) -> Turn {
        // The bell of the other one is no business of this one's lock.
        let share = lock(&self.core).share.clone();
        let turn = share.takes();
        if lock(&self.core).is_resting() {
            self.command(rest::show_up);
        }
        turn
    }

    /// Whether the place is this one's since it was given out for `turn`: nobody did something with another
    /// player since.
    pub fn holds(&self, turn: Turn) -> bool {
        lock(&self.core).share.holds(turn)
    }

    /// Whether the place is this one's, which it is from now on when it was nobody's.
    fn has_place(&self) -> bool {
        lock(&self.core).share.takes_if_free()
    }

    /// Opens the file at `path` in place of the current clip; the first frame shows when it is
    /// decoded, once the place for a decoder is this one's.
    pub fn open(&mut self, path: &Path) {
        self.open_source(ClipSource::File(path.to_path_buf()));
    }

    /// Opens `clip` in place of the current clip, like [`Player::open`]: a file, or the bytes of
    /// a clip that is not on this PC ([`ClipSource`]).
    pub fn open_source(&mut self, clip: ClipSource) {
        match &self.way {
            Way::Film(film) => {
                if let Err(error) = pump::start(&self.core, film, clip) {
                    tracing::warn!(%error, "player: nothing to show the clip with");
                    rest::fail(&mut lock(&self.core), FailReason::Decoder);
                }
            }
            #[cfg(feature = "test-support")]
            Way::ByHand(_) => {
                let mut core = lock(&self.core);
                let wake = Arc::clone(&core.env.wake);
                core.open(clip, wake);
            }
        }
        self.look();
    }

    /// Closes the clip: nothing of it shows from now on, its threads end by themselves and every frame
    /// goes with them (UM-02).
    pub fn close(&mut self) {
        self.command(|core| {
            core.close();
            core.share.gives_back();
        });
        match &mut self.way {
            Way::Film(film) => film.clear(),
            #[cfg(feature = "test-support")]
            Way::ByHand(hand) => hand.clear(),
        }
    }

    pub fn state(&self) -> PlayerState {
        self.seen.state
    }

    /// Whether its clip failed while it played, until it opens another one.
    pub fn broke_off(&self) -> bool {
        lock(&self.core).broke_off
    }

    /// Whether a play holds the clock and the sound until its first picture is on the screen
    /// (`transport`, The first picture).
    pub fn waits_for_picture(&self) -> bool {
        self.seen.is_held
    }

    /// Whether it stands, and the exact frame of the position is on the screen: not while a seek or a step is
    /// on its way there, nor under a dragged playhead.
    pub fn is_at_rest(&self) -> bool {
        self.seen.is_at_rest
    }

    /// Says whether too little of the clip lies ahead of the position at its source: a
    /// forward play holds while it is so (`transport`, A starved source). Whoever sets it
    /// clears it. A clip that closes clears it too.
    pub fn set_starved(&mut self, starved: bool) {
        if lock(&self.core).is_starved() != starved {
            self.command(|core| core.set_starved(starved));
        }
    }

    pub fn clip(&self) -> Option<&ClipInfo> {
        self.seen.clip.as_deref()
    }

    pub fn duration(&self) -> TimeSpan {
        self.clip().map_or(TimeSpan::ZERO, |clip| clip.duration)
    }

    /// The playback position now.
    pub fn position(&self) -> TimeSpan {
        lock(&self.core).position()
    }

    /// The position when the frame began, or at the last command: the same for all that is drawn with it.
    pub fn position_seen(&self) -> TimeSpan {
        self.seen.position
    }

    /// How often the position had jumped then: a seek, a step, a drag. Whoever sees another number than before
    /// knows that nothing between the two places played.
    pub fn jumps(&self) -> u32 {
        self.seen.jumps
    }

    /// The rate the clip plays at; [`Rate::Paused`] whenever it does not play.
    pub fn rate(&self) -> Rate {
        self.seen.rate
    }

    /// The frame on screen: the desktop took it. One that is due and still waits for that is not it, and
    /// neither is one the window cannot draw (`ui_shell::film`).
    pub fn shown(&self) -> Option<Shown> {
        self.seen.shown
    }

    /// When the output last took the mix of what plays now, on the injected clock; `None` before its
    /// first take of it.
    /// A test that drives the clock waits for this to reach the clock's moment before it draws
    /// (`audio::device`, the null output).
    #[cfg(feature = "test-support")]
    pub fn sound_taken_at(&self) -> Option<Timestamp> {
        lock(&self.core).sound_taken_at()
    }

    pub fn tracks(&self) -> &[AudioTrack] {
        &self.seen.tracks
    }

    /// Sets track `track`'s volume, 0 to 1.
    pub fn set_volume(&mut self, track: usize, volume: f32) {
        self.command(|core| core.set_volume(track, volume));
    }

    pub fn set_muted(&mut self, track: usize, muted: bool) {
        self.command(|core| core.set_muted(track, muted));
    }

    /// What the user hears of the mix (`core`).
    pub fn listening(&self) -> Listening {
        self.seen.listening
    }

    /// Sets the listening level; the open clip's mixer ramps to it at its next buffer.
    pub fn set_listening(&mut self, listening: Listening) {
        self.command(|core| core.set_listening(listening));
    }

    /// The gain the mixer applies after the tracks' mix: the open clip's mixer's, else the one
    /// the next clip's mixer gets.
    pub fn listening_gain(&self) -> f32 {
        lock(&self.core).listening_gain()
    }

    /// Plays at `rate` from the position (J, K, L; module doc of `transport`): forward from the
    /// beginning once the clip ended, backward not at all from its start. [`Rate::Paused`]
    /// pauses.
    pub fn set_rate(&mut self, rate: Rate) {
        if rate != Rate::Paused {
            self.take_over();
        }
        self.command(|core| core.set_rate(rate));
    }

    /// The user's speed (`rate` module doc).
    pub fn speed(&self) -> Speed {
        self.seen.speed
    }

    /// Plays at `speed` from now on: a playing clip goes on from its position at the new speed,
    /// at the rate it plays at.
    pub fn set_speed(&mut self, speed: Speed) {
        self.command(|core| core.set_speed(speed));
    }

    /// Whether the clip sounds as it plays now: normal play at a speed with sound.
    pub fn sounds(&self) -> bool {
        lock(&self.core).sounds()
    }

    /// Normal play from the cursor, with sound; at the end, from the beginning.
    pub fn play(&mut self) {
        self.take_over();
        self.command(Core::play);
    }

    /// Stops on the frame on screen; playing backwards, on the frame at the position.
    pub fn pause(&mut self) {
        self.command(Core::pause);
    }

    /// Shows exactly the frame at `at`; a playing clip plays on from there at its rate.
    pub fn seek(&mut self, at: TimeSpan) {
        self.take_over();
        self.bring(at);
    }

    /// The same without the user: while another player has the place, the picture comes once that is this one's.
    pub fn bring(&mut self, at: TimeSpan) {
        self.command(|core| core.seek(at));
    }

    /// Follows a dragged playhead: the keyframe before `at` at once, the exact frame once the
    /// pointer rests for [`REST`]. Pauses a playing clip.
    pub fn scrub(&mut self, at: TimeSpan) {
        self.take_over();
        self.command(|core| core.scrub(at));
    }

    /// Steps `delta` frames from the cursor (negative: back). Pauses a playing clip.
    pub fn step(&mut self, delta: i32) {
        self.take_over();
        self.command(|core| core.step(delta));
    }

    /// Has a forward play end at `at` ([`PlayerState::Ended`]) as at the clip's end, whether or not the
    /// interface draws then; none lets it play to that. A clip that closes forgets it.
    pub fn set_stop(&mut self, at: Option<TimeSpan>) {
        if lock(&self.core).stop_at() != at {
            self.command(|core| core.set_stop(at));
        }
    }

    /// How often the interface draws while the clip plays: at these `marks`, or with every picture for
    /// what stands over it (`None`, as a player starts).
    pub fn watch(&mut self, marks: Option<Marks>) {
        if lock(&self.core).watch(marks) {
            self.ring();
        }
    }

    /// The playhead, for what follows it on the page.
    pub fn head(&self) -> Head {
        Head::of(&self.core)
    }

    /// Whether it has a decoder now.
    #[cfg(feature = "test-support")]
    pub fn has_decoder(&self) -> bool {
        lock(&self.core).share.has_decoder()
    }

    /// What [`Self::watch`] was told last.
    #[cfg(feature = "test-support")]
    pub fn watched(&self) -> Option<Marks> {
        lock(&self.core).news.marks.clone()
    }

    /// Whether anybody sees the window. While nobody does the sound plays on, and no picture is made.
    pub fn set_unseen(&mut self, is_unseen: bool) {
        if lock(&self.core).is_unseen() != is_unseen {
            self.command(|core| core.set_unseen(is_unseen));
        }
    }

    /// Lets go of the decoder and every picture until the player is shown again: the window's graphics
    /// device is gone or given back. A clip that plays goes on meanwhile.
    pub fn forget_pictures(&mut self) {
        self.command(rest::rest);
    }

    /// Lays the video `film` over the open clip, whose moments it follows until the clip closes or what this
    /// gives drops.
    ///
    /// # Errors
    ///
    /// Windows has no thread or no event to give.
    pub fn lay(&self, film: FilmBeside) -> std::io::Result<Beside> {
        beside::lay(&self.core, film)
    }

    /// Draws the frame on screen into `rect`, after [`Player::update`] in the same pass, as large as the clip's aspect allows and centred, with
    /// `corners` for a film within the interface; nothing outside the frame is painted.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, corners: CornerRadius) {
        view::show(self, ui, rect, corners);
    }

    /// Sees what the player did since the last frame: the first thing each frame does with it.
    pub fn update(&mut self) {
        #[cfg(feature = "test-support")]
        if let Way::ByHand(hand) = &mut self.way {
            hand.turn(&mut lock(&self.core));
        }
        lock(&self.core).look();
        self.look();
    }

    /// Does `command` and has the clip's thread follow it.
    fn command(&mut self, command: impl FnOnce(&mut Core)) {
        command(&mut lock(&self.core));
        self.ring();
        self.look();
    }

    /// Whoever moves the player on looks at it now.
    fn ring(&self) {
        match &self.way {
            Way::Film(film) => film.ring(),
            #[cfg(feature = "test-support")]
            Way::ByHand(_) => {
                let wake = Arc::clone(&lock(&self.core).env.wake);
                wake();
            }
        }
    }

    fn look(&mut self) {
        self.seen = Seen::of(&lock(&self.core));
        self.seen.shown = self.seen.shown.filter(|_| self.way.is_showing());
    }
}

impl Way {
    /// Whether a picture the desktop took is there to see.
    fn is_showing(&self) -> bool {
        match self {
            Self::Film(film) => film.is_showing(),
            #[cfg(feature = "test-support")]
            Self::ByHand(_) => true,
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // Its thread holds the core too, and ends with the clip.
        self.close();
    }
}

impl Seen {
    fn of(core: &Core) -> Self {
        Self {
            state: core.state(),
            clip: core.clip().cloned(),
            tracks: core.tracks().to_vec(),
            is_held: core.waits_for_picture(),
            is_at_rest: core.is_at_rest(),
            position: core.position(),
            jumps: core.jumps(),
            shown: core.shown(),
            rate: core.rate(),
            speed: core.speed(),
            listening: core.listening(),
        }
    }
}

fn lock(core: &Mutex<Core>) -> MutexGuard<'_, Core> {
    // Whoever panicked inside left a player that stands somewhere; the next command moves it.
    core.lock().unwrap_or_else(PoisonError::into_inner)
}

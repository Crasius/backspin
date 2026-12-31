//! The clip player: plays a clip file inside the app's egui window, for the editor and for the
//! library's hover preview (product: Library, Editor). [`Player`] is the whole interface.
//!
//! # Threads
//! - **The UI thread** owns the [`Player`]: it says what the user wants, sees what the player does and
//!   draws the place of its film. It never opens, reads or decodes anything (RS-DONT-06), and while a
//!   clip plays it draws only for what changes beside the picture ([`Player::watch`]).
//! - **The show thread** (`player::pump`, one per open clip) takes what the decode thread sent, follows
//!   the clock and shows each picture on the film (`ui_shell::film`) when it is due.
//! - **The decode thread** (`decode`, one per open clip) opens the clip from its [`ClipSource`] (a
//!   file on this PC, a byte source the app built for a clip only in the cloud, or two of them for
//!   a clip a platform streams as a picture file and a sound file; the player names no network
//!   code), decodes video on the GPU's own decoder and nowhere else (`bsp_decode`; a clip the GPU
//!   does not take fails with the refusal's sentence, [`FailReason::Video`]), decodes the audio
//!   tracks' AAC into one lock-free ring per track, and opens the output device.
//! - **One decoder for all.** Players that share one ([`OneDecoder`]) hand it on: a clip that has it plays or
//!   stands, the others stand at their last picture without one. One that is stuck in a read holds up nobody
//!   (`share`).
//! - **A film's thread** (`player::beside`, one per video the user laid over the clip) follows the clip and
//!   hands its pictures to the interface, which draws them ([`Player::lay`], `ui_shell::over`).
//! - **A picture** the user laid over the clip follows nothing: a worker of the caller's puts it on the card
//!   ([`lay_picture`]).
//! - **The output callback** (`audio::mixer`, cpal's realtime thread) mixes the rings with each
//!   track's gain and is the clock: what it has handed to the device, minus the device's latency,
//!   is what the user hears (`clock`).
//!
//! # Queues
//! - Player to decode thread: an unbounded channel of commands, one per action of the user; the
//!   thread drains them before it works, so the last seek wins.
//! - Decode thread to player: a channel bounded at 16 outputs; while playing the thread decodes at
//!   most four frames ahead of the due queue and sends a late frame only while the queue holds none.
//!   Nothing is dropped in the channel; the player drops the frames that are late (the newest due
//!   frame shows, `due`) and those of an older command.
//! - Decode thread to callback: one ring of interleaved stereo `f32` per track, 2 s each, filled to
//!   an adaptive target (0.5 s on a calm host, doubled after an underrun, US-08); an empty ring
//!   plays silence and stops the clock with the sound.
//!
//! # Clock
//! The position follows the sound while a clip with sound plays, and the injected
//! [`Clock`](bsp_model::time::Clock) otherwise (no sound, the device failed, the audio ended
//! first). Pause, seek and the end hold it; it never runs backwards while it follows the sound.
//! The show thread sleeps until the next picture is due, and hands it over when the desktop takes one,
//! so the display's rate caps the clip's. Paused, nothing runs (UR-04).
//!
//! # Seek, scrub and step
//! A seek decodes from the keyframe before the target and shows exactly the target (`seek`).
//! Scrubbing shows the keyframe at once and the exact frame once the pointer rests for
//! [`REST`]. Paused, an exact seek also decodes six frames before and three after the target into
//! a step ring (`step_ring`); a step inside the ring needs no decode, one outside it seeks.
//!
//! # Rates (J, K, L)
//! [`Player::set_rate`] takes a [`Rate`]; our budgets (rule `ui`, Player and editor):
//! - **The rates** are one, two and four times, forward and backward; `Paused` is K and
//!   [`Player::play`] is one time forward. [`Rate::shuttle_forward`] and [`Rate::shuttle_back`]
//!   are what L and J do: speed up in their direction, turn round at one time.
//! - **The speed** ([`Speed`], [`Player::set_speed`]): 0.25 to 2 times, the user's choice; it
//!   scales every rate (`rate` module doc). From 0.5 to 2 times normal play sounds at its pitch
//!   through the mixer's time-stretch (`audio::stretch`), below it is silent.
//! - **Sound only at one time forward.** At every other rate the position runs on the injected
//!   clock times the rate and the speed and the output plays nothing (each track keeps its volume
//!   and mute); back at one time the sound leads again, from the position.
//! - **What the user hears** ([`Listening`], [`Player::set_listening`]): a volume and a mute after
//!   the tracks' mix, apart from it (`audio::mixer`).
//! - **Faster forward** decodes as fast as the decoder manages, at most four frames ahead of the
//!   due queue; a frame whose successor is already due is sent only while the UI holds no frame,
//!   the due queue drops what came late, and the decoder jumps to each keyframe the clock passes
//!   before it reaches it. The repaint interval shrinks with the rate down to the display's
//!   refresh.
//! - **A decoder slower than the clip** (normal play included) follows the same two rules: the
//!   picture moves at the rate the decoder allows, the sound plays on, and the frame on screen
//!   trails the clock by less than one GOP plus one keyframe's decode (`decode::video`, Catching
//!   up).
//! - **Backward** shows the position like a backward scrub: the step ring's frames first, at most
//!   one exact request in flight, the keyframe at once when the position enters another GOP; never
//!   a whole GOP decoded and held (`player::reverse`).
//! - **The ends:** backward stops at the start (ready, on the first frame), forward at the end
//!   (ended).
//!
//! # Waveform peaks
//! [`peaks::scan`] decodes a clip's audio tracks once into their loudness per 10 ms, for the
//! editor's audio lanes; it runs on the caller's worker, apart from the decode thread.
//!
//! # Memory
//! A decoded frame is shared between the step ring and the show thread, which draws it into the film's
//! own buffers and lets go (UM-04). It lies in a texture of its clip's pool in video memory, bounded by
//! what the channel, the ring and the lead can hold, and goes back to the pool when its last holder
//! drops. The ring holds ten frames while paused and
//! nothing while playing; the due queue at most the lead plus the ring. Closing a clip (or dropping
//! the player) ends both threads, which drop the file, the decoder, the rings, the device stream and
//! the film's buffers (UM-02). [`Player::forget_pictures`] gives all of the graphics card back and keeps
//! the clip.

mod audio;
mod clock;
mod decode;
mod due;
pub mod peaks;
mod player;
mod rate;
mod render;
mod seek;
mod share;
mod state;
mod step_ring;
mod still;
pub mod stills;
#[cfg(feature = "test-support")]
mod surface;
#[cfg(feature = "test-support")]
pub mod test_support;

bsp_i18n::catalog!("en", "de", "es");

pub use audio::gain;
pub use decode::{ClipSource, FileBytes, Sound, Wake};
pub use player::{Beside, Env, FilmBeside, Head, Marks, Player, REST};
pub use rate::{Rate, Speed};
#[cfg(feature = "test-support")]
pub use render::Samples;
pub use render::{Colour, Picture, SLIVER, contain, fit};
pub use share::{OneDecoder, Turn};
pub use state::{
    AudioTrack, ByteTimes, ClipInfo, FailReason, Listening, PlayerState, Shown, TrackInfo,
};
pub use still::lay_picture;
#[cfg(feature = "test-support")]
pub use surface::{Nowhere, Surface};
pub use ui_shell::film::Place;
pub use ui_shell::over::Over;

//! A clip whose video is not on this PC: the app hands the stage an opener for the clip's copy
//! ([`RemoteClip`]), and the stage plays what it opens ([`Remote`]). The stage links no add-on: an opener
//! gives it a player source and a handle that says how the stream fares. Whoever plays such a clip in a
//! player of its own has the same beside that, and says the same words in its own place.
//!
//! - **Opening** runs on a thread of its own, as it waits on the add-on; the picture says
//!   "Connecting to Backblaze B2…" meanwhile. The thread wakes the UI once its answer is there
//!   ([`open_on_thread`]); the stage asks for no frame to look for it.
//! - **Playing.** While the stream waits for its bytes the picture says "Buffering…"; a stream
//!   that is lost, or an open that failed, shows its sentence and "Try again", which opens the
//!   copy anew (`super::opening::try_again`). The stream wakes the UI when how it fares changes
//!   ([`RemoteStream::fare`]).
//! - **One message** ([`Remote::says`]). A clip on a copy has one layer that says what is wrong,
//!   this one. The player, whose read failed with the stream, draws no state of its own for such a
//!   clip (`super::video`): its words are a file's ("Windows could not read the clip file. Check
//!   the drive", "Show in folder"), and they stood under the stream's own message in Trim. The
//!   stream's sentence says what happened to the copy; a player that failed on a stream that fares
//!   well says so in a copy's words (`unplayable`).
//! - **What is buffered** ([`Buffered`]). A stream that knows which parts of the copy play without
//!   a fetch (the blocks an add-on keeps) says so, and the timeline draws them as a band
//!   (`super::strip`). The stream wakes the UI when they change; the stage asks for no frame for
//!   it. The stream names shares of the copy's bytes; the stage draws each where it plays, by the
//!   player's map of the clip's bytes to its time (`ui_player::ByteTimes`): a byte share drawn as a
//!   time share stood beside its moment wherever the clip's rate is uneven (the band ran ahead of
//!   the playhead with a gap).
//! - **Enough ahead** ([`Ahead`]). A stream that says what is buffered also decides whether
//!   the player may run: below [`LOW`] seconds buffered ahead of the position the play holds,
//!   and it goes on at [`HIGH`] seconds or when the rest of the clip is there
//!   (`ui_player::Player::set_starved`). The picture says "Buffering…" meanwhile. So a seek
//!   into a part that is not there yet, or a line slower than the clip, shows a still picture
//!   that waits and then plays through, not a few frames at a time. It reads the same spans in
//!   time as the band; both numbers are our own.
//! - **What needs the file.** Trim's two saves read the video on this PC, and the user does not
//!   bring it back for them: the stage hands the save to the app (`super::on_copy`).

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use bsp_i18n::{Kept, kept, t, text};
use bsp_model::time::TimeSpan;
use egui::{Align, Color32, Layout, Rect, RichText, Ui, vec2};
use ui_player::{ClipSource, FailReason, Player, PlayerState, Wake};
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self};
use ui_widgets::controls::buttons::Button;

use crate::strips::StripMaker;

/// The plate behind the words (our own).
const PLATE_ALPHA: u8 = 190;

/// How a copy's stream fares, for the words over the picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fare {
    Ready,
    /// The player waits for bytes.
    Buffering,
    /// The stream ended; why, in the user's words.
    Lost(Kept),
}

/// The parts of a copy that play without a fetch (module doc, What is buffered).
#[derive(Clone, Debug, PartialEq)]
pub struct Buffered {
    /// Changes with the spans.
    pub version: u64,
    /// Shares of the copy's bytes from 0 to 1, each a start and an end, in order.
    pub spans: Arc<[(f32, f32)]>,
}

/// Seconds buffered ahead of the position below which a play holds, and at which it goes on
/// (module doc, Enough ahead; our own).
const LOW: f64 = 0.3;
const HIGH: f64 = 2.0;

/// Whether the play waits for the copy (module doc, Enough ahead).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Ahead {
    starved: bool,
}

impl Ahead {
    /// Follows what is `buffered` at share `at` of a clip `seconds` long; whether the play
    /// must wait.
    fn follow(&mut self, buffered: &[(f32, f32)], at: f64, seconds: f64) -> bool {
        let spans = buffered.iter().map(|(from, to)| (f64::from(*from), f64::from(*to)));
        let ends = spans.filter(|(from, to)| (*from..=*to).contains(&at)).map(|(_, to)| to);
        let ahead = ends.fold(0.0, |most, to| f64::max(most, (to - at) * seconds));
        let left = (1.0 - at) * seconds;
        // The end of the clip is enough, however little it is.
        let (low, high) = (LOW.min(left), HIGH.min(left));
        self.starved = if self.starved { ahead < high } else { ahead < low };
        self.starved
    }
}

/// An open stream of a copy (module doc).
pub trait RemoteStream: Send {
    /// How it fares now. The stream wakes the UI after each change; the stage never asks for a
    /// frame to look.
    fn fare(&self) -> Fare;
    /// What of the copy plays without a fetch; `None` for a stream that does not know. The stream
    /// wakes the UI after each change, as for [`Self::fare`].
    fn buffered(&self) -> Option<Buffered> {
        None
    }
    /// Ends the stream; the player closed its clip first.
    fn close(self: Box<Self>);
}

/// What an opener hands over: the player's source and the stream's handle.
pub type Opened = Result<(ClipSource, Box<dyn RemoteStream>), Kept>;

/// Opens a clip's copy; it blocks, so the stage calls it on a thread of its own.
pub type Opener = Arc<dyn Fn() -> Opened + Send + Sync>;

/// A clip only on a copy, as the app hands it to [`super::Editor::open_remote`].
pub struct RemoteClip {
    /// Where the copy is ("Backblaze B2").
    pub label: Kept,
    pub open: Opener,
    /// Makes the clip's timeline strip from the copy when none was kept (`crate::strips`).
    pub strip: Option<StripMaker>,
}

enum Phase {
    Connecting(Receiver<Opened>),
    Playing(Box<dyn RemoteStream>),
    Failed(Kept),
}

/// What is said of a copy that does not play right now, in the user's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Says {
    Waits(String),
    /// [`Remote::try_again`] opens it anew.
    Fails(String),
}

/// The copy of the clip a player has open (module doc).
pub struct Remote {
    label: Kept,
    open: Opener,
    /// Wakes the UI once an open has its answer.
    wake: Wake,
    strip: Option<StripMaker>,
    phase: Phase,
    ahead: Ahead,
    /// What the stream holds, as shares of the clip's time, and the stream's version of it.
    timed: Option<Buffered>,
    /// Where the clip stands once its copy is open: where "Try again" found it, or where the app
    /// wants it.
    resume: Option<TimeSpan>,
}

/// What the picture says of a copy the player cannot play though its stream fares well
/// (module doc, One message).
fn unplayable(reason: FailReason) -> &'static str {
    match reason {
        FailReason::Missing | FailReason::Locked | FailReason::Unreadable => {
            t!("remote.unread")
        }
        FailReason::Damaged => t!("remote.damaged"),
        FailReason::NoVideo => t!("remote.no_video"),
        FailReason::Unsupported | FailReason::Decoder | FailReason::Video(_) => reason.sentence(),
    }
}

impl Remote {
    /// How often whoever plays it calls [`Self::poll`] while it plays, for the play to hold in time.
    pub const EVERY: TimeSpan = TimeSpan::from_millis(100);

    /// Starts opening `remote`, a clip's copy; `wake` wakes the UI for its answer.
    pub fn start(remote: RemoteClip, wake: Wake) -> Self {
        let RemoteClip { label, open, strip } = remote;
        let phase = connect(&open, &wake);
        let ahead = Ahead::default();
        Self { label, open, wake, strip, phase, ahead, timed: None, resume: None }
    }

    /// What makes the clip's strip from the copy.
    pub(super) fn strip(&self) -> Option<StripMaker> {
        self.strip.clone()
    }

    /// Hands the player what an open brought, and has its play wait for enough of the copy. Whether the player
    /// has the clip since this call.
    pub fn poll(&mut self, player: &mut Player) -> bool {
        if let Phase::Playing(stream) = &self.phase {
            let seconds = player.duration().as_secs_f64();
            // In time once the player knows the clip; nothing is drawn before.
            let held = stream.buffered().zip(player.clip().map(|clip| &clip.byte_times));
            if let Some((held, times)) = held
                && self.timed.as_ref().map(|timed| timed.version) != Some(held.version)
            {
                let timed =
                    |&(from, to): &(f32, f32)| (times.time_share(from), times.time_share(to));
                let spans = held.spans.iter().map(timed).collect();
                self.timed = Some(Buffered { version: held.version, spans });
            }
            if let Some(buffered) = self.timed.as_ref().filter(|_| seconds > 0.0) {
                let at = (player.position().as_secs_f64() / seconds).clamp(0.0, 1.0);
                player.set_starved(self.ahead.follow(&buffered.spans, at, seconds));
            }
            return false;
        }
        let Phase::Connecting(waiting) = &self.phase else { return false };
        self.phase = match waiting.try_recv() {
            Ok(Ok((source, stream))) => {
                player.open_source(source);
                if let Some(at) = self.resume.take() {
                    player.bring(at);
                }
                Phase::Playing(stream)
            }
            Ok(Err(sentence)) => Phase::Failed(sentence),
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Phase::Failed(text!("remote.unopened").into()),
        };
        matches!(self.phase, Phase::Playing(_))
    }

    /// Ends the stream; the player closed its clip first.
    pub fn close(self) {
        if let Phase::Playing(stream) = self.phase {
            stream.close();
        }
    }

    /// What of the copy plays without a fetch, as shares of the clip's time, once it plays.
    pub(super) fn buffered(&self) -> Option<Buffered> {
        match &self.phase {
            Phase::Playing(_) => self.timed.clone(),
            Phase::Connecting(_) | Phase::Failed(_) => None,
        }
    }

    /// What the picture says now; `None` while the copy plays well (module doc, One message). `player` is the
    /// player's state.
    pub fn says(&self, player: PlayerState) -> Option<Says> {
        let buffering = || Some(Says::Waits(t!("remote.buffering").to_owned()));
        match &self.phase {
            Phase::Connecting(_) => Some(Says::Waits(t!("remote.connecting", place = &self.label))),
            Phase::Failed(sentence) => Some(Says::Fails(sentence.said())),
            Phase::Playing(stream) => match (stream.fare(), player) {
                (Fare::Lost(sentence), _) => Some(Says::Fails(sentence.said())),
                (_, PlayerState::Failed(reason)) => {
                    Some(Says::Fails(unplayable(reason).to_owned()))
                }
                (Fare::Buffering, _) => buffering(),
                (Fare::Ready, _) if self.ahead.starved => buffering(),
                (Fare::Ready, _) => None,
            },
        }
    }

    /// The clip stands at `at`: now, or once its copy is open.
    pub(super) fn seek(&mut self, player: &mut Player, at: TimeSpan) {
        match &self.phase {
            Phase::Playing(_) => player.seek(at),
            Phase::Connecting(_) | Phase::Failed(_) => self.resume = Some(at),
        }
    }

    /// "Try again": the copy opens anew and shows the moment the clip stood at.
    pub fn try_again(&mut self, player: &mut Player) {
        let at = player.position();
        self.resume = self.resume.or(Some(at)).filter(|at| *at > TimeSpan::ZERO);
        player.close();
        self.timed = None;
        let old = std::mem::replace(&mut self.phase, connect(&self.open, &self.wake));
        if let Phase::Playing(stream) = old {
            stream.close();
        }
    }
}

/// Wakes the UI when dropped, also while the opener's thread unwinds.
struct WokenLast(Wake);

impl Drop for WokenLast {
    fn drop(&mut self) {
        (self.0)();
    }
}

/// Runs `open` on a thread of its own; its answer comes through the receiver, and then `wake` wakes
/// the UI, also when `open` panicked and the receiver finds its sender gone. An answer nobody
/// takes any more (the clip closed while its copy opened) is a stream nobody would ever close: it
/// is closed here, so its add-on stops fetching the clip (such a stream once went on fetching the
/// whole clip until the app ended).
pub fn open_on_thread(open: &Opener, wake: Wake) -> Result<Receiver<Opened>, Kept> {
    let (answer, waiting) = mpsc::channel();
    let open = Arc::clone(open);
    let started = std::thread::Builder::new().name("remote-open".to_owned()).spawn(move || {
        // Declared before the sender's own binding, so it drops after it.
        let _woken_last = WokenLast(wake);
        let answer = answer;
        if let Err(mpsc::SendError(Ok((source, stream)))) = answer.send(open()) {
            drop(source);
            stream.close();
        }
    });
    started
        .map(|_| waiting)
        .map_err(|error| kept!("remote.unopened_why", error = error.to_string()))
}

fn connect(open: &Opener, wake: &Wake) -> Phase {
    match open_on_thread(open, Arc::clone(wake)) {
        Ok(waiting) => Phase::Connecting(waiting),
        Err(sentence) => Phase::Failed(sentence),
    }
}

/// Draws the copy's state over `picture` (module doc), for a player in the state `player`; whether the user
/// clicked "Try again".
pub(super) fn show(ui: &mut Ui, remote: &Remote, picture: Rect, player: PlayerState) -> bool {
    match remote.says(player) {
        Some(Says::Waits(words)) => plate(ui, picture, (&words, false)),
        Some(Says::Fails(words)) => plate(ui, picture, (&words, true)),
        None => false,
    }
}

/// The words over the picture's upper middle, with "Try again" under a failure; whether it
/// was clicked.
fn plate(ui: &mut Ui, picture: Rect, (words, failed): (&str, bool)) -> bool {
    let size = vec2(picture.width().min(420.0), if failed { 96.0 } else { 44.0 });
    // Above the play disc in the picture's middle, which keeps its own clicks.
    let at = picture.center() - vec2(0.0, (picture.height() / 4.0).max(size.y));
    let plate = Rect::from_center_size(at, size).intersect(picture);
    // The plate is dark in both themes.
    let ink = if failed { theme::DARK.warning } else { theme::DARK.text_primary };
    // Over the player's own chrome, which shows while a clip plays and takes the clicks there.
    let area = egui::Area::new(ui.scope_id().with("remote plate"))
        .order(egui::Order::Foreground)
        .fixed_pos(plate.min)
        .constrain(false);
    area.show(ui.ctx(), |ui| {
        let fill = Color32::from_black_alpha(PLATE_ALPHA);
        ui.painter().rect_filled(plate, tokens::RADIUS_CONTROL, fill);
        ui_widgets::within(ui, plate.shrink(tokens::SPACE_M), |ui| {
            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                ui.label(RichText::new(words).font(TypeRole::Body.font()).color(ink));
                ui.add_space(tokens::SPACE_S);
                failed && Button::secondary(t!("try_again")).show(ui).clicked()
            })
            .inner
        })
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The stage asks for no frame while a copy connects, so an answer without a wake after it
    /// would leave "Connecting…" standing.
    #[test]
    fn an_open_wakes_the_ui_once_its_answer_is_there_also_when_the_opener_panicked() {
        let why = "Private Cloud is switched off.";
        let fails: Opener = Arc::new(move || Err(why.into()));
        let panics: Opener = Arc::new(|| panic!("the opener fails"));
        for (open, expected) in [(fails, Some(why)), (panics, None)] {
            let (woken, wakes) = mpsc::channel();
            let wake: Wake = Arc::new(move || {
                // The test reads the wake below.
                let _test_ended = woken.send(());
            });
            let waiting = open_on_thread(&open, wake).unwrap();
            wakes.recv().unwrap();
            let answer = waiting.try_recv();
            match expected {
                Some(why) => assert!(matches!(answer, Ok(Err(said)) if said.said() == why)),
                None => assert!(matches!(answer, Err(TryRecvError::Disconnected))),
            }
        }
    }

    #[test]
    fn a_play_holds_below_the_low_mark_and_goes_on_at_the_high_mark_or_the_clips_end() {
        // A clip of 100 s: a share of 0.01 is one second.
        let mut ahead = Ahead::default();
        assert!(!ahead.follow(&[(0.0, 0.05)], 0.0, 100.0), "five seconds ahead");
        assert!(!ahead.follow(&[(0.0, 0.05)], 0.045, 100.0), "half a second is above the low mark");
        assert!(ahead.follow(&[(0.0, 0.05)], 0.049, 100.0), "a tenth of a second is not");
        assert!(ahead.follow(&[(0.0, 0.06)], 0.049, 100.0), "1.1 s: it waits for the high mark");
        assert!(!ahead.follow(&[(0.0, 0.07)], 0.049, 100.0), "2.1 s ahead: it goes on");
        assert!(ahead.follow(&[(0.0, 0.07)], 0.5, 100.0), "a seek into what is not there");
        assert!(ahead.follow(&[(0.0, 0.07), (0.5, 0.51)], 0.5, 100.0));
        assert!(!ahead.follow(&[(0.0, 0.07), (0.5, 0.53)], 0.5, 100.0));
        // The last second of the clip is all there is: it is enough.
        assert!(ahead.follow(&[(0.0, 0.07)], 0.995, 100.0));
        assert!(!ahead.follow(&[(0.99, 1.0)], 0.995, 100.0), "the rest of the clip is there");
    }
}

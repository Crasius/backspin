//! The library's hover preview (`ui_library::HoverPreview`): a muted `ui_player::Player` that plays
//! the rested tile's cut inside the overlay: each piece from its start to its end, then the next,
//! and the first again after the last, in a loop. The overlay keeps the stored picture until the
//! first frame is decoded, then draws its piece bars and time at the moment the player shows; the
//! pointer leaving the tile closes the clip and frees its decoder (UM-02).
//!
//! # A clip only on a copy
//! Its cut plays the same way, streamed (the highlights on hover for cloud clips too). The rest on
//! its tile opens the copy through the add-on that serves it ([`PlayerPreview::set_remote`]), on a
//! thread of its own; until the stream's first piece plays the overlay shows the cells of the
//! clip's kept strip one after the other (`slides`), from this PC alone, or the stored picture when
//! no strip was kept. Then the player plays the pieces as it plays a local clip's: each seek moves
//! the stream's read position, so the add-on fetches from the piece that plays on
//! (`bsp_cloud::source`, In order). The pointer leaving closes the player and then the stream,
//! which drops what it fetched like any close. A copy that does not open, or a stream that is lost,
//! leaves the slides and says why in one quiet line (`sign`).
//!
//! - **A hover counts as opened.** The contract lets an add-on connect beside a game only to serve
//!   a clip the user opened; the rest on a tile is the user asking for that clip's picture, so it
//!   counts (our own reading of the add-on contract). The add-on then reads ahead on one paced
//!   lane, as it does for the Viewer.
//! - **What it fetches.** The stream is opened as a preview's (`OpenStream::near`): its add-on
//!   fetches the piece that plays and a little ahead of it, piece after piece, and never the
//!   clip whole. A click on the tile opens the Viewer's stream on the same clip, which takes
//!   over the blocks the preview fetched (`bsp_cloud::source::cache`).
//!
//! # Buffering (it shows, and frames play only when they will not stall)
//! A stream that says what its add-on holds and hands a second reader of its bytes is played
//! through a gate (`gate`, The rule): a piece starts, and a play goes on after a wait, only
//! once enough of it is held that it plays through; a highlight piece is held whole first.
//! - **The wait holds the player** (`ui_player::Player::set_starved`): the play is started and
//!   holds its clock at the piece's start with its first pictures decoded, so it runs the
//!   moment the gate opens, and a play that runs short stops on its picture and waits.
//! - **What fetches** (`feed`): while the play holds, a reader goes through the stretch the
//!   gate needs. It rests while a piece plays, since it shares the player's source, so the
//!   pieces are fetched in play order, each in the wait before its first play; from the second
//!   pass of the loop every piece is held and none waits.
//! - **What shows** (`sign`): a plate at the top left with a ring and "Buffering 42%", over
//!   the slides until the first piece plays and over the still picture in a later wait;
//!   "Connecting…" while the copy opens. A clip on this PC never shows it.
//! - **A stream that tells nothing** (no held map, or two files) plays as its bytes come, as
//!   before, under "Buffering…" until its first frame.
//!
//! # Repaints
//! A wait asks for no frame of its own; what ends it wakes the UI: the opener's thread once the
//! copy opened or did not ([`open_on_thread`]), the stream when its held map changed
//! (`addons::stream::held`, at most every 150 ms) or its link ended, the player's decode thread
//! with a picture. The slides ask for a frame per cell. A play asks for the player's frames alone.
//!
//! The shell ends every drawn frame with [`PlayerPreview::end_frame`]: a clip the overlay did not
//! paint in that frame closes too (the stage or Settings stand over the library, a tile's menu is
//! open, the wall scrolled the tile away), and a player the overlay did not show gets its frame
//! there, which frees the GL objects of its last clip even though it is no longer drawn. Without
//! that the renderer kept the GL interop, and with it the CUDA context of NVDEC, until the next
//! preview. A player the overlay showed is not shown a second time: that would take the decode
//! thread's frames and the next upload twice in one frame.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use bsp_i18n::{Kept, Text, text};
use bsp_media::ByteSource;
use bsp_model::clip::preview::PreviewPiece;
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, TimeSpan};
use bsp_store::AppPaths;
use bsp_store::library::ClipEntry;
use egui::{Rect, Ui};
use ui_editor::{Buffered, Fare, RemoteStream};
use ui_library::HoverPreview;
use ui_player::{ClipSource, Env, Player, PlayerState, Sound};

mod feed;
mod gate;
mod sign;
mod slides;

use self::sign::Sign;

/// What an open of a clip's copy brings the preview.
pub struct Remote {
    /// The player's source.
    pub clip: ClipSource,
    /// The same bytes for the reader that fetches a waiting piece (`feed`); `None` for a
    /// stream that has no second reader, which then plays as its bytes come.
    pub feed: Option<Box<dyn ByteSource>>,
    pub stream: Box<dyn RemoteStream>,
}

/// Opens a clip's copy for the preview (module doc, A clip only on a copy); it blocks, so the
/// preview calls it on a thread of its own.
pub type RemoteOpen = Arc<dyn Fn(&ClipEntry) -> Result<Remote, Kept> + Send + Sync>;

/// What the plate says of a copy that did not open without a sentence of its own.
const NOT_OPENED: Text = text!("preview.not_opened");
/// What it says of a copy whose stream fares well and whose video the player cannot play.
const UNPLAYABLE: Text = text!("preview.unplayable");

/// The copy of the clip held open, while its video is not on this PC.
enum Copy {
    Opening(Receiver<Result<Remote, Kept>>),
    Playing(Box<Streamed>),
    /// It did not open, or its stream was lost: the slides stay, under the sentence why.
    Still(Option<Kept>),
}

/// An open copy and what gates its play (module doc, Buffering).
struct Streamed {
    stream: Box<dyn RemoteStream>,
    feed: Option<feed::Feed>,
    gate: gate::Gate,
    /// What the stream held at its last look.
    held: Option<Buffered>,
    /// Its first piece played: the player's picture shows from then on, the slides are gone.
    started: bool,
}

impl Streamed {
    /// Ends the stream; the player closed its clip first.
    fn close(self) {
        // The reader first: it asks for nothing more, and its read fails with the stream.
        drop(self.feed);
        self.stream.close();
    }
}

/// [`RemoteOpen`] through the add-ons' streamer.
pub fn streamed(streamer: super::addons::Streamer) -> RemoteOpen {
    Arc::new(move |entry| {
        let prepared = streamer.open_near(entry)?;
        // One file's bytes can be read through; a clip of two files plays as they come.
        let feed = match prepared.again.clip() {
            Some(ClipSource::Bytes { source, .. }) => Some(source),
            _ => None,
        };
        let stream = Box::new(super::addons::ui::Streaming::new(prepared.stream));
        Ok(Remote { clip: prepared.clip, feed, stream })
    })
}

/// Runs `open` for `entry` on a thread of its own, which wakes `ctx` once it answered. An answer nobody takes any more (the
/// pointer left while the copy opened) is a stream nobody would close: it is closed here.
fn open_on_thread(
    open: RemoteOpen,
    entry: ClipEntry,
    ctx: egui::Context,
) -> std::io::Result<Receiver<Result<Remote, Kept>>> {
    let (answer, waiting) = mpsc::channel();
    std::thread::Builder::new().name("hover-open".to_owned()).spawn(move || {
        if let Err(mpsc::SendError(Ok(remote))) = answer.send(open(&entry)) {
            let Remote { clip, feed, stream } = remote;
            drop((clip, feed));
            stream.close();
        }
        // After the send, so the frame it brings finds the answer. A thread that panicked in
        // `open` sent none; its end shows in the next frame the slides ask for.
        ctx.request_repaint();
    })?;
    Ok(waiting)
}

pub struct PlayerPreview {
    player: Player,
    clip: Option<ClipId>,
    /// The piece playing; the player seeks to the next one at its end.
    piece: usize,
    /// The overlay painted the clip in this frame.
    painted: bool,
    /// The kept strip of a clip only on a copy, until its stream's first piece plays (module
    /// doc).
    slides: slides::Slides,
    /// The copy of the clip held open, when its video is not on this PC.
    copy: Option<Copy>,
    /// What opens a copy; `None` until the app's add-ons are there.
    remote: Option<RemoteOpen>,
    /// What the plate said in the last frame, for the walkthroughs.
    #[cfg(test)]
    said: Option<String>,
    /// Whether that was a wait for bytes.
    #[cfg(test)]
    buffers: bool,
    /// The shots' preview: it shows this moment of every clip and plays nothing.
    #[cfg(test)]
    fixed: Option<TimeSpan>,
}

impl PlayerPreview {
    /// A preview that reads the kept strips under `paths` (`bsp_store::library::strip`).
    pub fn new(ctx: &egui::Context, clock: Arc<dyn Clock>, paths: &AppPaths) -> Self {
        Self {
            player: Player::new(Env::new(ctx, clock, Sound::Off)),
            clip: None,
            piece: 0,
            painted: false,
            slides: slides::Slides::new(paths.kept_strips_dir().ok()),
            copy: None,
            remote: None,
            #[cfg(test)]
            said: None,
            #[cfg(test)]
            buffers: false,
            #[cfg(test)]
            fixed: None,
        }
    }

    /// The end of a drawn frame (module doc): a clip the overlay did not paint closes, and a
    /// player the overlay did not show frees what a closed clip left in GL.
    pub fn end_frame(&mut self, ui: &mut Ui) {
        let was_painted = std::mem::take(&mut self.painted);
        if self.clip.is_some() {
            if was_painted {
                return;
            }
            self.release();
        }
        self.player.show(ui, Rect::NOTHING);
    }

    /// Lets the slides' textures go; they are read anew when they are drawn next.
    pub fn forget_pictures(&mut self) {
        self.slides.release();
    }

    /// What opens a clip only on a copy, from the add-on host whenever its links change.
    pub fn set_remote(&mut self, open: RemoteOpen) {
        self.remote = Some(open);
    }

    /// The clip the preview holds open.
    #[cfg(test)]
    pub fn clip(&self) -> Option<ClipId> {
        self.clip
    }

    /// Whether the clip held open plays from its copy's stream.
    #[cfg(test)]
    pub fn streams(&self) -> bool {
        matches!(self.copy, Some(Copy::Playing(_)))
    }

    /// What the plate said in the last frame; `None` when it did not show.
    #[cfg(test)]
    pub fn said(&self) -> Option<&str> {
        self.said.as_deref()
    }

    /// Whether the player's clock runs on its picture: it plays and holds neither for its first
    /// picture nor for bytes. A walkthrough that moves the clock waits for this first: the time
    /// a play holds is not played (`ui_player` transport, The first picture), so a step of the
    /// clock made during a hold is not seen in the position.
    #[cfg(test)]
    pub fn runs(&self) -> bool {
        self.player.state() == PlayerState::Playing
            && !self.player.waits_for_picture()
            && self.player.shown().is_some()
    }

    /// Whether the clip held open waits for something another thread brings and wakes the UI for
    /// (module doc, Repaints): the copy's open, bytes, a picture.
    #[cfg(test)]
    pub fn is_waiting(&self) -> bool {
        if self.clip.is_none() || matches!(self.copy, Some(Copy::Still(_))) {
            return false;
        }
        let plays = match self.player.state() {
            PlayerState::Failed(_) => return false,
            PlayerState::Loading => false,
            _ => self.player.shown().is_some() && !self.player.waits_for_picture(),
        };
        !plays || self.buffers
    }

    /// How often the play of the copy held open had to hold for its bytes.
    #[cfg(test)]
    pub fn holds(&self) -> u32 {
        match &self.copy {
            Some(Copy::Playing(streamed)) => streamed.gate.holds(),
            _ => 0,
        }
    }

    /// Starts opening the copy of `clip`; the opener wakes `ctx`.
    fn connect(&self, clip: &ClipEntry, ctx: &egui::Context) -> Copy {
        let Some(remote) = self.remote.clone() else { return Copy::Still(None) };
        match open_on_thread(remote, clip.clone(), ctx.clone()) {
            Ok(waiting) => Copy::Opening(waiting),
            Err(error) => {
                tracing::info!("hover preview: no thread to open the copy: {error}");
                Copy::Still(Some(NOT_OPENED.into()))
            }
        }
    }

    /// Follows the copy of the clip held open: hands the player what the open brought and lets
    /// a lost stream go.
    fn follow_copy(&mut self) {
        let next = match &self.copy {
            Some(Copy::Opening(waiting)) => match waiting.try_recv() {
                Ok(Ok(Remote { clip, feed, stream })) => {
                    self.player.open_source(clip);
                    let feed = feed.and_then(feed::Feed::start);
                    let (gate, held) = (gate::Gate::new(), None);
                    let streamed = Streamed { stream, feed, gate, held, started: false };
                    Copy::Playing(Box::new(streamed))
                }
                Ok(Err(sentence)) => {
                    tracing::info!("hover preview: the copy did not open: {}", sentence.source());
                    Copy::Still(Some(sentence))
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Copy::Still(Some(NOT_OPENED.into())),
            },
            Some(Copy::Playing(streamed)) => match (streamed.stream.fare(), self.player.state()) {
                (Fare::Lost(sentence), _) => Copy::Still(Some(sentence)),
                (_, PlayerState::Failed(reason)) => {
                    tracing::info!("hover preview: the copy does not play: {reason:?}");
                    Copy::Still(Some(UNPLAYABLE.into()))
                }
                _ => return,
            },
            _ => return,
        };
        if matches!(next, Copy::Still(_)) {
            self.player.close();
        }
        if let Some(Copy::Playing(streamed)) = self.copy.replace(next) {
            streamed.close();
        }
    }

    /// Moves the cut on: to the next piece at the end of the one that plays, and to the first
    /// piece's start once the clip is described.
    fn cut(&mut self, pieces: &[PreviewPiece]) {
        let Some(piece) = pieces.get(self.piece) else { return };
        let state = self.player.state();
        let is_past = self.player.position() >= piece.end || state == PlayerState::Ended;
        if self.player.shown().is_some() && is_past {
            self.piece = (self.piece + 1) % pieces.len();
            let next = pieces.get(self.piece).map_or(piece.start, |next| next.start);
            self.player.seek(next);
        } else if state == PlayerState::Ready && self.player.position() < piece.start {
            self.player.seek(piece.start);
        } else {
            return;
        }
        if let Some(Copy::Playing(streamed)) = &mut self.copy {
            streamed.gate.piece_starts();
        }
    }

    /// Lets the copy's play run or hold (module doc, Buffering) at the UI's time `now`: what
    /// the plate says while no frames play, `None` while they do.
    fn gate(&mut self, pieces: &[PreviewPiece], now: f64) -> Option<Sign<'static>> {
        let Some(Copy::Playing(streamed)) = &mut self.copy else { return None };
        let Some(info) = self.player.clip() else { return Some(Sign::Buffering(None)) };
        let (times, length) = (info.byte_times.clone(), info.duration);
        if let Some(buffered) = streamed.stream.buffered()
            && streamed.held.as_ref().map(|held| held.version) != Some(buffered.version)
        {
            streamed.held = Some(buffered);
        }
        let look = match (&streamed.held, &streamed.feed) {
            (Some(held), Some(feed)) if length > TimeSpan::ZERO => {
                let end = pieces.get(self.piece).map_or(length, |piece| piece.end.min(length));
                let place = gate::Place {
                    at: self.player.position().as_secs_f64(),
                    end: end.as_secs_f64(),
                    length: length.as_secs_f64(),
                };
                let look = streamed.gate.follow(&held.spans, &times, place, now);
                feed.want(look.feed);
                Some(look)
            }
            // A stream that tells nothing plays as its bytes come.
            _ => None,
        };
        if let Some(look) = look.filter(|look| look.hold) {
            self.player.set_starved(true);
            return Some(Sign::Buffering(Some(look.held)));
        }
        self.player.set_starved(false);
        self.player.shown().is_none().then_some(Sign::Buffering(None))
    }

    /// Shows `at` of whatever clip the overlay plays, without a player (shot `WallHover`).
    #[cfg(test)]
    pub fn fix_at(&mut self, at: TimeSpan) {
        self.fixed = Some(at);
    }

    /// Paints the plate over `frame`, or notes that none shows.
    #[cfg_attr(
        not(test),
        expect(clippy::unused_self, reason = "only the walkthroughs note what the plate said")
    )]
    fn say(&mut self, ui: &mut Ui, frame: Rect, sign: Option<Sign<'_>>) {
        #[cfg(test)]
        {
            self.said = sign.as_ref().map(Sign::words);
            self.buffers = matches!(sign, Some(Sign::Buffering(_)));
        }
        if let Some(sign) = sign {
            sign::paint(ui, frame, sign);
        }
    }

    /// Paints a copy that does not play: the slides, under "Connecting…" while it opens and
    /// under the sentence of one that failed.
    fn paint_still(&mut self, ui: &mut Ui, clip: &ClipEntry, frame: Rect) -> Option<TimeSpan> {
        let at = self.slides.paint(ui, clip, frame);
        let Some(Copy::Still(why)) = &self.copy else {
            self.say(ui, frame, Some(Sign::Connecting));
            return at;
        };
        let why = why.as_ref().map(Kept::said);
        self.say(ui, frame, why.as_deref().map(Sign::Failed));
        at
    }
}

impl HoverPreview for PlayerPreview {
    fn paint(
        &mut self,
        ui: &mut Ui,
        clip: &ClipEntry,
        pieces: &[PreviewPiece],
        frame: Rect,
    ) -> Option<TimeSpan> {
        #[cfg(test)]
        if self.fixed.is_some() {
            return self.fixed;
        }
        self.painted = true;
        if self.clip != Some(clip.id) {
            self.release();
            // One look at the disk per rest on a tile.
            if clip.video_path.is_file() {
                self.player.open(&clip.video_path);
            } else {
                self.copy = Some(self.connect(clip, ui.ctx()));
            }
            self.clip = Some(clip.id);
            self.piece = 0;
        }
        self.follow_copy();
        if matches!(self.copy, Some(Copy::Opening(_) | Copy::Still(_))) {
            return self.paint_still(ui, clip, frame);
        }
        self.cut(pieces);
        let waits = self.gate(pieces, ui.input(|input| input.time));
        // Ready once the clip is described: play; Ended without pieces: from the start again.
        if matches!(self.player.state(), PlayerState::Ready | PlayerState::Ended) {
            self.player.play();
        }
        self.player.show(ui, frame);
        let shown = self.player.shown().map(|_| self.player.position());
        let Some(Copy::Playing(streamed)) = &mut self.copy else { return shown };
        streamed.started |= shown.is_some() && waits.is_none() && !self.player.waits_for_picture();
        let at = if streamed.started {
            self.slides.release();
            shown
        } else {
            // The slides until the stream's first piece plays, then their cells go.
            self.slides.paint(ui, clip, frame)
        };
        self.say(ui, frame, waits);
        at
    }

    fn release(&mut self) {
        self.player.close();
        // The player first: its decode thread reads the stream until it has closed. A copy
        // that still opens is closed by its opener's thread (`open_on_thread`).
        if let Some(Copy::Playing(streamed)) = self.copy.take() {
            streamed.close();
        }
        self.slides.release();
        self.clip = None;
        self.piece = 0;
        #[cfg(test)]
        {
            self.said = None;
            self.buffers = false;
        }
    }
}

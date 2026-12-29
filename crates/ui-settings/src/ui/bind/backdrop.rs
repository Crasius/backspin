//! The overlay page's backdrop: the sources, the clip list, the frame strip and the pictures they
//! show, decoded off the UI thread (`crate::logic::backdrop` holds the rules).
//!
//! - **Where it stands.** The tray's Background stage (`ui_overlay::tray`) holds the three sources
//!   as one choice and, while a clip's frame is the source, that clip's frame strip beside them
//!   ([`sources`], [`strip`]): the strip stands right under the picture it scrubs, so the picture
//!   keeps all its height while the user looks for the frame. "A frame of a clip" and "Change clip"
//!   open the clip list over the picture ([`picker`]), a popup like every other list of the app: a
//!   click on a clip picks it and closes the list, Escape or a press beside it closes it and
//!   changes nothing.
//! - **One decoder.** Every picture here comes through one seam, [`Frames`]: the app passes the
//!   library's picture source (`ui_player::stills::thumbnail`, the decode of the library's cards
//!   and the editor's frames on the GPU's decoder), so the page adds no codec path. A card shows
//!   the picture the library keeps beside the clip (`bsp_store::library::picture`) and decodes one
//!   only when that file is missing; a strip cell is the keyframe at its time (one intra frame, as
//!   the editor's strip); the picture is the exact frame at the playhead.
//! - **Off the UI thread.** Each decode runs on the app's background workers ([`Loader`]); a
//!   finished one wakes the UI once. Cards decode one at a time in the order the grid draws
//!   them, so a long library never queues pictures nobody sees. The picture keeps the last
//!   frame while the next decodes, and a scrub that moves on while one decodes asks only for
//!   where it rests. Nothing here asks for a frame while nothing decodes.
//! - **Memory.** The textures go when the page closes ([`Loader::clear`]).

pub(crate) mod picker;
pub(crate) mod sources;
pub(crate) mod strip;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::time::TimeSpan;
use bsp_store::library::picture::{self, Moment, Picture};
use egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use ui_base::runtime::Spawner;
use ui_theme::theme::tokens;

use crate::logic::backdrop::{self, Backdrops, LibraryClip};

/// The app's frame decoder (module doc, One decoder): the picture of `video` at `moment`,
/// `width` pixels wide at most; `None` when the clip does not decode.
pub type Frames = Arc<dyn Fn(&Path, Moment, u32) -> Option<Picture> + Send + Sync>;

/// A card's picture, a strip cell's and the picture's widths in pixels (ours: a card at its
/// widest on a 2560 window, a cell of the 16 at the popup's size, the canvas on a 2560 window).
const CARD_WIDTH: u32 = 480;
const CELL_WIDTH: u32 = 256;
const FRAME_WIDTH: u32 = 1920;

/// The clip list while it is open (module doc, Where it stands): its game filter and the
/// control that opened it, where a press does not close it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ClipList {
    pub(crate) filter: Option<GameId>,
    pub(crate) anchor: egui::Rect,
}

/// One decoded picture and what it is of.
enum Decoded {
    Card(ClipId, Option<Picture>),
    Cell(ClipId, usize, Option<Picture>),
    Frame((ClipId, TimeSpan), Option<Picture>),
}

/// The library's clips, the choices and the pictures the page shows of them (module doc).
pub(crate) struct Loader {
    /// The library as the app last handed it over (`SettingsPage::set_clips`).
    pub(crate) clips: Vec<LibraryClip>,
    /// The choice of each scope (`crate::logic::backdrop::Backdrops`).
    pub(crate) chosen: Backdrops,
    frames: Frames,
    spawner: Spawner,
    send: Sender<Decoded>,
    decoded: Receiver<Decoded>,
    /// Decodes started and not taken yet.
    pending: usize,
    /// Each card asked for: its texture once decoded, `None` while it decodes or when none came.
    cards: HashMap<ClipId, Option<TextureHandle>>,
    /// The cards the grid drew this frame without a picture, in drawing order.
    wanted_cards: Vec<ClipId>,
    is_card_running: bool,
    /// The strip's cells of one clip.
    cells: Option<(ClipId, Vec<Option<TextureHandle>>)>,
    /// The picture's last frame and the frame being decoded.
    frame: Option<((ClipId, TimeSpan), TextureHandle)>,
    frame_running: Option<(ClipId, TimeSpan)>,
}

impl Loader {
    /// The loader on the app's `frames` and workers, with the choices the app kept.
    pub(crate) fn new(frames: Frames, spawner: Spawner, chosen: Backdrops) -> Self {
        let (send, decoded) = mpsc::channel();
        Self {
            clips: Vec::new(),
            chosen,
            frames,
            spawner,
            send,
            decoded,
            pending: 0,
            cards: HashMap::new(),
            wanted_cards: Vec::new(),
            is_card_running: false,
            cells: None,
            frame: None,
            frame_running: None,
        }
    }

    /// The clip `id`, if the library holds it.
    pub(crate) fn clip(&self, id: ClipId) -> Option<&LibraryClip> {
        self.clips.iter().find(|clip| clip.id == id)
    }

    /// Turns every finished decode into its texture; the page calls it once per frame first.
    pub(crate) fn take(&mut self, ctx: &Context) {
        while let Ok(decoded) = self.decoded.try_recv() {
            self.pending = self.pending.saturating_sub(1);
            match decoded {
                Decoded::Card(id, picture) => {
                    self.is_card_running = false;
                    let texture = picture.map(|picture| texture(ctx, "card", &picture));
                    self.cards.insert(id, texture);
                }
                Decoded::Cell(id, index, picture) => {
                    if let Some((of, cells)) = &mut self.cells
                        && *of == id
                        && let Some(cell) = cells.get_mut(index)
                    {
                        *cell = picture.map(|picture| texture(ctx, "cell", &picture));
                    }
                }
                Decoded::Frame(key, picture) => {
                    self.frame_running = None;
                    if let Some(picture) = picture {
                        self.frame = Some((key, texture(ctx, "frame", &picture)));
                    }
                }
            }
        }
    }

    /// The card picture of clip `id`, if it is there; a card without one is queued for the
    /// next [`Self::dispatch`].
    pub(crate) fn card(&mut self, id: ClipId) -> Option<TextureHandle> {
        if let Some(shown) = self.cards.get(&id) {
            return shown.clone();
        }
        self.wanted_cards.push(id);
        None
    }

    /// Starts the first card the grid drew without a picture while no card decodes (module doc,
    /// Off the UI thread); the page calls it once per frame last.
    pub(crate) fn dispatch(&mut self, ctx: &Context) {
        let wanted = std::mem::take(&mut self.wanted_cards);
        if self.is_card_running {
            return;
        }
        let Some(clip) = wanted.first().and_then(|id| self.clip(*id)).cloned() else { return };
        self.cards.insert(clip.id, None);
        self.is_card_running = true;
        let frames = Arc::clone(&self.frames);
        self.spawn(ctx, move || {
            let beside = std::fs::read(picture::picture_path(&clip.video))
                .ok()
                .and_then(|jpeg| picture::decode(&jpeg, CARD_WIDTH).ok());
            let third = TimeSpan::from_hns(clip.duration.as_hns() / 3);
            let moment = Moment { at: third, earliest: TimeSpan::ZERO };
            let picture = beside.or_else(|| frames(&clip.video, moment, CARD_WIDTH));
            vec![Decoded::Card(clip.id, picture)]
        });
    }

    /// The strip's cells of `clip`, `None` for each one still decoding; the first ask starts
    /// their decode.
    pub(crate) fn cells(&mut self, ctx: &Context, clip: &LibraryClip) -> Vec<Option<TextureId>> {
        if self.cells.as_ref().is_none_or(|(of, _)| *of != clip.id) {
            let count = tokens::FILMSTRIP_FRAMES;
            self.cells = Some((clip.id, vec![None; count]));
            let frames = Arc::clone(&self.frames);
            let (id, video, duration) = (clip.id, clip.video.clone(), clip.duration);
            let send = self.send.clone();
            let egui = ctx.clone();
            self.pending += count;
            self.spawner.spawn(move || {
                for (index, at) in backdrop::cell_times(duration, count).into_iter().enumerate() {
                    let moment = Moment { at, earliest: TimeSpan::ZERO };
                    let picture = frames(&video, moment, CELL_WIDTH);
                    // The page went away when nobody receives; nothing waits for the cells then.
                    if send.send(Decoded::Cell(id, index, picture)).is_err() {
                        return;
                    }
                    egui.request_repaint();
                }
            });
        }
        self.cells.as_ref().map_or_else(Vec::new, |(_, cells)| {
            cells.iter().map(|cell| cell.as_ref().map(TextureHandle::id)).collect()
        })
    }

    /// The picture for the frame of `clip` at `at`: the last frame decoded, which may be
    /// another while this one decodes (module doc, Off the UI thread); the ask starts its decode
    /// when none runs.
    pub(crate) fn frame(
        &mut self,
        ctx: &Context,
        (clip, at): (&LibraryClip, TimeSpan),
    ) -> Option<TextureHandle> {
        let key = (clip.id, at);
        let is_shown = self.frame.as_ref().is_some_and(|(shown, _)| *shown == key);
        if !is_shown && self.frame_running.is_none() {
            self.frame_running = Some(key);
            let frames = Arc::clone(&self.frames);
            let video = clip.video.clone();
            self.spawn(ctx, move || {
                let picture = frames(&video, Moment { at, earliest: at }, FRAME_WIDTH);
                vec![Decoded::Frame(key, picture)]
            });
        }
        self.frame.as_ref().map(|(_, texture)| texture.clone())
    }

    /// The clip and time of the frame the picture shows; for the walkthroughs.
    #[cfg(test)]
    pub(crate) fn frame_shown(&self) -> Option<(ClipId, TimeSpan)> {
        self.frame.as_ref().map(|(key, _)| *key)
    }

    /// Whether a picture asked for still decodes (the shots wait for it).
    pub(crate) const fn is_loading(&self) -> bool {
        self.pending > 0
    }

    /// Lets every texture go (module doc, Memory).
    pub(crate) fn clear(&mut self) {
        self.cards.clear();
        self.wanted_cards.clear();
        self.cells = None;
        self.frame = None;
    }

    /// Runs `job` on a worker; its pictures come back through [`Self::take`].
    fn spawn(&mut self, ctx: &Context, job: impl FnOnce() -> Vec<Decoded> + Send + 'static) {
        let send = self.send.clone();
        let ctx = ctx.clone();
        self.pending += 1;
        self.spawner.spawn(move || {
            for decoded in job() {
                // The page went away when nobody receives; nothing waits for the picture then.
                let _gone = send.send(decoded);
            }
            ctx.request_repaint();
        });
    }
}

fn texture(ctx: &Context, kind: &str, picture: &Picture) -> TextureHandle {
    let size =
        [usize::try_from(picture.width).unwrap_or(0), usize::try_from(picture.height).unwrap_or(0)];
    let image = ColorImage::from_rgba_unmultiplied(size, &picture.pixels);
    ctx.load_texture(format!("ui-settings backdrop {kind}"), image, TextureOptions::LINEAR)
}

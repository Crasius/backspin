//! What a card says about where its clip is and what the add-ons do with it, and what the user asks
//! of a card ([`answer`]).
//!
//! The library links no add-on: the app hands it [`Copies`], plain words and numbers it reads
//! from its add-on host, and carries out the [`super::Action::Addon`]s the page collects.
//!
//! **Quiet by default**: no lasting label. A clip only on this PC carries nothing. A clip with a
//! copy elsewhere carries one small cloud on a dark disc at its picture's top left (beside the
//! selection check while that shows); where the copy is, in words, is its tooltip and what a screen
//! reader hears.
//!
//! **While an upload lives** (`crate::logic::upload`) a dark pill stands there instead, its icon
//! before its words so the colour never carries the meaning alone: a clock and "Queued" from the
//! frame the user picked the upload, an up arrow and "42 %" with a 3 px bar along the picture's
//! bottom edge while it goes, a pause and "Waiting", a warning and "Upload failed" in the warning
//! ink with a "Try again" plate beside it, and a check and "Uploaded" for its moment, which then
//! fades into the quiet cloud. The pill's tooltip holds the sentence: where it goes, the rate and
//! the time left, why it waits or failed. The card changes only when the add-on says something new;
//! the app asks for a frame then, and the moment asks for one when it ends.
//!
//! **Needs the add-on.** A clip only on a copy whose add-on is not running here keeps its card,
//! title, tags and favourite; its pill says "Needs its add-on" in the warning colour, the card
//! tells why under the pointer and to a screen reader, and a click opens Settings, Add-ons
//! instead of the viewer. Nothing is ever deleted remotely on its behalf.

pub(super) mod answer;
pub mod portrait;

use std::collections::HashMap;
use std::path::PathBuf;

use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;
use egui::accesskit::Role;
use egui::{Color32, CornerRadius, Id, Rect, Sense, Ui, WidgetInfo, pos2, vec2};
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons, motion};

pub use crate::logic::derived::Group;
use crate::logic::upload::Shown;
pub use crate::logic::upload::{Live, Upload};
use crate::logic::{Model, place, upload};

/// The pill's inset from the picture's corner and its height (our own: the plates' inset, the
/// small type on a 22 px line); the quiet disc is as high.
const INSET: f32 = tokens::SPACE_S;
const PILL_HEIGHT: f32 = 22.0;
const PILL_PAD: f32 = tokens::SPACE_S;
/// The pill's ground, as dark as the plates at rest; a hovered button pill a little darker.
pub(super) const PILL_ALPHA: u8 = 150;
const PILL_HOVER_ALPHA: u8 = 200;
/// The progress bar's height along the picture's bottom edge.
const BAR: f32 = 3.0;
/// Between a pill's icon and its words, and between two pills.
const ICON_GAP: f32 = tokens::SPACE_XS;
const PILLS_GAP: f32 = tokens::SPACE_XS;
/// The "Try again" plate's words.
pub const TRY_AGAIN: &str = "Try again";

/// One button of an add-on's confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub id: String,
    pub label: String,
    pub destructive: bool,
}

/// An add-on's question before its action runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirm {
    pub title: String,
    pub text: String,
    pub answers: Vec<Answer>,
}

/// One entry an add-on offers for a clip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub addon: String,
    pub action: String,
    pub label: String,
    /// `Some` says why the entry is shown disabled.
    pub disabled: Option<String>,
    pub confirm: Option<Confirm>,
    /// An entry for the selection: the menu of a selected clip shows it as soon as any selected
    /// clip offers it (`super::menu`), and picked there it acts on every selected clip that
    /// offers it, each on its own (`answer`). Any other entry acts on the one clip.
    pub for_selection: bool,
}

/// The well-known action that deletes a clip's copy: the delete dialog's "also there" choice,
/// never a menu entry (`bsp_addon::message::action::DELETE_REMOTE`).
pub const DELETE_REMOTE: &str = "delete_remote";
/// The well-known upload (`bsp_addon::message::action::UPLOAD_NOW`): "Try again" sends it.
pub const UPLOAD_NOW: &str = "upload_now";

/// What the app's add-ons say about clips (module doc).
pub trait Copies {
    /// What runs on `clip` now, while anything does.
    fn live(&self, clip: ClipId) -> Option<Live>;
    /// Why `entry`, only on a copy, cannot be opened now; `None` while its add-on serves it.
    fn unreachable(&self, entry: &ClipEntry) -> Option<String>;
    /// The add-ons' entries for `clip`, as far as they answered ([`super::Action::AskOffers`]).
    fn offers(&self, clip: ClipId) -> Vec<Offer>;
    /// Whether the add-on `addon` answered what it offers for `clip` since the page last asked:
    /// only then does a missing entry say that the add-on has nothing to do for the clip.
    fn answered(&self, addon: &str, clip: ClipId) -> bool;
    /// The match of each clip that has one, asked for when [`Self::groups_key`] changed.
    fn groups(&self) -> HashMap<ClipId, Group> {
        HashMap::new()
    }
    /// Another number whenever the add-ons may tell other matches.
    fn groups_key(&self) -> u64 {
        0
    }
}

/// What stands at the picture's top left (module doc).
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) enum Look {
    /// Nothing: the clip is only on this PC.
    #[default]
    Nothing,
    /// The quiet cloud of a clip with a copy elsewhere.
    Quiet,
    /// A pill with its icon and words; `is_warning` inks it in the warning colour; `retry`
    /// puts "Try again" beside it.
    Pill { icon: icons::Icon, words: String, is_warning: bool, retry: bool },
    /// An add-on's small picture and its words; the quiet cloud stands before it with a `place`.
    Portrait { file: PathBuf, words: String, place: bool },
}

impl Look {
    /// This look, or the portrait of `live` where the card would stay quiet.
    fn or_portrait(self, live: Option<&Live>) -> Self {
        let place = match self {
            Self::Nothing => false,
            Self::Quiet => true,
            other => return other,
        };
        match live.and_then(|live| live.portrait.clone()) {
            Some((file, words)) => Self::Portrait { file, words, place },
            None => self,
        }
    }
}

/// What one card shows about its place and its upload (module doc).
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Mark {
    pub look: Look,
    /// How far the work on it is, 0 to 1: the bar.
    pub progress: Option<f32>,
    /// The sentence of the tooltip and the screen reader.
    pub said: Option<String>,
    /// Why the clip cannot be opened now: it needs its add-on.
    pub blocked: Option<String>,
    /// Its video is on this PC.
    pub is_here: bool,
    /// The "Uploaded" moment stands this many seconds more: the card asks for a frame then.
    pub moment_left: Option<f64>,
    /// A copy stands elsewhere: the quiet cloud stands under the moment it fades into.
    pub has_place: bool,
}

impl Mark {
    /// This mark on a tile; under a match's heading, which shows the portrait, without it.
    pub fn under(mut self, is_match: bool) -> Self {
        match self.look {
            _ if !is_match => {}
            Look::Portrait { place: true, .. } => self.look = Look::Quiet,
            Look::Portrait { place: false, .. } => self.look = Look::Nothing,
            _ => {}
        }
        self
    }

    /// Whether its video plays now: from this PC, or from a copy that can be reached.
    pub fn plays(&self) -> bool {
        self.is_here || self.blocked.is_none()
    }
}

/// The mark of `entry` from the model's place and what `copies` report, at `now` (the frame
/// clock's seconds).
pub(super) fn mark(
    model: &Model,
    entry: &ClipEntry,
    copies: Option<&dyn Copies>,
    now: f64,
) -> Mark {
    let is_here = model.is_here(entry.id);
    let live = copies.and_then(|copies| copies.live(entry.id));
    let blocked = match copies {
        _ if is_here => None,
        Some(copies) => copies.unreachable(entry),
        None => Some(format!(
            "{}. No add-on runs here.",
            model
                .place(entry)
                .map_or_else(|| "Not on this PC".to_owned(), |place| place.sentence())
        )),
    };
    let place = model.place(entry).as_ref().and_then(place::mark);
    let progress = live.as_ref().and_then(Live::fraction);
    let moment_left = live.as_ref().and_then(|live| live.moment_left(now));
    if let Some(why) = blocked {
        let words = "Needs its add-on".to_owned();
        let look = Look::Pill { icon: icons::WARNING, words, is_warning: true, retry: false };
        let blocked = Some(why);
        let has_place = place.is_some();
        return Mark { look, progress, said: None, blocked, is_here, moment_left, has_place };
    }
    let has_place = place.is_some();
    let (shown, said) = upload::shown(live.as_ref(), place, now);
    let look = match shown {
        Some(Shown::Pill { upload, words }) => {
            let failed = upload == Some(Upload::Failed);
            let is_warning = failed || upload.is_none();
            Look::Pill { icon: icon_of(upload), words, is_warning, retry: failed }
        }
        Some(Shown::Quiet) => Look::Quiet,
        None => Look::Nothing,
    };
    let look = look.or_portrait(live.as_ref());
    Mark { look, progress, said, blocked: None, is_here, moment_left, has_place }
}

/// The pill's icon for an upload in `phase`; an add-on's warning line's is the warning.
pub fn icon_of(phase: Option<Upload>) -> icons::Icon {
    match phase {
        Some(Upload::Queued) => icons::CLOCK,
        Some(Upload::Going) => icons::ARROW_UP,
        Some(Upload::Waiting) => icons::PAUSE,
        Some(Upload::Done) => icons::CHECK,
        Some(Upload::Failed) | None => icons::WARNING,
    }
}

/// Paints `mark` on the picture `frame` of `clip`; `has_check` moves it beside the selection check.
/// Whether the user clicked "Try again".
pub(super) fn paint(ui: &Ui, (clip, frame): (ClipId, Rect), mark: &Mark, has_check: bool) -> bool {
    if !ui.is_rect_visible(frame) {
        return false;
    }
    let id = Id::unique(("library mark", clip));
    let left = if has_check {
        super::picture::check_rect(frame).right() + tokens::TILE_GAP
    } else {
        frame.left() + INSET
    };
    let at = pos2(left, frame.top() + INSET);
    let mut retried = false;
    let shown = mark.moment_left.map_or(1.0, |left| moment_opacity(ui.ctx(), left));
    match &mark.look {
        Look::Nothing => {}
        Look::Portrait { file, words, place } => {
            let at = if *place {
                quiet(ui, (id, at), mark.said.as_deref());
                pos2(at.x + PILL_HEIGHT + PILLS_GAP, at.y)
            } else {
                at
            };
            let rect = portrait::paint(ui, (frame, at), (file, words));
            let room = ui.interact(rect, id.with("portrait"), Sense::hover());
            if let Some(said) = &mark.said {
                room.on_hover_text(said.as_str());
            }
        }
        Look::Quiet => quiet(ui, (id, at), mark.said.as_deref()),
        Look::Pill { icon, words, is_warning, retry } => {
            let opacity = shown;
            if mark.has_place && shown < 1.0 {
                quiet(ui, (id, at), mark.said.as_deref());
            }
            // The pill's ground is dark in both themes: the dark palette's warning reads on it.
            let ink = if *is_warning { theme::DARK.warning } else { white() };
            let rect = pill(ui, (frame, at), (*icon, words), (ink, opacity));
            let room = ui.interact(rect, id.with("pill"), Sense::hover());
            if let Some(said) = &mark.said {
                room.on_hover_text(said.as_str());
            }
            if *retry {
                let after = pos2(rect.right() + PILLS_GAP, rect.top());
                retried = try_again(ui, (id, frame, after));
            }
        }
    }
    if let Some(done) = mark.progress {
        let painter = ui.painter_at(frame);
        let track = Rect::from_min_max(pos2(frame.left(), frame.bottom() - BAR), frame.max);
        painter.rect_filled(track, 0, Color32::from_white_alpha(40));
        let mut filled = track;
        filled.set_width(track.width() * done.clamp(0.0, 1.0));
        painter.rect_filled(filled, 0, theme::palette(ui.ctx()).accent);
    }
    retried
}

/// The "Uploaded" moment's opacity with `left` seconds of it to go: whole until its last
/// [`motion::SLOW`], then fading into the quiet cloud under it; under reduced motion whole to its
/// end. Asks for the frame where the fade starts, and frames while it fades.
fn moment_opacity(ctx: &egui::Context, left: f64) -> f32 {
    let fade = f64::from(motion::seconds(ctx, motion::SLOW));
    if left > fade {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(left - fade));
        return 1.0;
    }
    ctx.request_repaint();
    #[expect(clippy::cast_possible_truncation, reason = "a fraction for an opacity")]
    let part = (left / fade).clamp(0.0, 1.0) as f32;
    part
}

/// The words on the dark grounds: the dark palette's, in both themes.
fn white() -> Color32 {
    theme::DARK.text_primary
}

/// The quiet cloud at `at`, its place's words as its tooltip.
fn quiet(ui: &Ui, (id, at): (Id, egui::Pos2), said: Option<&str>) {
    let disc = Rect::from_min_size(at, vec2(PILL_HEIGHT, PILL_HEIGHT));
    let painter = ui.painter();
    painter.circle_filled(disc.center(), PILL_HEIGHT / 2.0, Color32::from_black_alpha(PILL_ALPHA));
    icons::paint(painter, icons::CLOUD, disc.center(), icons::SIZE_SMALL, white());
    let room = ui.interact(disc, id.with("quiet"), Sense::hover());
    if let Some(said) = said {
        room.on_hover_text(said);
    }
}

/// A pill at `at` inside `frame` with `icon` and `words` in `ink`, at `opacity`; its rect.
fn pill(
    ui: &Ui,
    (frame, at): (Rect, egui::Pos2),
    (icon, words): (icons::Icon, &str),
    (ink, opacity): (Color32, f32),
) -> Rect {
    let ink = ink.gamma_multiply(opacity);
    let lead = icons::SIZE_SMALL + ICON_GAP;
    let room = (frame.right() - at.x - INSET - 2.0 * PILL_PAD - lead).max(0.0);
    let galley = ui_theme::text::line(ui, words, TypeRole::Small.font(), ink, room);
    let size = vec2(galley.size().x + 2.0 * PILL_PAD + lead, PILL_HEIGHT);
    let rect = Rect::from_min_size(at, size);
    let painter = ui.painter_at(frame);
    let ground = Color32::from_black_alpha(PILL_ALPHA).gamma_multiply(opacity);
    painter.rect_filled(rect, CornerRadius::same(tokens::RADIUS_PILL), ground);
    let center = pos2(rect.left() + PILL_PAD + icons::SIZE_SMALL / 2.0, rect.center().y);
    icons::paint(&painter, icon, center, icons::SIZE_SMALL, ink);
    let text_at = pos2(rect.left() + PILL_PAD + lead, rect.center().y - galley.size().y / 2.0);
    painter.galley(text_at, galley, ink);
    rect
}

/// The "Try again" plate at `at`: a pill that is a button. Whether it was clicked.
fn try_again(ui: &Ui, (id, frame, at): (Id, Rect, egui::Pos2)) -> bool {
    let lead = icons::SIZE_SMALL + ICON_GAP;
    let font = TypeRole::Small.font();
    let galley = ui_theme::text::line(ui, TRY_AGAIN, font, white(), f32::INFINITY);
    let size = vec2(galley.size().x + 2.0 * PILL_PAD + lead, PILL_HEIGHT);
    let rect = Rect::from_min_size(at, size);
    if !frame.contains_rect(rect) {
        return false;
    }
    let response = ui.interact(rect, id.with("try again"), Sense::CLICK);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, TRY_AGAIN));
    let alpha = if response.hovered() { PILL_HOVER_ALPHA } else { PILL_ALPHA };
    let painter = ui.painter_at(frame);
    painter.rect_filled(
        rect,
        CornerRadius::same(tokens::RADIUS_PILL),
        Color32::from_black_alpha(alpha),
    );
    let center = pos2(rect.left() + PILL_PAD + icons::SIZE_SMALL / 2.0, rect.center().y);
    icons::paint(&painter, icons::ARROW_CLOCKWISE, center, icons::SIZE_SMALL, white());
    let text_at = pos2(rect.left() + PILL_PAD + lead, rect.center().y - galley.size().y / 2.0);
    painter.galley(text_at, galley, white());
    response.on_hover_text("Upload it again").clicked()
}

/// What a screen reader hears of `mark` after the card's own words.
pub(super) fn spoken(mark: &Mark) -> String {
    let mut said = String::new();
    if let Look::Pill { words, .. } = &mark.look
        && mark.said.is_none()
    {
        said.push_str(", ");
        said.push_str(&words.to_lowercase());
    }
    if let Some(sentence) = &mark.said {
        said.push_str(", ");
        said.push_str(&sentence.to_lowercase());
    }
    if let Some(why) = &mark.blocked {
        said.push_str(": ");
        said.push_str(why);
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_portrait_stands_only_where_the_card_is_quiet() {
        let portrait = Some((PathBuf::from("121.png"), "8/3/12 Victory".to_owned()));
        let live = Live { portrait, ..Live::default() };
        let shown = |place| Look::Portrait {
            file: PathBuf::from("121.png"),
            words: "8/3/12 Victory".to_owned(),
            place,
        };
        assert_eq!(Look::Nothing.or_portrait(Some(&live)), shown(false));
        assert_eq!(Look::Quiet.or_portrait(Some(&live)), shown(true));
        let words = "42 %".to_owned();
        let pill = Look::Pill { icon: icons::ARROW_UP, words, is_warning: false, retry: false };
        assert_eq!(pill.clone().or_portrait(Some(&live)), pill, "an upload comes first");
        assert_eq!(Look::Nothing.or_portrait(None), Look::Nothing);
        for (place, left) in [(false, Look::Nothing), (true, Look::Quiet)] {
            let mark = Mark { look: shown(place), ..Mark::default() };
            assert_eq!(mark.under(true).look, left, "its heading shows the portrait");
        }
    }
}

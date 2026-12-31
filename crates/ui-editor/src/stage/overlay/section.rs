//! The Viewer's Overlay section above Tags: all that lies over the clip, and what the user can lay there.
//!
//! ```text
//! Overlay              Save with overlay  Reset
//! Own look                             Use for…
//! [logo]  Team logo                    [switch]
//! [keys]  Keys                         [switch]
//! [mouse] Mouse                        [switch]
//!   +     Picture
//! ```
//!
//! - **The head** carries "Save with overlay", which writes the clip again with the overlay burnt in
//!   ([`super::export`]), and, while the clip has a look of its own, "Reset", which takes it away (its name and
//!   tooltip say what the clip follows then: "Reset to Counter-Strike 2"). Where a language's words leave no
//!   room for both, "Reset" stands in the line below.
//! - **Whose look** the clip shows, in one line with the words of the inspector's head
//!   (`ui_overlay::whose`): "Own look", "Follows Counter-Strike 2" or "Follows All games". At its end "Use
//!   for…" makes an own look the one of others ([`super::share`]), and for a moment a line below names the games that
//!   keep theirs. Where the actions leave the words no room, "Own look" goes without them: "Reset" says it too.
//! - **Nothing over the clip** and nothing to draw there: the head and "Picture" are all, since there is no look to
//!   name.
//! - **The list** (`ui_overlay::list`), the settings' too: a line for each layer add-ons bring and each picture of
//!   the user's. A click on one opens its options ([`super::inspector`]). The switch of all that add-ons draw is
//!   the lane's and T's.
//! - **What uploads leave out** stands under the list while the clip has pictures of its own and an add-on may
//!   upload it.
//! - **A track this build cannot read** says so over the list.
//! - **Its height** is the same with a part on and off and with or without "Reset", so nothing below it moves
//!   (UL-08). Only what the user just did adds a row: a running export and its fresh result, "Use for…" while a game
//!   keeps its look.

use std::borrow::Cow;

use backspin_contract::place::Place as At;
use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{Align, Color32, Id, Rect, Sense, Ui, WidgetInfo, pos2, vec2};
use ui_overlay::list;
use ui_overlay::rules::Whose;
use ui_theme::text;
use ui_theme::theme;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::controls::buttons;

use super::{Look, share};
use crate::input::State;
use crate::stage::Stage;
use crate::stage::parts::SIDE_PAD;
use crate::stage::viewer::detail_heading;

/// The line that says whose look it is.
const WHOSE: f32 = tokens::CONTROL_HEIGHT_SMALL;
/// The middle of its words, close under the head.
const WHOSE_MIDDLE: f32 = 10.0;
/// The gaps of a row.
pub(super) const GAP: f32 = tokens::GAP_10;
/// The least room in which cut words still say something.
const WORDS: f32 = 64.0;

pub(crate) fn show(ui: &mut Ui, stage: &mut Stage<'_>) {
    let Some(look) = super::look(stage.session, stage.overlay_defaults) else { return };
    let unreadable = stage.session.overlay.as_ref().and_then(|overlay| match overlay.layer.state {
        State::Unreadable(reason) => Some(reason),
        State::Missing(_) | State::Loading | State::Ready(_) => None,
    });
    let head = detail_heading(ui, t!("overlay.name"));
    let room = Rect::from_min_max(head.min, pos2(head.right() - SIDE_PAD, head.bottom()));
    let has_room = head_holds_reset(ui, stage, room);
    let left = if has_room { reset(ui, stage, look, room) } else { room.right() };
    super::export::head(ui, stage, Rect::from_min_max(room.min, pos2(left, room.bottom())));
    if look.whose == Whose::Clip || has_parts(stage) {
        whose(ui, stage, look, !has_room);
    }

    if let Some(reason) = unreadable {
        note(ui, reason.sentence());
    }
    if let Some((mut ctx, adding)) = super::ctx(stage) {
        let wants = list::show(ui, &mut ctx, adding, SIDE_PAD);
        if let Some(overlay) = stage.session.overlay.as_mut().filter(|_| wants.is_some()) {
            overlay.wants = wants;
        }
    }
    if stays(stage) {
        note(ui, t!("overlay.stays"));
    }
    super::export::show(ui, stage);
}

/// Whether something lies over the clip or could be drawn there.
fn has_parts(stage: &Stage<'_>) -> bool {
    let films = super::overlay_of(stage).is_some_and(|look| look.films.iter().next().is_some());
    films || !stage.layers.is_empty()
}

/// Whether an upload of the clip leaves pictures of its own behind.
fn stays(stage: &Stage<'_>) -> bool {
    let own = stage.session.overlay.as_ref().and_then(|overlay| overlay.own.as_ref());
    let has_films = own.is_some_and(|own| own.films.iter().next().is_some());
    has_films
        && stage.painter.as_ref().is_some_and(|own| !own.places.at(&At::Storage, None).is_empty())
}

/// `words` in the quiet ink over the section's width.
fn note(ui: &mut Ui, words: &str) {
    let ink = theme::palette(ui.ctx()).text_secondary;
    let room = (ui.available_width() - 2.0 * SIDE_PAD, usize::MAX, Align::LEFT);
    let galley = text::wrapped(ui, words, (TypeRole::Small.font(), ink), room);
    let size = vec2(ui.available_width(), galley.size().y + tokens::SPACE_S);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    ui.painter().galley(rect.min + vec2(SIDE_PAD, 0.0), galley, ink);
}

/// The app's inline action (`buttons::inline_action`) saying `words` at the right end of `room`, on
/// its middle, named `name`; greyed and deaf to clicks unless `is_enabled`. Its width and its
/// response, to which the caller gives its tooltip.
pub(super) fn action(
    ui: &mut Ui,
    room: Rect,
    (words, name): (&str, &str),
    is_enabled: bool,
) -> (f32, egui::Response) {
    let right = pos2(room.right(), room.center().y);
    let response = buttons::inline_action(ui, right, (words, name), is_enabled);
    (response.rect.width(), response)
}

/// Whether the head's `room` holds its title, "Save with overlay" and "Reset" side by side.
fn head_holds_reset(ui: &Ui, stage: &Stage<'_>, room: Rect) -> bool {
    let font = TypeRole::Heading.font();
    let title = text::line(ui, t!("overlay.name"), font, Color32::PLACEHOLDER, f32::INFINITY);
    let reset = buttons::inline_action_width(ui, t!("overlay.reset"));
    let save = super::export::head_width(ui, stage);
    SIDE_PAD + title.size().x + GAP + save + GAP + reset <= room.width()
}

/// "Reset" at the right end of `room`, while the clip has a look of its own (module doc); where
/// the room left of it ends.
fn reset(ui: &mut Ui, stage: &mut Stage<'_>, look: Look, room: Rect) -> f32 {
    if look.whose != Whose::Clip {
        return room.right();
    }
    let has_game = stage.overlay_defaults.game_has_own(&stage.session.entry.sidecar.game);
    let Some(overlay) = stage.session.overlay.as_mut() else { return room.right() };
    let name =
        if has_game { overlay.words.reset_to_game.as_str() } else { t!("overlay.reset_all") };
    let (width, response) = action(ui, room, (t!("overlay.reset"), name), true);
    if response.on_hover_text(name).clicked() {
        overlay.own = None;
        overlay.close();
    }
    room.right() - width - GAP
}

/// Whose look the clip shows, with "Use for…" or "Undo" at its end and "Reset" before it when the line `resets`;
/// under it who keeps a look of its own (module doc).
fn whose(ui: &mut Ui, stage: &mut Stage<'_>, look: Look, resets: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), WHOSE), Sense::hover());
    let inner = rect.shrink2(vec2(SIDE_PAD, 0.0));
    let line = Rect::from_min_size(inner.min, vec2(inner.width(), 2.0 * WHOSE_MIDDLE));
    let left = if resets { reset(ui, stage, look, line) } else { line.right() };
    let left = share::show(ui, stage, line.with_max_x(left), look.whose == Whose::Clip);
    whose_words(ui, stage, look, line.with_max_x(left));
    let overlay = stage.session.overlay.as_ref();
    if let Some(words) = overlay.and_then(|own| share::note(own, stage.overlay_defaults)) {
        note(ui, words);
    }
}

/// The words of [`whose`] in `room`; none where they would say nothing (module doc).
fn whose_words(ui: &mut Ui, stage: &Stage<'_>, look: Look, room: Rect) {
    let Some(overlay) = stage.session.overlay.as_ref() else { return };
    let words = match (look.whose, share::used_for(overlay, stage.overlay_defaults)) {
        (Whose::Game, _) => Cow::Borrowed(overlay.words.follows_game.as_str()),
        (Whose::All, _) => t!("overlay.follows_all").into(),
        (Whose::Clip, None | Some(Whose::Clip)) => ui_overlay::whose::OWN.get().into(),
        (Whose::Clip, Some(Whose::Game)) => {
            t!("overlay.used_for", name = overlay.words.game.as_str()).into()
        }
        (Whose::Clip, Some(Whose::All)) => {
            t!("overlay.used_for", name = t!("overlay.all_games")).into()
        }
    };
    let ink = theme::palette(ui.ctx()).text_secondary;
    let galley = text::line(ui, &words, TypeRole::Small.font(), ink, room.width().max(0.0));
    let is_plain = matches!(words, Cow::Borrowed(plain) if plain == ui_overlay::whose::OWN.get());
    let is_cut = galley.elided;
    if is_cut && (is_plain || room.width() < WORDS) {
        return;
    }
    let top = room.center().y - galley.size().y / 2.0;
    let label = Rect::from_min_size(pos2(room.left(), top), galley.size());
    let told = ui.interact(label, Id::unique("overlay whose"), Sense::hover());
    told.widget_info(|| WidgetInfo::labeled(Role::Label, true, &*words));
    ui.painter().galley(label.min, galley, ink);
    if is_cut {
        told.on_hover_text(&*words);
    }
}

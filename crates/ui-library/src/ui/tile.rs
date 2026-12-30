//! One clip tile on the wall: the picture alone at rest, no words under it. A day's hero carries
//! its title and "Best of the day" on the bottom gradient. Under the pointer a tile gets the white
//! 2 px ring, the gradient with its title and length, and the star and More plates at its top
//! right; after a rest the hover overlay grows from it (`super::hover::overlay`). A pointer on a
//! plate or on the check aims at that button, so no rest counts there and no overlay covers it. The
//! tile whose menu is open and the one the details panel shows carry the ring too.
//!
//! The tile is one focus stop. A click or Enter plays it; while the details panel is open a click
//! shows it there instead (a double click plays). I opens the details, F2 renames, T adds a tag,
//! F stars, Ctrl+C copies the file, X opens the menu with Export's presets (1 to 9 then pick
//! one), Delete asks to delete, and Shift+F10 or the Menu key opens
//! its menu below the More plate, as a click on that plate does; a secondary click opens the
//! same menu at the pointer.
//!
//! Selection (`crate::logic::selection`): Ctrl+click toggles the clip, Shift+click selects the
//! range from the anchor, Ctrl+Shift+click adds that range, and the check at the picture's top left
//! toggles it for a mouse alone. The check shows on every tile while any is selected, and on the
//! lit tile while Ctrl is held; a plain hover shows none. While anything is selected a plain click
//! toggles instead of playing; Enter still plays. Space toggles with the keyboard and Shift+arrows
//! extend the range. A selected tile shows the white check and the white ring, and carries the
//! selected state for a screen reader.
//!
//! What add-ons say about the clip (`super::added::cards`) stands on it too: their marks after the
//! app's own in the corner; under the pointer their title where the user gave none, and their line
//! under it. The only clip of a group has no heading over it, so the group's title and line stand on
//! the card at rest, in small words on the gradient.
//!
//! A clip not only on this PC carries its place's mark, and a clip whose upload lives its
//! upload's pill with "Try again" after a failure (`super::card`); one that needs its
//! add-on opens Settings, Add-ons on a click or Enter instead of the viewer, and shows no
//! preview, as does any clip whose video is not here.
//!
//! A clip that cannot play opens nothing: the Open folder button on its veil is its one stop,
//! and the tile's keys work while that button has the keyboard. A tile whose write runs is drawn
//! at [`tokens::PENDING_OPACITY`]. The tile's rect is the layout's and never changes with its
//! state (UL-19).
//!
//! On a clip of a selection of two or more, the keys, the star plate and the menu act on every
//! selected clip, and a key rests where its menu entry rests (`super::menu`); the star shows
//! whether every selected clip is a favourite.

use std::path::Path;

use backspin_contract::place::Badge;
use backspin_contract::view::Picture;
use bsp_i18n::t;
use bsp_model::clip::ClipKind;
use bsp_model::ids::ClipId;
use bsp_model::settings::ExportPreset;
use bsp_store::library::ClipEntry;
use egui::accesskit::Role;
use egui::{
    Color32, FontId, Id, InputState, Key, Modifiers, PointerButton, Rect, Response, Sense, Ui,
    Vec2, WidgetInfo, pos2,
};
use ui_theme::keys;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_view::menu::{Choice, Whose};
use ui_view::{Own, Pictures};
use ui_widgets::elide;
use ui_widgets::feedback::skeleton::Loading;

use super::added::cards::{self, Face};
use super::added::heading::{self, Said};
use super::card::{self, Copies, Mark};
use super::menu;
use super::picture;
use crate::logic::derived::ClipTexts;
use crate::sources::Unplayable;
use crate::thumbs::Thumb;

/// The hero's words on its gradient (`padding: 30px 14px 12px`, 16/600 and 13 px), and the hovered
/// tile's (`padding: 28px 12px 10px`, 14/600 and 12 px).
const HERO_WORDS: Words = Words { top: 30.0, side: 14.0, bottom: 12.0, title: 16.0, note: 13.0 };
const HOVER_WORDS: Words = Words { top: 28.0, side: 12.0, bottom: 10.0, title: 14.0, note: 12.0 };
/// The small line under the title, or alone at rest (our own numbers): 12 px, its picture 18.
const UNDER_SIZE: f32 = 12.0;
const UNDER_PICTURE: f32 = 18.0;
const UNDER_GAP: f32 = tokens::GAP_6;
const UNDER_TOP: f32 = 20.0;
/// Between the title and the note when both share a line (our own number, the flex gap's room).
const WORDS_GAP: f32 = tokens::SPACE_S;

/// Between the last mark and the tile's edge or its plates.
const MARKS_END: f32 = tokens::SPACE_S;

/// The padding and type of words on a picture's bottom gradient.
#[derive(Clone, Copy)]
struct Words {
    top: f32,
    side: f32,
    bottom: f32,
    title: f32,
    note: f32,
}

/// What one tile shows.
#[expect(clippy::struct_excessive_bools, reason = "one flag per state the tile draws")]
pub(super) struct Tile<'a> {
    pub entry: &'a ClipEntry,
    pub texts: &'a ClipTexts,
    pub rect: Rect,
    pub is_hero: bool,
    pub thumb: Thumb,
    pub loading: Loading,
    pub is_pending: bool,
    /// The clip the user opened last: the accent ring.
    pub is_opened: bool,
    /// The details panel shows this clip: the white ring.
    pub is_shown: bool,
    /// The details panel is open: a click shows the clip there.
    pub has_panel: bool,
    /// The hover overlay stands over this tile: the tile itself stays at rest under it.
    pub has_overlay: bool,
    pub chosen: Chosen,
    /// Where the clip is (`super::card`).
    pub mark: &'a Mark,
    pub copies: Option<&'a dyn Copies>,
    /// The selection of two clips or more this clip is in, which its menu, keys and star act on
    /// (`menu::Facts::many`).
    pub many: Option<menu::Many>,
    /// The selected clips whose entries for the selection join this tile's menu
    /// (`menu::Facts::joined`).
    pub joined: &'a [ClipId],
    /// The export presets the menu's Export offers and what Re-encode's templates make
    /// (`menu::Export`).
    pub offered: (&'a [ExportPreset], Option<menu::Recordings<'a>>),
    /// What add-ons put into the menu (`menu::Facts::added`).
    pub added: Option<menu::Added<'a>>,
    /// What add-ons say on the card, and the group whose only clip it is.
    pub face: Face<'a>,
    pub single: Option<&'a Said>,
}

impl Tile<'_> {
    /// The user's title, else an add-on's, else the one from the clip's moments.
    fn title(&self) -> &str {
        let sidecar = &self.entry.sidecar;
        let own = sidecar.title.as_deref().is_some_and(|own| !own.trim().is_empty());
        // Which of two versions a clip is says only its own title.
        let own = own || sidecar.interrupted.is_some() || self.face.title.is_empty();
        if own { &self.texts.title } else { self.face.title }
    }

    /// The small line on the gradient: the add-on's while the tile is lit, the group's of a single
    /// clip.
    fn under(&self, is_lit: bool) -> Option<Under<'_>> {
        if is_lit && !self.face.line.is_empty() {
            let picture = self.face.picture;
            return Some(Under { picture, strong: "", quiet: self.face.line, chip: None, is_lit });
        }
        let said = self.single?;
        let own = &said.group()?.heading;
        let picture = own.picture.as_ref().map(|own| (said.added.addon.as_str(), own));
        let (quiet, chip) =
            if said.is_of_all() { ("", None) } else { (own.line.as_str(), own.chips.first()) };
        Some(Under { picture, strong: &own.title, quiet, chip, is_lit })
    }
}

/// The small line on a picture's gradient: a round picture, words in two inks, and the group's first
/// short word, the result of a match. That one always has its room: with its word where all of the
/// line fits, else as its dot, and the quiet words end before it. While the tile is lit the word
/// stands in any case and says what the dot means.
struct Under<'a> {
    picture: Option<(&'a str, &'a Picture)>,
    strong: &'a str,
    quiet: &'a str,
    chip: Option<&'a Badge>,
    is_lit: bool,
}

/// The tile in the page's multi-selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Chosen {
    /// Nothing is selected.
    Idle,
    /// Other clips are selected: the tile shows its check and a click toggles it.
    Selecting,
    Selected,
}

/// What the user asked of a tile this frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    /// Play it in the viewer.
    Open,
    /// Show it in the details panel (a click while the panel is open).
    Show,
    /// Open the details panel on it (I, Edit details).
    Details,
    /// The details panel with its name field focused (F2, Rename).
    Rename,
    Trim,
    /// Split into clips: the long recording cut into the clips its game's auto clip rules make.
    Split,
    OpenFolder,
    Favourite(bool),
    Reveal,
    CopyFile,
    /// The preset at this place of the presets: the clip, or the selection it is in, is exported
    /// (`super::menu`, Export).
    Export(usize),
    /// "Edit presets…" under Export's presets: Settings, Export.
    EditPresets,
    /// The template at this place of `Template::ALL`: the clip, or the selection it is in, is
    /// re-encoded in place (`super::menu`, Re-encode).
    Recode(usize),
    Delete,
    /// Add the clip to the selection or drop it.
    Toggle,
    /// Select the range from the anchor to this clip, instead of the selection or added to it.
    Range {
        is_added: bool,
    },
    /// Shift+arrow: extend the range to the tile in that direction.
    Extend(Step),
    /// What a storage offers in the menu (`super::menu::stored`).
    Stored(Whose),
    /// What an add-on has in the menu (`super::added::menu`).
    Added(Choice),
    /// A click on a clip that needs its add-on: the way to the add-ons.
    Blocked,
    /// "Try again" on a failed upload: the add-on that failed it uploads it again.
    Retry,
}

impl From<Choice> for Ask {
    fn from(choice: Choice) -> Self {
        Self::Added(choice)
    }
}

/// A direction on the wall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    Left,
    Right,
    Up,
    Down,
}

#[expect(clippy::struct_excessive_bools, reason = "one flag per thing the frame tells the grid")]
pub(super) struct Out {
    /// The pointer is on a tile that can play: a rest counts.
    pub is_hovered: bool,
    /// The tile's menu is open: no overlay covers the tile meanwhile.
    pub is_menu_open: bool,
    /// The user is about to open it: the add-ons are asked for their entries.
    pub may_open: bool,
    /// A drag of the tile started: its clips go onto the page's drag (`super::drag_out`).
    pub is_dragged: bool,
    pub ask: Option<Ask>,
}

pub(crate) fn tile_id(clip: ClipId) -> Id {
    Id::unique(("library tile", clip))
}

/// The words on the picture: a hero's title, a lit tile's title and length, and what an add-on says.
fn on_picture(ui: &Ui, tile: &Tile<'_>, is_lit: bool, pictures: Option<&mut (dyn Pictures + '_)>) {
    let frame = tile.rect;
    if tile.is_hero {
        words(ui, frame, HERO_WORDS, (tile.title(), t!("tile.best")), 0.0);
        return;
    }
    let line = tile.under(is_lit);
    let lift = line.as_ref().map_or(0.0, |_| UNDER_PICTURE + UNDER_GAP);
    if is_lit {
        let length = tile.entry.sidecar.duration.to_string();
        words(ui, frame, HOVER_WORDS, (tile.title(), &length), lift);
    } else if line.is_some() {
        let height = UNDER_TOP + UNDER_PICTURE + HOVER_WORDS.bottom;
        picture::gradient(ui, frame, height, picture::GRADIENT_ALPHA);
    }
    if let Some(line) = line {
        under(ui, frame, &line, pictures);
    }
}

pub(super) fn show(
    ui: &mut Ui,
    tile: &Tile<'_>,
    pictures: Option<&mut (dyn Pictures + '_)>,
) -> Out {
    ui_widgets::within(ui, tile.rect, |ui| {
        if tile.is_pending {
            ui.multiply_opacity(tokens::PENDING_OPACITY);
        }
        let id = tile_id(tile.entry.id);
        let is_selected = tile.chosen == Chosen::Selected;
        // Space toggles the selection; taken before the tile's click reads it as a press.
        let spaced = ui.memory(|memory| memory.has_focus(id))
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Space));
        // A clip only on a copy has no video here to fail: its mark tells where it is.
        let broken = match tile.thumb {
            Thumb::Failed(reason) if tile.mark.is_here => Some(reason),
            Thumb::Failed(_) | Thumb::Ready { .. } | Thumb::Loading => None,
        };
        // A tile that cannot play takes clicks for its menu, but no focus: its button does.
        // A tile that can play drags its clip (or the selection) onto the rail or out of the window.
        let sense = if broken.is_some() { Sense::CLICK } else { Sense::click_and_drag() };
        let response = ui.interact(tile.rect, id, sense);
        response.widget_info(|| {
            WidgetInfo::labeled(Role::Button, broken.is_none(), spoken(tile, broken))
        });
        ui.ctx().accesskit_node_builder(id, |node| node.set_selected(is_selected));
        let frame = tile.rect;
        picture::paint(ui, frame, tile.thumb, tile.loading);
        let folder_button =
            broken.map(|reason| picture::veil(ui, frame, reason, folder(tile.entry)));
        let is_pointed = ui.rect_contains_pointer(frame) && !tile.has_overlay;
        let has_keyboard =
            response.has_focus() || folder_button.as_ref().is_some_and(Response::has_focus);
        let is_menu_open = menu::is_open(ui, &response);
        let is_lit = (is_pointed || has_keyboard) && broken.is_none();
        if broken.is_none() {
            on_picture(ui, tile, is_lit, pictures);
        }
        rings(ui, tile, (is_lit || is_menu_open || tile.is_shown || is_selected, frame));
        let mut ask = None;
        if is_lit && !tile.has_overlay {
            ask = plates(ui, tile, &response);
        }
        let is_selecting = ui.input(|input| input.modifiers.command);
        let has_check = (is_lit && is_selecting) || tile.chosen != Chosen::Idle;
        let checked =
            has_check && picture::check(ui, (id, frame), (is_selected, tile.title())).clicked();
        let (retried, after) = card::paint(ui, (tile.entry.id, frame), tile.mark, has_check);
        // The plates of a lit tile stand at the right end of the corner row.
        let [star, _] = picture::plates(frame);
        let right = if is_lit { star.left() } else { frame.right() } - MARKS_END;
        cards::paint(ui, (id, frame), (after, right), &tile.face.badges);
        if folder_button.as_ref().is_some_and(Response::clicked) {
            ask = Some(Ask::OpenFolder);
        }
        if checked || spaced {
            ask = Some(Ask::Toggle);
        }
        if retried {
            ask = Some(Ask::Retry);
        }
        let facts = facts(tile);
        let [_, more] = picture::plates(frame);
        let keyed = has_keyboard.then(|| keys(ui, &response, Some(more), &facts)).flatten();
        let chosen = menu::show(ui, &response, &facts);
        if ask.is_none() {
            ask = click(ui, (tile.chosen, tile.has_panel), &response, broken.is_some());
        }
        if ask == Some(Ask::Open) && tile.mark.blocked.is_some() {
            ask = Some(Ask::Blocked);
        }
        let is_open_now = menu::is_open(ui, &response);
        let may_open = may_open(ui, &response, tile.rect);
        let is_menu_open = is_menu_open || is_open_now;
        let is_dragged = response.drag_started();
        if let Some(reason) = broken {
            tooltip(response, tile, reason);
        } else if let Some(why) = &tile.mark.blocked {
            response.on_hover_text(why.as_str());
        }
        // A pointer on a plate or on the check aims at that button, not at the clip: no rest
        // counts there, so no preview covers the button it is about to click.
        let on_button = is_lit && on_buttons(ui, frame, !tile.has_overlay, has_check);
        Out {
            // A clip only on a copy rests like one here: its preview streams (`grid`,
            // `rests_long`). One whose copy cannot be reached has nothing to play.
            is_hovered: is_pointed && broken.is_none() && !on_button && tile.mark.plays(),
            is_menu_open,
            may_open,
            is_dragged,
            ask: ask.or(chosen).or(keyed),
        }
    })
}

/// The rings around the tile: the accent one of the clip opened last, the white one while it
/// is lit, its menu is open, the panel shows it or it is selected.
fn rings(ui: &Ui, tile: &Tile<'_>, (is_ringed, frame): (bool, Rect)) {
    if is_ringed {
        picture::ring(ui, frame, theme::DARK.text_primary);
    } else if tile.is_opened {
        picture::ring(ui, frame, theme::palette(ui.ctx()).accent);
    }
}

/// The title and its note on the bottom gradient of `frame` in `look`: the title at the left,
/// the note at the right, on one baseline row.
/// `lift` is the room left under them for the small line.
fn words(ui: &Ui, frame: Rect, look: Words, (title, note): (&str, &str), lift: f32) {
    let title_font = TypeRole::Lead.font_at(look.title);
    let note_font = TypeRole::Body.font_at(look.note);
    let height = look.top + ui_theme::text::rows_height(ui.ctx(), &title_font, 1);
    let height = height + look.bottom + lift;
    picture::gradient(ui, frame, height, picture::GRADIENT_ALPHA);
    let dark = theme::DARK;
    let bottom = frame.bottom() - look.bottom - lift;
    let room = frame.width() - 2.0 * look.side;
    let note_width =
        ui_theme::text::line(ui, note, note_font.clone(), dark.text_strong, room).size().x;
    let note_left = frame.right() - look.side - note_width;
    picture::words(ui, (note_left, bottom), note, (note_font, dark.text_strong), note_width);
    let title_room = (note_left - WORDS_GAP - frame.left() - look.side).max(0.0);
    picture::words(
        ui,
        (frame.left() + look.side, bottom),
        title,
        (title_font, dark.text_primary),
        title_room,
    );
}

/// Draws `line` at the bottom of `frame`, on the gradient painted before.
fn under(ui: &Ui, frame: Rect, line: &Under<'_>, pictures: Option<&mut (dyn Pictures + '_)>) {
    let dark = theme::DARK;
    let row = Rect::from_min_max(
        pos2(frame.left() + HOVER_WORDS.side, frame.bottom() - HOVER_WORDS.bottom - UNDER_PICTURE),
        pos2(frame.right() - HOVER_WORDS.side, frame.bottom() - HOVER_WORDS.bottom),
    );
    let mut left = row.left();
    if let (Some(picture), Some(pictures)) = (line.picture, pictures) {
        let at = Rect::from_min_size(row.min, Vec2::splat(UNDER_PICTURE));
        if heading::paint_picture(ui, pictures, picture, (at, tokens::RADIUS_PILL)) {
            left = at.right() + UNDER_GAP;
        }
    }
    let strong = (TypeRole::Lead.font_at(UNDER_SIZE), dark.text_primary);
    let quiet = (TypeRole::Body.font_at(UNDER_SIZE), dark.text_strong);
    let small = quiet.0.clone();
    let words = [(line.strong, strong), (line.quiet, quiet)];
    let wide = |(words, (font, _)): &(&str, (FontId, Color32))| {
        if words.is_empty() { 0.0 } else { elide::width(ui, words, font.clone()) + UNDER_GAP }
    };
    let wants: f32 = words.iter().map(wide).sum();
    let chip = line.chip.map(|chip| (chip, heading::chip_wide(ui, chip, small.clone())));
    let word = chip.filter(|(_, wide)| line.is_lit || wants + wide <= row.right() - left);
    let dot = line.chip.and_then(|chip| heading::tone(chip.tone, &dark));
    let end = match (word, dot) {
        (Some((_, wide)), _) => row.right() - wide - UNDER_GAP,
        (None, Some(_)) => row.right() - heading::DOT - UNDER_GAP,
        (None, None) => row.right(),
    };
    for (words, (font, ink)) in words {
        if words.is_empty() || left >= end {
            continue;
        }
        let galley = ui_theme::text::line(ui, words, font, ink, end - left + 0.5);
        let at = pos2(left, row.center().y - galley.size().y / 2.0);
        left += galley.size().x + UNDER_GAP;
        ui.painter().galley(at, galley, ink);
    }
    let at = pos2(left, row.center().y);
    match (word, dot) {
        (Some((chip, _)), _) => heading::paint_chip(ui, at, (chip, small), &dark),
        (None, Some(color)) => heading::paint_dot(ui, at, color),
        (None, None) => {}
    }
}

/// Whether the secondary button goes down on the tile, or the pointer is on its More plate.
fn may_open(ui: &Ui, response: &Response, frame: Rect) -> bool {
    response.contains_pointer()
        && ui.input(|input| {
            let [_, more] = picture::plates(frame);
            let is_on_more = input.pointer.latest_pos().is_some_and(|at| more.contains(at));
            is_on_more || input.pointer.button_down(PointerButton::Secondary)
        })
}

/// The star and More plates of a lit tile; what a click on one asks.
fn plates(ui: &Ui, tile: &Tile<'_>, response: &Response) -> Option<Ask> {
    let [star_rect, more_rect] = picture::plates(tile.rect);
    let is_favourite = is_starred(tile);
    let star_name = if is_favourite { t!("tile.unstar") } else { t!("tile.star") };
    let star = picture::plate(
        ui,
        response.id.with("star"),
        star_rect,
        (icons::STAR, is_favourite),
        star_name,
    );
    let more_name = t!("tile.more", title = tile.title());
    let more = picture::plate(
        ui,
        response.id.with("more"),
        more_rect,
        (icons::DOTS_THREE, false),
        &more_name,
    );
    if more.clicked() {
        menu::toggle_below(ui, response, more_rect);
    }
    let star = star.on_hover_text(star_name);
    let ask = Ask::Favourite(!is_favourite);
    (star.clicked() && menu::allows(&facts(tile), &ask)).then_some(ask)
}

/// Whether the tile's star is lit: its clip is a favourite, or every clip of the selection it is
/// in is (module doc).
fn is_starred(tile: &Tile<'_>) -> bool {
    is_all_starred(&facts(tile))
}

fn is_all_starred(facts: &menu::Facts<'_>) -> bool {
    facts.many.map_or(facts.is_favourite, |many| many.is_all_starred)
}

/// Whether the pointer is on the plates (with the gap between them) of `frame`, while
/// `has_plates`, or on its check, while `has_check`.
fn on_buttons(ui: &Ui, frame: Rect, has_plates: bool, has_check: bool) -> bool {
    let [star, more] = picture::plates(frame);
    (has_plates && ui.rect_contains_pointer(star.union(more)))
        || (has_check && ui.rect_contains_pointer(picture::check_rect(frame)))
}

/// What the hover overlay grown from the tile of `clip` asks: the overlay is the tile grown, so
/// a click on it asks what a click on the tile asks, and a secondary click opens the tile's menu
/// at the pointer (`response` is the overlay's); and whether the menu is open or about to.
pub(super) fn on_overlay(
    ui: &Ui,
    response: &Response,
    facts: &menu::Facts<'_>,
    (chosen, has_panel): (Chosen, bool),
) -> (Option<Ask>, bool) {
    let mut owner = response.clone();
    owner.id = tile_id(facts.clip);
    let is_pressed = ui.input(|input| input.pointer.button_down(PointerButton::Secondary));
    let chosen_item = menu::show(ui, &owner, facts);
    let opens = (response.contains_pointer() && is_pressed) || menu::is_open(ui, &owner);
    (click(ui, (chosen, has_panel), response, false).or(chosen_item), opens)
}

/// What the user asks of a clip that an add-on draws (`super::card::rows`), at `response`: what is
/// asked of its tile, but for what the add-on has there of its `own`. Its menu opens under it.
pub(super) fn on_row(
    ui: &Ui,
    response: &Response,
    own: Own,
    facts: &menu::Facts<'_>,
    (chosen, has_panel): (Chosen, bool),
) -> Out {
    let has_keyboard = response.has_focus();
    // egui has read Space as a click on it already.
    let is_spaced = has_keyboard && ui.input(|input| input.key_pressed(Key::Space));
    let below = (!own.has_menu).then_some(response.rect);
    let keyed = has_keyboard.then(|| keys(ui, response, below, facts)).flatten();
    let picked = (!own.has_menu).then(|| menu::show(ui, response, facts)).flatten();
    let clicked = match click(ui, (chosen, has_panel), response, false) {
        _ if is_spaced => Some(Ask::Toggle),
        Some(Ask::Open) if facts.is_blocked => Some(Ask::Blocked),
        clicked => clicked,
    };
    let is_pressed = ui.input(|input| input.pointer.button_down(PointerButton::Secondary));
    Out {
        is_hovered: response.hovered(),
        is_menu_open: menu::is_open(ui, response),
        may_open: response.contains_pointer() && is_pressed && !own.has_menu,
        is_dragged: response.drag_started() && !own.is_carried,
        ask: clicked.or(picked).or(keyed),
    }
}

/// What the menu of `tile` depends on.
fn facts<'a>(tile: &Tile<'a>) -> menu::Facts<'a> {
    menu::Facts {
        clip: tile.entry.id,
        is_favourite: tile.entry.sidecar.favourite,
        is_pending: tile.is_pending,
        is_here: tile.mark.is_here,
        is_blocked: tile.mark.blocked.is_some(),
        is_recording: tile.entry.sidecar.kind == ClipKind::Recording,
        is_selected: tile.chosen == Chosen::Selected,
        many: tile.many,
        copies: tile.copies,
        joined: tile.joined,
        export: card::answer::export_of(tile.offered, tile.entry, tile.many),
        added: tile.added,
    }
}

/// What a click on the tile asks (module doc): a pointer click with Ctrl or Shift, or any while
/// a selection exists, selects; with the panel open a plain click shows the clip there and a
/// double click plays it; else a plain click and Enter play a clip that can play.
fn click(
    ui: &Ui,
    (chosen, has_panel): (Chosen, bool),
    response: &Response,
    is_broken: bool,
) -> Option<Ask> {
    let by_pointer = response.clicked_by(PointerButton::Primary);
    if by_pointer {
        let modifiers = ui.input(|input| input.modifiers);
        if modifiers.shift {
            return Some(Ask::Range { is_added: modifiers.command });
        }
        if modifiers.command || chosen != Chosen::Idle {
            return Some(Ask::Toggle);
        }
        if has_panel && !is_broken {
            let is_double = response.double_clicked();
            return Some(if is_double { Ask::Open } else { Ask::Show });
        }
    }
    (response.clicked() && !is_broken).then_some(Ask::Open)
}

/// The keys of a clip while its tile has the keyboard (module doc); those for its menu open it under
/// `below`, where it has one. A key rests where its menu entry rests ([`menu::allows`]): the writes
/// while one runs, the file keys without the video here, the keys of one clip on a selection.
fn keys(ui: &Ui, response: &Response, below: Option<Rect>, facts: &menu::Facts<'_>) -> Option<Ask> {
    let ctx = ui.ctx();
    let step = ui.input_mut(|input| {
        [
            (Key::ArrowLeft, Step::Left),
            (Key::ArrowRight, Step::Right),
            (Key::ArrowUp, Step::Up),
            (Key::ArrowDown, Step::Down),
        ]
        .into_iter()
        .find(|(key, _)| input.consume_key(Modifiers::SHIFT, *key))
        .map(|(_, step)| step)
    });
    if let Some(step) = step {
        return Some(Ask::Extend(step));
    }
    let is_menu_key = |input: &mut InputState| {
        input.consume_key(Modifiers::SHIFT, Key::F10)
            || input.consume_key(Modifiers::NONE, Key::Menu)
    };
    if let Some(below) = below.filter(|_| ui.input_mut(is_menu_key)) {
        menu::open_below(ui, response, below);
        ui_widgets::focus::use_keyboard(ctx);
        return None;
    }
    if ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::C)) {
        return menu::allows(facts, &Ask::CopyFile).then_some(Ask::CopyFile);
    }
    // X: the menu with Export's presets open, where Export does not rest.
    if let Some(below) = below.filter(|_| keys::plain_key(ctx, Key::X)) {
        if menu::allows(facts, &Ask::Export(0)) {
            menu::open_export_below(ui, response, below, facts);
        }
        return None;
    }
    [
        (Key::F, Ask::Favourite(!is_all_starred(facts))),
        (Key::F2, Ask::Rename),
        (Key::I, Ask::Details),
        (Key::Delete, Ask::Delete),
    ]
    .into_iter()
    .find(|(key, _)| keys::plain_key(ctx, *key))
    .map(|(_, ask)| ask)
    .filter(|ask| menu::allows(facts, ask))
}

/// The folder a clip's video lies in.
fn folder(entry: &ClipEntry) -> &Path {
    entry.video_path.parent().unwrap_or(&entry.video_path)
}

/// Why the clip cannot play and where it was looked for. Built only while the tooltip shows.
fn tooltip(response: Response, tile: &Tile<'_>, reason: Unplayable) {
    response.on_hover_ui(|ui| {
        let place = reason.place(folder(tile.entry));
        ui.label(format!("{}\n{}\n{place}", tile.texts.title, reason.sentence()));
    });
}

/// What a screen reader says for the tile: "Headshot, Counter-Strike 2, 0:45, 21:30", then
/// "best of the day" on a hero, "favourite" when starred, and why it cannot play and where when
/// it cannot.
fn spoken(tile: &Tile<'_>, broken: Option<Unplayable>) -> String {
    let mut said = format!("{}, {}", tile.title(), tile.texts.meta);
    if let Some(over) = tile.single {
        said.push_str(", ");
        said.push_str(&heading::sentence(&over.heading(), None));
    }
    if tile.is_hero {
        said.push_str(", ");
        said.push_str(t!("tile.spoken.best"));
    }
    if tile.entry.sidecar.favourite {
        said.push_str(", ");
        said.push_str(t!("tile.spoken.favourite"));
    }
    said.push_str(&card::spoken(tile.mark));
    said.push_str(&cards::spoken(&tile.face));
    if let Some(reason) = broken {
        let why = format!("{} {}", reason.sentence(), reason.place(folder(tile.entry)));
        said.push_str(", ");
        said.push_str(&t!("tile.spoken.broken", why));
    }
    said
}

//! The window that starts a move of clips (`super::super::moving::plan`, whose plain data it draws):
//! from where, "Where to?" as tiles, the place they lead to, whether the copies stay, one sentence
//! for what stands in the way, and the button that says what happens with how many clips.
//!
//! - **The rows** are of one kind (`super::move_rows`): from where, where to, whether the copies
//!   stay, and the sentence. The one for the goal shows for every goal, and the sentence always says
//!   something, so nothing moves with the choice or with what stands in the way.
//! - **The tiles** are one choice ([`Role::RadioButton`]): the icon over the name over how it stands,
//!   [`TILES`] in a row. One that is not set up yet leads to where the user changes that.
//! - **The question** before a move that deletes takes the window's place, with the focus on
//!   Cancel; a no brings the window back as it was.
//! - The title, the sentence and the foot always show; the choice between them scrolls on a small
//!   window.
//!
//! The window that lists the clips of a move (`super::move_list`) opens and closes here too.

use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{Context, Id, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::{self, tokens, tokens::TypeRole};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::menu::{self, Entry};
use ui_widgets::controls::tabs;
use ui_widgets::layout::dialog::{self, Answer, Focus, Question};
use ui_widgets::layout::row;

use super::super::moving::Moves;
use super::super::moving::plan::{self, Asked, Shown, Tile};
use super::super::moving::view::{self, Tone};
use super::move_pictures::Sources;
use super::move_rows::{self as rows, Ink, words};
use super::{move_card, move_list, places};
use crate::app::App;
use crate::app::nav::Page;

/// The window's width (our own): the longest name of a place fits a tile in every language.
const WIDTH: f32 = 600.0;
/// Tiles in a row.
const TILES: usize = 4;
/// Over a tile's icon and under its last line.
const TILE_PAD_Y: f32 = tokens::GAP_10;
/// Between a tile's name and the line under it (the settings rows').
const LINE_GAP: f32 = 3.0;
/// What of the window's height stands around the part that scrolls: the dialog's padding, its
/// title, sentence and foot, and the space over and under it.
const AROUND: f32 = 150.0 + tokens::SPACE_L + rows::BOX;

/// Carries out what the user `asked` of the page's card, then draws the window while it is open and
/// carries out what the user asks of that. It belongs to the add-ons' pages: leaving them closes
/// it.
pub fn show(app: &mut App, ctx: &Context, asked: Option<move_card::Asked>) {
    match asked {
        Some(move_card::Asked::Open) => {
            let id = places::storage_on(app, app.history.current()).map(|own| own.id.clone());
            if let Some(id) = id {
                plan::open(app, id);
            }
        }
        Some(move_card::Asked::Move(asked)) => view::run(app, ctx, asked),
        None => {}
    }
    if !matches!(app.history.current(), Page::OwnSettings(_)) {
        app.moves.window = None;
        app.moves.close_list();
        return;
    }
    list(app, ctx);
    if app.moves.window.is_none() {
        return;
    }
    plan::follow(app, ctx);
    let Some(shown) = plan::shown(app) else { return };
    let asked = match &shown.question {
        Some((lines, is_new)) => {
            plan::has_asked(app);
            question(ctx, lines, *is_new)
        }
        None => window(ctx, &shown),
    };
    if let Some(asked) = asked {
        plan::run(app, ctx, asked);
    }
}

/// The window that lists the clips of the move, while it is open.
fn list(app: &mut App, ctx: &Context) {
    let Some(headings) = app.moves.lists.is_some().then(|| view::headings(app)).flatten() else {
        return;
    };
    let now = (app.sources.clock.wall_now(), (app.sources.utc_offset_minutes)());
    let Moves { lists: Some(lists), laid, .. } = &mut app.moves else { return };
    let mut sources = Sources { library: &app.library, shelf: &mut app.pictures };
    if move_list::show(ctx, (lists, laid), &headings, &mut sources, now) {
        app.moves.close_list();
    }
}

fn question(ctx: &Context, lines: &[String], is_new: bool) -> Option<Asked> {
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let (title, lines) = lines.split_first()?;
    let question = Question {
        id: Id::unique("move clips question"),
        title,
        lines,
        yes: t!("moves.yes"),
        is_destructive: true,
        focus: Focus::No,
        is_new,
    };
    match dialog::ask(ctx, &question) {
        Answer::Yes => Some(Asked::Yes),
        Answer::No => Some(Asked::No),
        Answer::Open => None,
    }
}

fn window(ctx: &Context, shown: &Shown) -> Option<Asked> {
    let height = (ctx.content_rect().height() - AROUND).max(tokens::ROW_CONTROL);
    let modal = dialog::show(ctx, Id::unique("move clips"), WIDTH, |ui| {
        dialog::title(ui, &shown.title);
        dialog::gap(ui);
        let area = ScrollArea::vertical().id_salt("move clips choice").max_height(height);
        let asked = area.auto_shrink([false, true]).show(ui, |ui| choice(ui, shown)).inner;
        dialog::gap(ui);
        let asked = said(ui, shown).or(asked);
        let pressed = dialog::foot(ui, |ui| {
            let button = Button::primary(&shown.starts);
            let start = ui.add_enabled_ui(shown.can_start, |ui| button.show(ui)).inner;
            let cancel = Button::secondary(t!("moves.cancel")).show(ui);
            if start.clicked() {
                Some(Asked::Start)
            } else {
                cancel.clicked().then_some(Asked::Close)
            }
        });
        asked.or(pressed)
    });
    let is_left = modal.should_close();
    modal.inner.or_else(|| is_left.then_some(Asked::Close))
}

/// Everything between the title and the sentence.
fn choice(ui: &mut Ui, shown: &Shown) -> Option<Asked> {
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let (icon, name, amount) = &shown.from;
    let from = t!("moves.from", place = name);
    let mut asked = rows::place(ui, (*icon, &from, amount), |ui| sources(ui, shown));
    dialog::gap(ui);
    words(ui, t!("moves.where_to"), (TypeRole::Small.font(), Ink::Quiet));
    ui.add_space(tokens::SPACE_XS);
    asked = tiles(ui, &shown.tiles).or(asked);
    ui.add_space(tokens::SPACE_S);
    asked = target(ui, shown).or(asked);
    dialog::gap(ui);
    copies(ui, shown).or(asked)
}

/// The other places the clips can come from, behind "Change", when there are any.
fn sources(ui: &mut Ui, shown: &Shown) -> Option<Asked> {
    if shown.sources.len() < 2 {
        return None;
    }
    let button = Button::secondary(t!("moves.change")).named(t!("moves.change_from")).show(ui);
    if button.clicked() {
        menu::toggle_below(ui, &button);
    }
    if !menu::is_open(ui, &button) {
        return None;
    }
    let current = &shown.from.1;
    let entries: Vec<Entry<'_>> =
        shown.sources.iter().map(|(_, name)| Entry::check(name, name == current)).collect();
    let picked = menu::context_menu(ui, &button, entries)?;
    shown.sources.get(picked).map(|(id, _)| Asked::From(id.clone()))
}

/// The goals (module doc).
fn tiles(ui: &mut Ui, tiles: &[Tile]) -> Option<Asked> {
    #[expect(clippy::cast_precision_loss, reason = "four tiles")]
    let count = TILES as f32;
    let width = (ui.available_width() - tokens::SPACE_S * (count - 1.0)) / count;
    let mut asked = None;
    for (index, group) in tiles.chunks(TILES).enumerate() {
        if index > 0 {
            ui.add_space(tokens::SPACE_S);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = tokens::SPACE_S;
            for shown in group {
                if tile(ui, shown, width) {
                    asked = Some(shown.asks.clone());
                }
            }
        });
    }
    asked
}

/// One goal `width` wide; whether it was picked.
fn tile(ui: &mut Ui, tile: &Tile, width: f32) -> bool {
    let palette = theme::palette(ui.ctx());
    let (name_font, line_font) = (TypeRole::Control.font(), TypeRole::Small.font());
    let to_name = TILE_PAD_Y + tokens::ICON + tokens::SPACE_S;
    let to_line = to_name + text::normal_line_height(ui.ctx(), &name_font) + LINE_GAP;
    let height = to_line + text::normal_line_height(ui.ctx(), &line_font) + TILE_PAD_Y;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let said = if tile.line.is_empty() {
        tile.name.clone()
    } else {
        format!("{}, {}", tile.name, tile.line)
    };
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, tile.is_picked, &said));
    let (ground, edge, quiet) = if tile.is_picked {
        (palette.selection, Stroke::new(1.5, palette.accent), palette.text_strong)
    } else {
        (palette.panel, Stroke::new(1.0, palette.line), palette.text_secondary)
    };
    let radius = tokens::RADIUS_CONTROL;
    let fill = row::state_fill(ui, &response, ground);
    ui.painter().rect(rect, radius, fill, edge, StrokeKind::Inside);
    let left = rect.left() + rows::INSET;
    let half = tokens::ICON / 2.0;
    let center = pos2(left + half, rect.top() + TILE_PAD_Y + half);
    ui_widgets::glyph::paint(ui, tile.icon, center, tokens::ICON, quiet);
    let room = (width - 2.0 * rows::INSET).max(1.0);
    let name = text::line(ui, &tile.name, name_font, palette.text_primary, room);
    let line = text::line(ui, &tile.line, line_font, quiet, room);
    let is_cut = name.elided || line.elided;
    ui.painter().galley(pos2(left, rect.top() + to_name), name, palette.text_primary);
    ui.painter().galley(pos2(left, rect.top() + to_line), line, quiet);
    ui_widgets::focus::ring_inside(ui, &response, rect, radius);
    let is_picked = response.clicked();
    if is_cut {
        response.on_hover_text(said);
    }
    is_picked
}

/// Where the clips go: the picked place and, for a folder, the button that picks one.
fn target(ui: &mut Ui, shown: &Shown) -> Option<Asked> {
    let target = &shown.target;
    rows::place(ui, (target.icon, &target.name, &target.line), |ui| {
        let (label, name) = target.button?;
        Button::secondary(label).named(name).show(ui).clicked().then_some(Asked::PickFolder)
    })
}

/// Whether the copies in the first place stay.
fn copies(ui: &mut Ui, shown: &Shown) -> Option<Asked> {
    rows::place(ui, (shown.from.0, &shown.copies, ""), |ui| {
        let labels = [t!("moves.keep"), t!("moves.delete")];
        let mut picked = usize::from(shown.is_delete);
        let changed = tabs::segmented(ui, tabs::Segments::Row, &labels, &mut picked);
        let delete = picked == 1;
        (changed && delete != shown.is_delete).then_some(Asked::Delete(delete))
    })
}

/// The one sentence and its button (module doc).
fn said(ui: &mut Ui, shown: &Shown) -> Option<Asked> {
    let said = &shown.said;
    let tone = if said.is_warning { Tone::Warning } else { Tone::Quiet };
    rows::message(ui, (&said.words, tone), |ui| {
        let (label, name, asks) = said.fix.as_ref()?;
        Button::secondary(label).named(name).show(ui).clicked().then(|| asks.clone())
    })
}

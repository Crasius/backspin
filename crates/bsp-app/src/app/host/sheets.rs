//! What add-ons opened over the app ([`Op::Sheet`]): a small one at what was picked, a dialog, and a
//! stage over all of the window.
//!
//! - **Small ones and dialogs**: the one that opened last shows. A small one stands under what the user
//!   picked in the add-on ([`ui_view::Picked`]) like the app's own popovers, without a name: it says no
//!   more than what was picked said.
//! - **A stage** stands over the page or the Viewer and under everything else of the app: dialogs,
//!   questions, menus and quiet lines. There is one at a time, and another one takes its place. The film
//!   of the Viewer pauses when it opens, and Esc leads back to that; the Viewer hears no key while
//!   something of an add-on stands over it.
//! - **Leaving asks first** where the add-on said that something would be lost
//!   ([`sheet::unsaved`]): Esc, the X, a click beside a stage, its arrows, another stage in its place,
//!   the window closing. It is known before the user leaves, so nobody waits for the add-on. What the
//!   add-on closes itself closes at once.
//! - **An add-on that stops** leaves its stage where it is, and the app says so there until the user
//!   closes it or starts the add-on again. What was typed in it went with the add-on, so it is never
//!   filled again. A dialog goes with its add-on, and so does a stage whose add-on was switched off.
//!
//! Closing one ends what the add-on did in it: the answer to its ask is that it is closed.

use backspin_contract::op::{Op, SheetKind};
use backspin_contract::place::{Contribution, Place};
use bsp_i18n::t;
use egui::{
    Align, Area, Context, Id, Key, Layout, Modifiers, Order, Rect, Sense, Ui, UiKind, Vec2,
    ViewportCommand,
};
use ui_theme::theme::motion;
use ui_theme::theme::tokens;
use ui_view::sheet::{self, Leave, Open};
use ui_view::{Added, Painter, Picked, looks, popup};
use ui_widgets::feedback::states::{self, Ways};
use ui_widgets::layout::dialog::{self, Answer, Focus, Question};
use ui_widgets::layout::stage::Way;

use super::asks::{done, from, name_of};
use super::manage::list::Asked;
use super::parts::AppParts;
use crate::app::App;

/// What stands over the app.
#[derive(Default)]
pub struct Sheets {
    /// The small ones and the dialogs, the newest last.
    over: Vec<Sheet>,
    stage: Option<Stage>,
    leaving: Option<Leaving>,
}

/// A sheet of an add-on's own.
struct Sheet {
    ask: u64,
    title: String,
    /// Where it was picked, for a small one that opens there.
    at: Option<Picked>,
    /// What gets the keyboard back.
    focus: Option<Id>,
    /// The sheet as a place the painter draws.
    added: Added,
}

struct Stage {
    sheet: Sheet,
    /// Its add-on stopped.
    has_ended: bool,
    /// The user said that they go there, whatever is lost.
    goes: Option<Way>,
}

impl Stage {
    const fn new(sheet: Sheet) -> Self {
        Self { sheet, has_ended: false, goes: None }
    }
}

/// The user leaves the sheet `ask`, and was asked whether what is in it may be lost.
struct Leaving {
    ask: u64,
    to: To,
    /// It was not drawn yet: its button gets the keyboard.
    is_new: bool,
}

/// Where the user goes from a sheet.
enum To {
    Closes,
    /// To the one before or after on a stage.
    Goes(Way),
    /// This stage takes its place.
    Opens(Box<Sheet>),
    /// The window closes.
    Quits,
}

impl Sheets {
    /// Whether something stands over the page.
    pub const fn is_open(&self) -> bool {
        !self.over.is_empty() || self.stage.is_some()
    }

    pub const fn has_stage(&self) -> bool {
        self.stage.is_some()
    }

    /// The host that asked is gone.
    pub fn forget(&mut self) {
        let stage = self.stage.as_ref().map(|own| own.sheet.ask);
        self.over.clear();
        if let Some(ask) = stage {
            self.cancel(ask);
        }
        self.leaving = None;
    }

    /// The add-on of `ask` waits no more: it stopped, or was switched off.
    pub fn cancel(&mut self, ask: u64) {
        self.over.retain(|own| own.ask != ask);
        if let Some(stage) = self.stage.as_mut().filter(|own| own.sheet.ask == ask) {
            stage.has_ended = true;
        }
        let is_about = |own: &mut Leaving| {
            own.ask == ask || matches!(&own.to, To::Opens(next) if next.ask == ask)
        };
        // There is nothing left to lose.
        if let Some(Leaving { to: To::Opens(next), .. }) = self.leaving.take_if(is_about)
            && next.ask != ask
        {
            self.stage = Some(Stage::new(*next));
        }
    }

    fn with_ask(&self, ask: u64) -> Option<&Sheet> {
        let stage = self.stage.as_ref().filter(|own| !own.has_ended).map(|own| &own.sheet);
        self.over.iter().chain(stage).find(|own| own.ask == ask)
    }

    fn take(&mut self, is_it: impl Fn(&Sheet) -> bool) -> Option<Sheet> {
        if let Some(at) = self.over.iter().position(&is_it) {
            return Some(self.over.remove(at));
        }
        self.stage.take_if(|own| is_it(&own.sheet)).map(|own| own.sheet)
    }
}

/// Every pass: a stage that stands for an add-on which is off by now goes.
pub fn follow(app: &mut App) {
    let places = &app.host.places;
    let is_on = |id: &str| places.addons().iter().any(|own| own.package.id == id && own.is_on);
    let is_known = places.is_known();
    app.host
        .asks
        .sheets
        .stage
        .take_if(|own| own.has_ended && is_known && !is_on(&own.sheet.added.addon));
}

/// Opens what `addon` asked for as `ask`.
pub fn open(app: &mut App, ctx: &Context, (ask, addon): (u64, String), op: Op) {
    let Op::Sheet { id, title, kind, .. } = op else { return };
    let contribution = Contribution::new(id, Place::Sheet, title.clone());
    let addon_name = name_of(app, &addon);
    let added = Added { addon, addon_name, stamp: 0, contribution };
    let own = Sheet { ask, title, at: None, focus: None, added };
    match kind {
        SheetKind::Dialog => app.host.asks.sheets.over.push(own),
        SheetKind::Popup => {
            let at = app.host.places.picked().unwrap_or_else(|| at_hand(ctx));
            app.host.asks.sheets.over.push(Sheet { at: Some(at), focus: at.from, ..own });
        }
        SheetKind::Stage => {
            app.stage.pause();
            app.players.pause();
            let sheets = &mut app.host.asks.sheets;
            if let Some(before) = &sheets.stage {
                let (before, focus) = (before.sheet.ask, before.sheet.focus);
                let next = Box::new(Sheet { focus, ..own });
                leave(app, ctx, before, To::Opens(next));
            } else {
                let focus = ctx.memory(egui::Memory::focused);
                sheets.stage = Some(Stage::new(Sheet { focus, ..own }));
            }
        }
    }
}

/// The add-on closes its sheet `id`: nobody asks.
pub fn close(app: &mut App, ctx: &Context, addon: &str, id: &str) {
    let is_it = |own: &Sheet| own.added.contribution.id == id && own.added.addon == addon;
    let sheets = &mut app.host.asks.sheets;
    if let Some(sheet) = sheets.take(is_it) {
        sheets.cancel(sheet.ask);
        closed(app, ctx, &sheet);
    }
}

/// Where the user is when nobody said where they picked: the pointer, else the window's middle.
fn at_hand(ctx: &Context) -> Picked {
    let pointer = ctx.input(|input| input.pointer.latest_pos());
    let at = pointer.unwrap_or_else(|| ctx.content_rect().center());
    Picked { rect: Rect::from_center_size(at, Vec2::ZERO), from: None }
}

/// In every pass, also of a minimized window, before anybody else holds a close of it: whether it was
/// taken back, since something on the stage would be lost.
pub fn holds_close(app: &mut App, ctx: &Context) -> bool {
    let (is_asked, is_minimized) = ctx.input(|input| {
        let viewport = input.viewport();
        (viewport.close_requested(), viewport.minimized.unwrap_or(false))
    });
    let sheets = &app.host.asks.sheets;
    let all = sheets.over.iter().chain(sheets.stage.as_ref().map(|own| &own.sheet));
    let loses = |own: &&Sheet| sheet::unsaved(&app.host.places, &own.added).is_some();
    let Some(ask) = all.rev().filter(|_| is_asked).find(loses).map(|own| own.ask) else {
        return false;
    };
    ctx.send_viewport_cmd(ViewportCommand::CancelClose);
    if is_minimized {
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
    }
    leave(app, ctx, ask, To::Quits);
    true
}

/// The user goes from the sheet `ask`: at once where nothing would be lost, and else once they said so.
fn leave(app: &mut App, ctx: &Context, ask: u64, to: To) {
    let (sheets, places) = (&mut app.host.asks.sheets, &app.host.places);
    let loses = |own: &Sheet| sheet::unsaved(places, &own.added).is_some();
    if !sheets.with_ask(ask).is_some_and(loses) {
        return left(app, ctx, ask, to);
    }
    let before = sheets.leaving.replace(Leaving { ask, to, is_new: true });
    // Of two stages that want its place the newer one waits for the answer.
    if let Some(Leaving { to: To::Opens(next), .. }) = before {
        done(app, next.ask);
    }
    ctx.request_repaint();
}

/// The user has left the sheet `ask`.
fn left(app: &mut App, ctx: &Context, ask: u64, to: To) {
    ctx.request_repaint();
    let sheets = &mut app.host.asks.sheets;
    if let To::Goes(way) = to {
        if let Some(stage) = &mut sheets.stage {
            stage.goes = Some(way);
        }
        return;
    }
    let before = sheets.take(|own| own.ask == ask);
    if let To::Opens(next) = to {
        sheets.stage = Some(Stage::new(*next));
        // The keyboard goes to the next one.
        if let Some(before) = before {
            done(app, before.ask);
        }
        return;
    }
    if let Some(before) = before {
        closed(app, ctx, &before);
    }
    if matches!(to, To::Quits) {
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
}

/// `sheet` is closed: its add-on hears it, and the keyboard goes back to where it was.
fn closed(app: &App, ctx: &Context, sheet: &Sheet) {
    done(app, sheet.ask);
    if let Some(focus) = sheet.focus {
        ctx.memory_mut(|memory| memory.request_focus(focus));
    }
}

/// Draws the stage, the dialog that opened last over it, and the question before the user leaves one of
/// them. `is_asked`: a question of an add-on stands over them.
pub fn show(app: &mut App, ctx: &Context, is_asked: bool) {
    let sheets = &app.host.asks.sheets;
    let is_covered = is_asked || sheets.leaving.is_some();
    let is_stage_covered = is_covered || !sheets.over.is_empty();
    show_stage(app, ctx, is_stage_covered);
    show_over(app, ctx, is_covered);
    show_question(app, ctx);
}

fn show_stage(app: &mut App, ctx: &Context, is_covered: bool) {
    let Some(stage) = &mut app.host.asks.sheets.stage else { return };
    let (goes, has_ended, ask) = (stage.goes.take(), stage.has_ended, stage.sheet.ask);
    let Some(Stage { sheet, .. }) = &app.host.asks.sheets.stage else { return };
    let addon = sheet.added.addon.clone();
    let (from, name) = (from(app, &addon), name_of(app, &addon));
    let (added, title) = (&sheet.added, sheet.title.as_str());
    let own = Open { added, title, from: from.as_deref(), is_on_top: !is_covered, goes };
    let mut parts = AppParts::new(&app.library);
    let mut painter = Painter::new(&app.host.places, &mut app.pictures, &mut parts)
        .with_players(&mut app.players);
    let id = Id::unique(("add-on stage", ask));
    let mut starts = false;
    let draw = |ui: &mut Ui| {
        ui.multiply_opacity(motion::progress(ctx, id.with("reveal"), true, motion::REVEAL));
        if !has_ended {
            return painter.stage(ui, own);
        }
        let says = |ui: &mut Ui| starts = stopped(ui, &name);
        sheet::empty_stage(ui, own, says).then_some(Leave::Closes)
    };
    let show = || over_the_page(ctx, id, draw);
    let leaves = looks::dressed_over(&app.host.places, ctx, &addon, show);
    let done = parts.done();
    let to = match leaves {
        _ if starts || done.is_closed => Some(To::Closes),
        Some(Leave::Closes) => Some(To::Closes),
        Some(Leave::Goes(way)) => Some(To::Goes(way)),
        None => None,
    };
    super::parts::run(app, ctx, done);
    if starts {
        super::run(app, ctx, Asked::Restart(addon));
    }
    if let Some(to) = to {
        leave(app, ctx, ask, to);
    }
}

/// All of the window on a layer over the page and under every dialog, menu and quiet line, which has the
/// pointer and the keyboard for itself.
fn over_the_page<R>(ctx: &Context, id: Id, add: impl FnOnce(&mut Ui) -> R) -> R {
    let window = ctx.content_rect();
    let area = Area::new(id).kind(UiKind::Modal).order(Order::Middle).sense(Sense::hover());
    let area = area.fixed_pos(window.min);
    ctx.memory_mut(|memory| memory.set_modal_layer(area.layer()));
    let show = |ui: &mut Ui| {
        ui.allocate_rect(window, Sense::hover());
        ui_widgets::within(ui, window, add)
    };
    area.show(ctx, show).inner
}

/// What stands on a stage whose add-on stopped; whether the user starts it again.
fn stopped(ui: &mut Ui, name: &str) -> bool {
    let words = (&*t!("sheet.stopped", name), t!("sheet.goes_on"));
    let ways = Ways::one(t!("sheet.start_again"));
    ui.with_layout(Layout::top_down(Align::Center), |ui| states::error(ui, words, ways))
        .inner
        .is_some()
}

/// The dialog or the small one that opened last.
fn show_over(app: &mut App, ctx: &Context, is_covered: bool) {
    let Some(sheet) = app.host.asks.sheets.over.last() else { return };
    let (ask, addon) = (sheet.ask, sheet.added.addon.clone());
    let from = from(app, &addon);
    let mut parts = AppParts::new(&app.library);
    let mut painter = Painter::new(&app.host.places, &mut app.pictures, &mut parts)
        .with_players(&mut app.players);
    let places = &app.host.places;
    let is_left = if let Some(at) = &sheet.at {
        let own = (Id::unique(("add-on popup", ask)), sheet.title.as_str(), &sheet.added);
        looks::dressed_over(places, ctx, &addon, || popup::show(ctx, &mut painter, own, at))
    } else {
        let own = Open {
            added: &sheet.added,
            title: &sheet.title,
            from: from.as_deref(),
            is_on_top: !is_covered,
            goes: None,
        };
        let (id, width) = (Id::unique(("add-on dialog", ask)), sheet::width(places, &sheet.added));
        let around = 2.0 * tokens::SPACE_3XL + dialog::padding().sum().y;
        let tallest = (ctx.content_rect().height() - around).max(1.0);
        let draw = |ui: &mut Ui| painter.dialog(ui, own, tallest);
        let show = || dialog::show(ctx, id, width, draw);
        let modal = looks::dressed_over(places, ctx, &addon, show);
        let is_heard = !is_covered && modal.is_top_modal && !modal.any_popup_open;
        let escaped =
            is_heard && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        modal.inner || escaped
    };
    let done = parts.done();
    if is_left || done.is_closed {
        leave(app, ctx, ask, To::Closes);
    }
    super::parts::run(app, ctx, done);
}

/// "Close without saving?", in the app's words, with the add-on's own line of what would be lost.
fn show_question(app: &mut App, ctx: &Context) {
    let sheets = &mut app.host.asks.sheets;
    let Some(leaving) = &mut sheets.leaving else { return };
    let (ask, is_new) = (leaving.ask, std::mem::take(&mut leaving.is_new));
    let title = match leaving.to {
        To::Goes(_) => t!("sheet.unsaved.goes"),
        _ => t!("sheet.unsaved.closes"),
    };
    let sheets = &app.host.asks.sheets;
    let sheet = sheets.with_ask(ask);
    let (line, from) = sheet.map_or_else(Default::default, |own| {
        let line = sheet::unsaved(&app.host.places, &own.added).unwrap_or_default();
        (line, from(app, &own.added.addon))
    });
    let question = Question {
        id: Id::unique(("leaving a sheet", ask)),
        title,
        lines: &[&line],
        yes: t!("sheet.unsaved.discard"),
        is_destructive: true,
        focus: Focus::No,
        is_new,
    };
    let answer = dialog::ask_or(ctx, from.as_deref(), &question, t!("sheet.unsaved.keep"));
    if answer == Answer::Open {
        return;
    }
    let Some(Leaving { to, .. }) = app.host.asks.sheets.leaving.take() else { return };
    match (answer, to) {
        (Answer::Yes, to) => left(app, ctx, ask, to),
        // The one that would have taken its place never opened.
        (_, To::Opens(next)) => done(app, next.ask),
        _ => {}
    }
    ctx.request_repaint();
}

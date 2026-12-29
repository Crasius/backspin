//! What add-ons ask the user or the app for ([`ui_view::Asked`]), and how it is answered.
//!
//! - **Questions** stand one at a time in the app's one dialog, in the order they came: a yes or
//!   no, a secret, whether clips may leave this PC. A yes or no starts on Cancel.
//! - **An add-on always signs** ([`dialog::signature`]): its name stands over the title of its
//!   questions and dialogs and before its quiet lines, where it cannot draw, so nobody takes its
//!   words for Backspin's.
//! - **Sending clips off this PC** is asked once for an address: the first clip, its size and where
//!   it goes. The host remembers the yes.
//! - **A dialog of an add-on's own** ([`Sheet`]) holds its view until the user closes it or the
//!   add-on does; closing it ends what the add-on did in it.
//! - **Deleting clips** is Backspin's own question and its own way of deleting; the add-on only
//!   says which.
//! - **Everything else is done at once**: a quiet line, a page, a clip, an address in the browser,
//!   text on the clipboard, a folder.
//!
//! An add-on that no longer waits (it was switched off, or stopped) takes its question back, and
//! what a host asked goes with it ([`Asks::forget`]).

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, TryRecvError};

use backspin_contract::encode;
use backspin_contract::link::{About, ToHost};
use backspin_contract::op::{ClipOp, Fault, FaultKind, Op, Target};
use backspin_contract::package::{Setting, SettingKind};
use backspin_contract::place::{Contribution, Place};
use bsp_i18n::t;
use bsp_model::units::ByteSize;
use egui::{Area, Context, Id, Key, Modifiers, Order, Pos2, Ui, vec2};
use ui_base::platform::PickedFolder;
use ui_theme::pointer;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, style};
use ui_theme::toasts::{ToastAction, WaysOut};
use ui_view::looks;
use ui_view::places::Wanted;
use ui_view::{Added, Asked, Painter};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::field;
use ui_widgets::layout::dialog::{self, Answer, Focus, Question};

use super::parts::AppParts;
use super::{library_id, pages};
use crate::app::nav::{Move, Page};
use crate::app::{App, actions};

/// What waits for the user.
#[derive(Default)]
pub struct Asks {
    questions: VecDeque<Asked>,
    /// The question that stood last frame: a new one takes the focus.
    stood: Option<u64>,
    /// The secret being typed.
    secret: String,
    sheets: Vec<Sheet>,
    folder: Option<(Folder, Receiver<PickedFolder>)>,
    /// The add-on the user wants to take out, and whether the question stood before.
    removal: Option<(String, bool)>,
}

/// Who gets the folder the user picks.
enum Folder {
    /// An add-on that asked.
    Ask(u64),
    /// A setting: the add-on and the setting's key.
    Setting(String, String),
    /// The user adds an add-on from elsewhere.
    Install,
}

/// A dialog of an add-on's own.
struct Sheet {
    ask: u64,
    title: String,
    /// Where the user clicked, for a small one that opens there ([`Op::Sheet::is_popup`]).
    ///
    /// [`Op::Sheet::is_popup`]: Op::Sheet
    at: Option<Pos2>,
    /// The dialog as a place the painter draws.
    added: Added,
}

impl Asks {
    /// Whether something of an add-on stands over the page.
    pub fn is_open(&self) -> bool {
        !self.questions.is_empty() || !self.sheets.is_empty() || self.removal.is_some()
    }

    /// The host that asked is gone, and nobody waits for an answer any more.
    pub fn forget(&mut self) {
        self.questions.clear();
        self.sheets.clear();
        self.secret.clear();
        self.stood = None;
        self.folder.take_if(|(whom, _)| matches!(whom, Folder::Ask(_)));
    }

    /// Nobody waits for the answer to `ask` any more.
    fn cancel(&mut self, ask: u64) {
        if self.stood == Some(ask) {
            self.secret.clear();
        }
        self.questions.retain(|question| question.ask != ask);
        self.sheets.retain(|sheet| sheet.ask != ask);
    }

    /// Asks before `addon` is taken out.
    pub fn remove(&mut self, addon: String) {
        self.removal = Some((addon, false));
    }
}

/// Every pass: takes what add-ons asked, and does at once what needs no answer of the user.
pub fn follow(app: &mut App, ctx: &Context) {
    for asked in app.host.places.take_asked() {
        take(app, ctx, asked);
    }
    for gone in app.host.places.take_cancelled() {
        app.host.asks.cancel(gone);
    }
    let now = ctx.input(|input| input.time);
    for (addon, words) in app.host.places.take_failed() {
        let name = name_of(app, &addon);
        let said =
            if words.is_empty() { t!("ask.failed", name) } else { format!("{name}: {words}") };
        let ways = WaysOut::new(ToastAction::copy(t!("copy_message"), said.clone()));
        app.toasts.error(now, said, ways);
    }
    take_folder(app, now);
}

/// The name the user knows an add-on by.
fn name_of(app: &App, id: &str) -> String {
    let addons = app.host.places.addons();
    let addon = addons.iter().find(|addon| addon.package.id == id);
    addon.map_or_else(|| id.to_owned(), |addon| addon.package.name.clone())
}

/// Whether an add-on that asks without a clip only asks about the place it brings for them. One
/// that may hear clips or see keys never does, whatever else it is: the user must know that.
fn is_only_storage(app: &App, id: &str) -> bool {
    let addons = app.host.places.addons();
    let own = addons.iter().find(|addon| addon.package.id == id);
    own.is_some_and(|own| {
        let setup = &own.package.setup;
        setup.contributions.iter().any(|piece| piece.place == Place::Storage)
            && !setup.permissions.iter().any(|wish| wish.permission.tells_of_user())
    })
}

fn done(app: &App, ask: u64) {
    app.host.places.answer(ask, Ok(Vec::new()));
}

fn fault(app: &App, ask: u64, kind: FaultKind, text: &str) {
    app.host.places.answer(ask, Err(Fault { kind, text: text.to_owned() }));
}

fn take(app: &mut App, ctx: &Context, asked: Asked) {
    let ask = asked.ask;
    let now = ctx.input(|input| input.time);
    match asked.what {
        Wanted::ToSend { .. }
        | Wanted::Op(Op::Confirm { .. } | Op::SetSecret { .. } | Op::Clips(ClipOp::Delete(_))) => {
            app.host.asks.questions.push_back(asked);
        }
        Wanted::Op(Op::Tell { text, is_error, opens }) => {
            let said = format!("{}: {text}", name_of(app, &asked.addon));
            if is_error {
                let ways = WaysOut::new(ToastAction::copy(t!("copy_message"), said.clone()));
                app.toasts.error(now, said, ways);
            } else {
                app.toasts.success(now, said, opens.and_then(opens_link));
            }
            done(app, ask);
        }
        Wanted::Op(Op::Open(target)) => {
            if open(app, ctx, &asked.addon, target) {
                done(app, ask);
            } else {
                fault(app, ask, FaultKind::Missing, "There is nothing to open");
            }
        }
        Wanted::Op(Op::Copy(text)) => {
            ctx.copy_text(text);
            done(app, ask);
        }
        Wanted::Op(Op::PickFolder { .. }) => pick(app, ctx, Folder::Ask(ask)),
        Wanted::Op(Op::Sheet { id, title, is_popup, .. }) => {
            let contribution = Contribution::new(id, Place::Sheet, title.clone());
            let addon_name = name_of(app, &asked.addon);
            let added = Added { addon: asked.addon, addon_name, contribution };
            let at = ctx.input(|input| input.pointer.latest_pos()).filter(|_| is_popup);
            app.host.asks.sheets.push(Sheet { ask, title, at, added });
        }
        Wanted::Op(Op::CloseSheet { id }) => {
            let is_it = |sheet: &Sheet| {
                sheet.added.contribution.id == id && sheet.added.addon == asked.addon
            };
            if let Some(at) = app.host.asks.sheets.iter().position(is_it) {
                let sheet = app.host.asks.sheets.remove(at);
                done(app, sheet.ask);
            }
            done(app, ask);
        }
        Wanted::Op(_) => fault(app, ask, FaultKind::Missing, "The app does not do this"),
    }
}

/// The quiet line's way to an address.
fn opens_link(target: Target) -> Option<ToastAction> {
    let Target::Url(address) = target else { return None };
    actions::opens(&address)
}

/// Opens what an add-on names; whether there is such a thing.
fn open(app: &mut App, ctx: &Context, addon: &str, target: Target) -> bool {
    match target {
        Target::Page(id) => {
            let (addon, id) = id.split_once('/').unwrap_or((addon, &id));
            let slot = app.host.slot(addon, id);
            let is_there = !pages::is_gone(&app.host, slot);
            if is_there {
                actions::navigate(app, ctx, Move::Open(Page::Own(slot)));
            }
            is_there
        }
        Target::Settings(id) => {
            let slot = app.host.slot(addon, if id == addon { "" } else { &id });
            let page = if pages::is_gone(&app.host, slot) {
                Page::OneAddon(app.host.slot(addon, ""))
            } else {
                Page::OwnSettings(slot)
            };
            actions::navigate(app, ctx, Move::Open(page));
            true
        }
        Target::Clip { clip, .. } => {
            let known = library_id(clip).filter(|clip| app.library.entry(*clip).is_some());
            if let Some(clip) = known {
                app.stage.open(ctx, &app.library, clip);
            }
            known.is_some()
        }
        Target::Wall { .. } => {
            actions::navigate(app, ctx, Move::Open(Page::Library));
            true
        }
        Target::Url(address) => {
            let is_address = address.starts_with("https://");
            if is_address {
                actions::open_link(&mut app.toasts, ctx, &address);
            }
            is_address
        }
        Target::Folder(clip) => {
            let entry = library_id(clip).and_then(|clip| app.library.entry(clip));
            let video = entry.map(|entry| entry.video_path.clone());
            if let Some(video) = &video {
                let now = ctx.input(|input| input.time);
                actions::reveal(&mut app.toasts, now, std::slice::from_ref(video));
            }
            video.is_some()
        }
    }
}

/// Opens Windows' folder picker for `whom`; one at a time.
fn pick(app: &mut App, ctx: &Context, whom: Folder) {
    if app.host.asks.folder.is_none() {
        let answer = app.settings.pick_folder(app.sources.paths.clips_dir(), ctx);
        app.host.asks.folder = Some((whom, answer));
    } else if let Folder::Ask(ask) = whom {
        fault(app, ask, FaultKind::Busy, "Another folder is being picked");
    }
}

/// Picks a folder for a setting of an add-on.
pub fn pick_for(app: &mut App, ctx: &Context, addon: String, key: String) {
    pick(app, ctx, Folder::Setting(addon, key));
}

/// Picks the folder of an add-on from elsewhere.
pub fn pick_addon(app: &mut App, ctx: &Context) {
    pick(app, ctx, Folder::Install);
}

fn take_folder(app: &mut App, now: f64) {
    let Some((_, answer)) = &app.host.asks.folder else { return };
    let picked = match answer.try_recv() {
        Err(TryRecvError::Empty) => return,
        Ok(PickedFolder::Chosen(folder)) => folder.to_str().map(str::to_owned),
        Ok(PickedFolder::Failed(why)) => {
            let ways = WaysOut::new(ToastAction::copy(t!("copy_message"), why.clone()));
            app.toasts.error(now, t!("ask.no_picker", why), ways);
            None
        }
        Ok(PickedFolder::Cancelled) | Err(TryRecvError::Disconnected) => None,
    };
    let Some((whom, _)) = app.host.asks.folder.take() else { return };
    match (whom, picked) {
        (Folder::Ask(ask), picked) => app.host.places.answer(ask, Ok(encode(&picked))),
        (Folder::Setting(id, key), Some(folder)) => {
            let addons = app.host.places.addons();
            if let Some(addon) = addons.iter().find(|addon| addon.package.id == id) {
                let mut values = super::values::standing(addon);
                values.insert(key, backspin_contract::package::SettingValue::Text(folder));
                app.host.places.save_settings(&id, None, &values);
            }
        }
        (Folder::Install, Some(path)) => app.host.places.send(ToHost::Install { path }),
        (Folder::Setting(..) | Folder::Install, None) => {}
    }
}

/// Draws the newest dialog of an add-on, and the question that waits longest over it.
pub fn show(app: &mut App, ctx: &Context) {
    show_sheet(app, ctx);
    show_removal(app, ctx);
    let Some(question) = app.host.asks.questions.front().cloned() else {
        app.host.asks.stood = None;
        return;
    };
    let is_new = app.host.asks.stood.replace(question.ask) != Some(question.ask);
    let answer = match &question.what {
        Wanted::ToSend { clips, bytes, to } => {
            let first = clips.first().and_then(|clip| library_id(*clip));
            let entry = first.and_then(|clip| app.library.entry(clip));
            let clip = entry.map(|entry| ui_library::logic::words::title(&entry.sidecar));
            let name = name_of(app, &question.addon);
            let size = ByteSize::from_bytes(*bytes).to_string();
            let what = match clip.as_deref() {
                _ if clips.is_empty() && is_only_storage(app, &question.addon) => {
                    // Before the first clip is picked.
                    t!("ask.send.as_set_up").to_owned()
                }
                _ if clips.is_empty() => t!("ask.send.knows").to_owned(),
                Some(clip) if clips.len() == 1 => t!("ask.send.clip", clip, size),
                _ => t!("ask.send.clips", count = clips.len(), size),
            };
            to_send(ctx, (&question, &name, is_new), &what, to)
        }
        Wanted::Op(Op::Clips(ClipOp::Delete(clips))) => {
            let from = from(app, &question.addon);
            delete(app, ctx, (&question, &from, is_new), clips)
        }
        Wanted::Op(Op::Confirm { title, text, yes, is_danger }) => dialog::ask_signed(
            ctx,
            Some(&from(app, &question.addon)),
            &Question {
                id: id(&question),
                title,
                lines: &[text],
                yes,
                is_destructive: *is_danger,
                focus: Focus::No,
                is_new,
            },
        ),
        Wanted::Op(Op::SetSecret { name, .. }) => secret(app, ctx, (&question, name, is_new)),
        Wanted::Op(_) => Answer::No,
    };
    match answer {
        Answer::Open => return,
        Answer::Yes => app.host.places.answer(question.ask, Ok(encode(&true))),
        Answer::No => fault(app, question.ask, FaultKind::Declined, "The user said no"),
    }
    app.host.asks.questions.pop_front();
    app.host.asks.secret.clear();
    ctx.request_repaint();
}

fn id(question: &Asked) -> Id {
    Id::unique(("add-on question", question.ask))
}

/// Who asks, over the title.
fn from(app: &App, addon: &str) -> String {
    t!("ask.from", name = name_of(app, addon))
}

/// "Delete 3 clips?", in Backspin's words; a yes deletes them as the user's own delete does.
fn delete(
    app: &mut App,
    ctx: &Context,
    (question, from, is_new): (&Asked, &str, bool),
    clips: &[backspin_contract::clip::ClipId],
) -> Answer {
    let clips: Vec<_> = clips
        .iter()
        .filter_map(|clip| library_id(*clip))
        .filter(|clip| app.library.entry(*clip).is_some())
        .collect();
    let title = match clips.as_slice() {
        // They are gone already.
        [] => return Answer::Yes,
        [clip] => {
            let entry = app.library.entry(*clip);
            let title = entry.map(|entry| ui_library::logic::words::title(&entry.sidecar));
            t!("ask.delete.one", title = title.unwrap_or_default())
        }
        several => t!("ask.delete.many", count = several.len()),
    };
    let question = Question {
        id: id(question),
        title: &title,
        lines: &[t!("ask.delete.why")],
        yes: t!("ask.delete.yes"),
        is_destructive: true,
        focus: Focus::No,
        is_new,
    };
    let answer = dialog::ask_signed(ctx, Some(from), &question);
    if answer == Answer::Yes {
        for clip in clips {
            app.library.delete_here(clip);
        }
    }
    answer
}

/// "Send to discord.com?": `what` goes there, and that the yes holds for this address.
fn to_send(
    ctx: &Context,
    (question, name, is_new): (&Asked, &str, bool),
    what: &str,
    to: &str,
) -> Answer {
    let title = t!("ask.send.title", to);
    let from_now_on = t!("ask.send.from_now_on", name, to);
    dialog::ask(
        ctx,
        &Question {
            id: id(question),
            title: &title,
            lines: &[what, &from_now_on],
            yes: t!("ask.send.yes"),
            is_destructive: false,
            focus: Focus::No,
            is_new,
        },
    )
}

/// A secret the add-on needs, by the words its settings have for it.
fn secret(app: &mut App, ctx: &Context, (question, key, is_new): (&Asked, &str, bool)) -> Answer {
    let addons = app.host.places.addons();
    let addon = addons.iter().find(|addon| addon.package.id == question.addon);
    let settings = addon.map_or(&[][..], |addon| &addon.package.setup.settings);
    let setting = settings.iter().find(|setting| setting.key == key);
    let fallback = Setting { label: key.to_owned(), ..Setting::default() };
    let setting = setting.unwrap_or(&fallback);
    let placeholder = match &setting.kind {
        SettingKind::Secret { placeholder } => placeholder.as_str(),
        _ => "",
    };
    let name = addon.map_or("", |addon| addon.package.name.as_str());
    let typed = &mut app.host.asks.secret;
    let modal = dialog::show(ctx, id(question), dialog::WIDTH, |ui| {
        dialog::title(ui, &t!("ask.secret.title", name, what = &setting.label));
        if !setting.hint.is_empty() {
            dialog::text(ui, &setting.hint);
        }
        dialog::gap(ui);
        let size = egui::vec2(ui.available_width(), tokens::FIELD_HEIGHT);
        let field = field::secret_field(ui, typed, (placeholder, &setting.label), size);
        if is_new {
            field.request_focus();
        }
        let entered = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
        dialog::text(ui, t!("ask.secret.kept"));
        dialog::foot(ui, |ui| {
            let has_text = !typed.trim().is_empty();
            let yes = ui
                .add_enabled_ui(has_text, |ui| Button::primary(t!("ask.secret.save")).show(ui))
                .inner;
            let no = Button::secondary(t!("ask.cancel")).show(ui);
            ((yes.clicked() || entered) && has_text, no.clicked())
        })
    });
    let (is_yes, is_no) = modal.inner;
    if is_yes {
        let value = std::mem::take(&mut app.host.asks.secret).trim().to_owned();
        let (addon, name) = (question.addon.clone(), key.to_owned());
        app.host.places.send(ToHost::SetSecret { addon, name, value });
        Answer::Yes
    } else if is_no || modal.should_close() {
        Answer::No
    } else {
        Answer::Open
    }
}

/// "Remove Discord?": what it knows about clips stays, as the host keeps it.
fn show_removal(app: &mut App, ctx: &Context) {
    let Some((addon, stood)) = app.host.asks.removal.take() else { return };
    let name = name_of(app, &addon);
    let question = Question {
        id: Id::unique(("remove an add-on", &addon)),
        title: &t!("ask.remove.title", name),
        lines: &[t!("ask.remove.why")],
        yes: t!("addon.remove"),
        is_destructive: true,
        focus: Focus::No,
        is_new: !stood,
    };
    match dialog::ask(ctx, &question) {
        Answer::Open => app.host.asks.removal = Some((addon, true)),
        Answer::Yes => {
            app.host.places.send(ToHost::Remove { addon });
            ctx.request_repaint();
        }
        Answer::No => ctx.request_repaint(),
    }
}

/// The dialog of an add-on that opened last.
fn show_sheet(app: &mut App, ctx: &Context) {
    let has_question = !app.host.asks.questions.is_empty();
    let Some(sheet) = app.host.asks.sheets.last() else { return };
    let mut parts = AppParts::new(&app.library, &app.pictures);
    let mut painter =
        Painter { places: &app.host.places, pictures: &mut app.pictures, parts: &mut parts };
    let tallest = (ctx.content_rect().height() - 2.0 * tokens::SPACE_3XL).max(1.0);
    let (places, addon) = (&app.host.places, sheet.added.addon.as_str());
    if let Some(at) = sheet.at {
        let show = || popup(ctx, sheet, at, (&mut painter, tallest));
        let is_left = looks::dressed_over(places, ctx, addon, show);
        let done = parts.done();
        if is_left || done.is_closed {
            close_newest(app, ctx);
        }
        super::parts::run(app, ctx, done);
        return;
    }
    let id = Id::unique(("add-on dialog", sheet.ask));
    let draw = |ui: &mut Ui| {
        ui.set_max_height(tallest);
        dialog::signature(ui, &t!("ask.from", name = &sheet.added.addon_name));
        dialog::title(ui, &sheet.title);
        dialog::gap(ui);
        painter.view(ui, &sheet.added, &About::None);
        dialog::foot(ui, |ui| Button::secondary(t!("ask.close")).show(ui).clicked())
    };
    let show = || dialog::show(ctx, id, dialog::WIDTH, draw);
    let modal = looks::dressed_over(places, ctx, addon, show);
    let escaped = !has_question
        && modal.is_top_modal
        && !modal.any_popup_open
        && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
    let done = parts.done();
    if modal.inner || escaped || done.is_closed {
        close_newest(app, ctx);
    }
    super::parts::run(app, ctx, done);
}

fn close_newest(app: &mut App, ctx: &Context) {
    if let Some(sheet) = app.host.asks.sheets.pop() {
        done(app, sheet.ask);
        ctx.request_repaint();
    }
}

/// A small dialog at what the user clicked, without a scrim; whether the user closed it: Escape, or
/// a press beside it.
fn popup(
    ctx: &Context,
    sheet: &Sheet,
    at: Pos2,
    (painter, tallest): (&mut Painter<'_>, f32),
) -> bool {
    let palette = theme::palette(ctx);
    let area = Area::new(Id::unique(("add-on popup", sheet.ask)))
        .order(Order::Foreground)
        .fixed_pos(at + vec2(0.0, tokens::SPACE_S))
        .constrain_to(ctx.content_rect().shrink(tokens::SPACE_S));
    let shown = area.show(ctx, |ui| {
        style::popup_frame(&palette).inner_margin(tokens::SPACE_M).show(ui, |ui| {
            ui.set_width(tokens::MENU_WIDTH);
            ui.set_max_height(tallest);
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            dialog::signature(ui, &t!("ask.from", name = &sheet.added.addon_name));
            if !sheet.title.is_empty() {
                let (font, ink) = (TypeRole::Label.font(), palette.text_primary);
                let title = ui_theme::text::line(ui, &sheet.title, font, ink, ui.available_width());
                ui.label(title);
                ui.add_space(tokens::SPACE_S);
            }
            painter.view(ui, &sheet.added, &About::None);
        });
    });
    ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        || pointer::closes_popup(ctx, shown.response.rect, None)
}

//! What add-ons ask the user or the app for ([`ui_view::Asked`]), and how it is answered.
//!
//! - **Questions** stand one at a time in the app's one dialog, in the order they came: a yes or
//!   no, a secret, whether clips may leave this PC. A yes or no starts on Cancel.
//! - **An add-on from elsewhere always signs** ([`dialog::signature`]): its name stands over the
//!   title of its questions and dialogs and before its quiet lines, where it cannot draw, so nobody
//!   takes its words for Backspin's. One that came with Backspin speaks as Backspin does.
//! - **Sending clips off this PC** is asked once for an address: the first clip, its size and where
//!   it goes. The host remembers the yes.
//! - **What an add-on opens over the app** has a file of its own ([`sheets`]).
//! - **Deleting clips** is Backspin's own question and its own way of deleting; the add-on only
//!   says which.
//! - **Everything else is done at once**: a quiet line, a page, a clip, an address in the browser,
//!   text on the clipboard, a folder.
//!
//! An add-on that no longer waits (it was switched off, or stopped) takes its question back, and
//! what a host asked goes with it ([`Asks::forget`]).

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use backspin_contract::encode;
use backspin_contract::op::{ClipOp, Fault, FaultKind, Op, Target};
use backspin_contract::package::{Setting, SettingKind, SettingValue};
use backspin_contract::view::Tone;
use bsp_i18n::t;
use bsp_model::time::TimeSpan;
use bsp_model::units::ByteSize;
use bsp_store::library::ClipEntry;
use egui::{Context, Id, Key};
use ui_base::platform::{PickedFolder, open_folder_action};
use ui_theme::theme::tokens;
use ui_theme::toasts::{MAX_VISIBLE, ToastAction, WaysOut, take_retry};
use ui_view::Asked;
use ui_view::places::Wanted;
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::field;
use ui_widgets::layout::dialog::{self, Answer, Focus, Question};

use super::manage::values::Whose;
use super::manage::{arrivals, uninstall};
use super::sheets::{self, Sheets};
use super::{library_id, pages, save};
use crate::app::nav::{Move, Page};
use crate::app::{App, actions};

/// What waits for the user.
#[derive(Default)]
pub struct Asks {
    questions: VecDeque<Asked>,
    /// The question that stood last frame: a new one takes the focus.
    stood: Option<u64>,
    /// The clips it wants to delete, as they were when it came.
    seen: Vec<Arc<ClipEntry>>,
    /// The secret being typed.
    secret: String,
    pub(super) sheets: Sheets,
    /// The lines that stand with a button to try something again, the newest last.
    again: VecDeque<u64>,
    folder: Option<(Folder, Receiver<PickedFolder>)>,
}

/// Who gets the folder the user picks.
enum Folder {
    /// An add-on that asked.
    Ask(u64),
    Setting(Whose),
}

impl Asks {
    /// Whether something of an add-on stands over the page.
    pub fn is_open(&self) -> bool {
        !self.questions.is_empty() || self.sheets.is_open()
    }

    /// Whether all of the window is an add-on's.
    pub const fn has_stage(&self) -> bool {
        self.sheets.has_stage()
    }

    /// The host that asked is gone, and nobody waits for an answer any more.
    pub fn forget(&mut self) {
        self.questions.clear();
        self.sheets.forget();
        self.secret.clear();
        self.stood = None;
        self.again.clear();
        self.folder.take_if(|(whom, _)| matches!(whom, Folder::Ask(_)));
    }

    /// Nobody waits for the answer to `ask` any more.
    fn cancel(&mut self, ask: u64) {
        if self.stood == Some(ask) {
            self.secret.clear();
        }
        self.again.retain(|own| *own != ask);
        self.questions.retain(|question| question.ask != ask);
        self.sheets.cancel(ask);
    }
}

/// Every pass: takes what add-ons asked, and does at once what needs no answer of the user.
pub fn follow(app: &mut App, ctx: &Context) {
    for asked in app.host.places.take_asked() {
        take(app, ctx, asked);
    }
    for gone in app.host.places.take_cancelled() {
        app.host.asks.cancel(gone);
        app.exports.stop_drawing(gone);
    }
    let (asks, places) = (&mut app.host.asks, &app.host.places);
    asks.again.retain(|ask| {
        let is_taken = take_retry(ctx, again_id(*ask));
        if is_taken {
            places.answer(*ask, Ok(encode(&true)));
        }
        !is_taken
    });
    let now = ctx.input(|input| input.time);
    for (addon, words) in app.host.places.take_failed() {
        if let Some(name) = app.host.uninstalls.take_failed(&addon) {
            uninstall::failed(app, now, (&name, &words));
            continue;
        }
        let said = if addon.is_empty() {
            // The host's own word about a package that did not become an add-on.
            arrivals::failed(app);
            words
        } else if words.is_empty() {
            t!("ask.failed", name = name_of(app, &addon))
        } else {
            signed(app, &addon, &words)
        };
        let ways = WaysOut::new(ToastAction::copy(t!("copy_message"), said.clone()));
        app.toasts.error(now, said, ways);
    }
    take_folder(app, now);
    sheets::follow(app);
}

/// The name the user knows an add-on by.
pub(super) fn name_of(app: &App, id: &str) -> String {
    let addons = app.host.places.addons();
    let addon = addons.iter().find(|addon| addon.package.id == id);
    addon.map_or_else(|| id.to_owned(), |addon| addon.package.name.clone())
}

/// Whether the add-on came with Backspin, so what it says is Backspin's own word (module doc).
fn is_ours(app: &App, id: &str) -> bool {
    app.host.places.addons().iter().any(|own| own.package.id == id && own.is_ours)
}

/// `words` of an add-on, with its name before them unless it came with Backspin or none said them.
fn signed(app: &App, addon: &str, words: &str) -> String {
    if addon.is_empty() || is_ours(app, addon) {
        words.to_owned()
    } else {
        format!("{}: {words}", name_of(app, addon))
    }
}

pub(super) fn done(app: &App, ask: u64) {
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
        | Wanted::Op(Op::Confirm { .. } | Op::AskSecret { .. } | Op::Clips(ClipOp::Delete(_))) => {
            app.host.asks.questions.push_back(asked);
        }
        Wanted::Op(op @ Op::Tell { .. }) => tell(app, now, (ask, &asked.addon), op),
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
        Wanted::Op(op @ Op::Sheet { .. }) => sheets::open(app, ctx, (ask, asked.addon), op),
        Wanted::Op(Op::CloseSheet { id }) => {
            sheets::close(app, ctx, &asked.addon, &id);
            done(app, ask);
        }
        Wanted::Op(_) => fault(app, ask, FaultKind::Missing, "The app does not do this"),
    }
}

/// A quiet line of an add-on.
fn tell(app: &mut App, now: f64, (ask, addon): (u64, &str), op: Op) {
    let Op::Tell { text, tone, opens, asks_again } = op else { return };
    let said = signed(app, addon, &text);
    let opens = opens.and_then(|target| way_to(app, target));
    let again = asks_again.then(|| again(app, ask));
    match (tone, again, opens) {
        (Tone::Bad, None, None) => {
            let copy = ToastAction::copy(t!("copy_message"), said.clone());
            app.toasts.error(now, said, WaysOut::new(copy));
        }
        (Tone::Bad, Some(first), next) => {
            app.toasts.error(now, said, WaysOut::new(first).and_some(next));
        }
        (Tone::Bad, None, Some(only)) => app.toasts.error(now, said, only.into()),
        (Tone::Warning, again, opens) => {
            let ways = match again {
                Some(first) => Some(WaysOut::new(first).and_some(opens)),
                None => opens.map(WaysOut::new),
            };
            app.toasts.warning(now, said, ways);
        }
        // It only says something: nothing was made or changed.
        (Tone::Neutral, None, None) => app.toasts.info(now, said),
        (_, again, opens) => app.toasts.success(now, said, again.or(opens)),
    }
    if !asks_again {
        app.host.places.answer(ask, Ok(encode(&false)));
    }
}

/// The button of a line that tries it again. A line has to go for two newer ones, and whoever
/// waited for its button then waits no more.
fn again(app: &mut App, ask: u64) -> ToastAction {
    let lines = &mut app.host.asks.again;
    if lines.len() == MAX_VISIBLE
        && let Some(gone) = lines.pop_front()
    {
        app.host.places.answer(gone, Ok(encode(&false)));
    }
    lines.push_back(ask);
    ToastAction::retry(again_id(ask))
}

fn again_id(ask: u64) -> Id {
    Id::unique(("an add-on tries again", ask))
}

/// The way from a quiet line to what it names: an address, a clip's folder (the one of all clips
/// when it is gone).
fn way_to(app: &App, target: Target) -> Option<ToastAction> {
    match target {
        Target::Url(address) => actions::opens(&address),
        Target::Folder(clip) => {
            let entry = library_id(clip).and_then(|clip| app.library.entry(clip));
            let folder = entry.and_then(|entry| entry.video_path.parent());
            Some(open_folder_action(folder.unwrap_or_else(|| app.sources.paths.clips_dir())))
        }
        _ => None,
    }
}

/// Opens what an add-on names; whether there is such a thing.
fn open(app: &mut App, ctx: &Context, addon: &str, target: Target) -> bool {
    match target {
        Target::Page(id) => {
            let (addon, id) = id.split_once('/').unwrap_or((addon, &id));
            let is_there = pages::named(&app.host, (addon, id)).is_some();
            if is_there {
                let slot = app.host.slot(addon, id);
                actions::navigate(app, ctx, Move::Open(Page::Own(slot)));
            }
            is_there
        }
        Target::Settings(id) => {
            let page = if pages::named(&app.host, (addon, &id)).is_some() {
                Page::OwnSettings(app.host.slot(addon, &id))
            } else {
                super::page_of(&mut app.host, addon).unwrap_or(Page::Addons)
            };
            actions::navigate(app, ctx, Move::Open(page));
            true
        }
        Target::Clip { clip, at } => {
            let known = library_id(clip).filter(|clip| app.library.entry(*clip).is_some());
            if let Some(clip) = known {
                app.stage.open(ctx, &app.library, clip);
                if let Some(at) = at {
                    app.stage.seek(TimeSpan::from_millis(at.millis()));
                }
            }
            known.is_some()
        }
        Target::Details(clip) => {
            let known = library_id(clip).is_some_and(|clip| app.library.open_details(clip));
            if known {
                actions::navigate(app, ctx, Move::Open(Page::Library));
            }
            known
        }
        Target::Wall(shows) => {
            app.library.show_of(addon, &shows);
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
pub fn pick_for(app: &mut App, ctx: &Context, whose: Whose) {
    pick(app, ctx, Folder::Setting(whose));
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
        (Folder::Setting(whose), Some(folder)) => {
            save(&app.host, whose, Some(SettingValue::Text(folder)));
        }
        (Folder::Setting(..), None) => {}
    }
}

/// Draws what add-ons opened, and the question that waits longest over it.
pub fn show(app: &mut App, ctx: &Context) {
    let is_asked = !app.host.asks.questions.is_empty();
    sheets::show(app, ctx, is_asked);
    let Some(question) = app.host.asks.questions.front().cloned() else {
        app.host.asks.stood = None;
        return;
    };
    let is_new = app.host.asks.stood.replace(question.ask) != Some(question.ask);
    let answer = match &question.what {
        Wanted::ToSend { clips, bytes, to, knows_user } => {
            let first = clips.first().and_then(|clip| library_id(*clip));
            let entry = first.and_then(|clip| app.library.entry(clip));
            let clip = entry.map(|entry| ui_library::logic::words::title(&entry.sidecar));
            let name = name_of(app, &question.addon);
            let size = ByteSize::from_bytes(*bytes).to_string();
            let what = match clip.as_deref() {
                _ if clips.is_empty() && *knows_user => None,
                // A storage, before the first clip is picked.
                _ if clips.is_empty() => Some(t!("ask.send.as_set_up").to_owned()),
                Some(clip) if clips.len() == 1 => Some(t!("ask.send.clip", clip, size)),
                _ => Some(t!("ask.send.clips", count = clips.len(), size)),
            };
            let knows = knows_user.then(|| t!("ask.send.knows"));
            let what: Vec<&str> = what.as_deref().into_iter().chain(knows).collect();
            to_send(ctx, (&question, &name, is_new), &what, to)
        }
        Wanted::Op(Op::Clips(ClipOp::Delete(clips))) => {
            let from = from(app, &question.addon);
            delete(app, ctx, (&question, from.as_deref(), is_new), clips)
        }
        Wanted::Op(Op::Confirm { title, text, yes, is_danger }) => dialog::ask_signed(
            ctx,
            from(app, &question.addon).as_deref(),
            &Question {
                id: id(&question),
                title,
                lines: &text.lines().collect::<Vec<_>>(),
                yes,
                is_destructive: *is_danger,
                focus: Focus::No,
                is_new,
            },
        ),
        Wanted::Op(Op::AskSecret { name }) => secret(app, ctx, (&question, name, is_new)),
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

/// Who asks, over the title; nobody when it is Backspin itself (module doc).
pub(super) fn from(app: &App, addon: &str) -> Option<String> {
    (!is_ours(app, addon)).then(|| t!("ask.from", name = name_of(app, addon)))
}

/// "Delete 3 clips?", in Backspin's words; a yes deletes them as the user's own delete does.
fn delete(
    app: &mut App,
    ctx: &Context,
    (question, from, is_new): (&Asked, Option<&str>, bool),
    asked: &[backspin_contract::clip::ClipId],
) -> Answer {
    let mut clips = std::mem::take(&mut app.host.asks.seen);
    if is_new {
        let entry = |clip: &_| library_id(*clip).and_then(|clip| app.library.shared(clip));
        clips = asked.iter().filter_map(entry).cloned().collect();
    }
    clips.retain(|clip| app.library.entry(clip.id).is_some());
    let title = match clips.as_slice() {
        // They are gone already.
        [] => return Answer::Yes,
        [clip] => {
            t!("ask.delete.one", title = ui_library::logic::words::title(&clip.sidecar))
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
    let answer = dialog::ask_signed(ctx, from, &question);
    match answer {
        Answer::Yes => clips.into_iter().for_each(|clip| app.library.delete_here(clip)),
        Answer::Open => app.host.asks.seen = clips,
        Answer::No => {}
    }
    answer
}

/// "Send to discord.com?": the lines of `what` goes there, and that the yes holds for this address.
fn to_send(
    ctx: &Context,
    (question, name, is_new): (&Asked, &str, bool),
    what: &[&str],
    to: &str,
) -> Answer {
    let title = t!("ask.send.title", to);
    let from_now_on = t!("ask.send.from_now_on", name, to);
    let lines: Vec<&str> = what.iter().copied().chain([&*from_now_on]).collect();
    dialog::ask(
        ctx,
        &Question {
            id: id(question),
            title: &title,
            lines: &lines,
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
        app.host.places.keep_secrets(&question.addon, vec![(key.to_owned(), value)]);
        Answer::Yes
    } else if is_no || modal.should_close() {
        Answer::No
    } else {
        Answer::Open
    }
}

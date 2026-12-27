//! The settings page (`super`, module doc): [`Page`] draws the model's state each pass; [`page`]
//! runs it as a view's draw.
//!
//! The layout is the storage add-ons' own: the app's settings page frame, each group's title over
//! one card, two columns once each gets [`COLUMN_MIN`], the rules at the right.

use std::sync::{Arc, Mutex, PoisonError};

use bsp_addon_kit::copies::mailbox::Post;
use bsp_addon_kit::view::Draw;
use bsp_addon_kit::view::network::{self, Shown};
use bsp_addon_kit::view::progress::progress;
use bsp_addon_kit::view::rules::{self, Rules, RulesForm, RulesWords};
use bsp_addon_kit::view::speed::Row;
use bsp_i18n::{t, text};
use egui::accesskit::Role;
use egui::{Rect, Sense, Ui, WidgetInfo, vec2};
use ui_theme::theme::{self, icons, tokens};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::chips::Tone;
use ui_widgets::controls::dropdown::{self, Look};
use ui_widgets::controls::toggles::switch;
use ui_widgets::layout::page as frame;
use ui_widgets::layout::panel::{Rows, card, group_title, message};

use super::{Ask, Model, PLACE, Room, Stand, words};
use crate::addon::LABEL;
use crate::desk::Mail;
use crate::settings::CloudStorageSettings;
use crate::share::Quality;

/// Between groups.
const GROUP_GAP: f32 = frame::LINE_GAP;
/// The narrowest of the page's two columns (the S3 page's number).
const COLUMN_MIN: f32 = 520.0;
/// The height of the bar of the used space (our own).
const BAR: f32 = 6.0;

/// The rules' cards in this add-on's words.
const WORDS: RulesWords = RulesWords {
    what: text!("rules.what"),
    age: text!("rules.age"),
    after: text!("rules.after"),
    kept: text!("rules.kept"),
    remove_explained: text!("rules.remove_explained"),
    question: text!("rules.question"),
    confirm: text!("rules.confirm"),
};

/// The page's own state between passes.
#[derive(Default)]
pub(crate) struct Page {
    pub(super) rules: RulesForm,
    speed: Row,
    /// The page was drawn before, and the pointer was on it in the last pass.
    is_known: bool,
    had_pointer: bool,
}

impl Page {
    /// Draws the page for `model` into `ui`; what the user asked for this pass.
    pub(crate) fn show(&mut self, ui: &mut Ui, model: &Model) -> Vec<Ask> {
        let mut asks = self.came(ui);
        let is_running = matches!(model.stand, Stand::Running { .. });
        frame::area("backspin cloud page").show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let right = |ui: &mut Ui, (page, asks): &mut (&mut Self, &mut Vec<Ask>)| {
                rules_group(ui, &mut page.rules, model, asks);
                ui.add_space(GROUP_GAP);
                network_groups(ui, &mut page.speed, model, asks);
            };
            frame::columns(
                ui,
                &mut (self, &mut asks),
                COLUMN_MIN,
                |ui, (_, asks)| state(ui, model, asks),
                is_running.then_some(right),
            );
        });
        asks
    }

    /// What the page knows of the user's coming and going (`super`, module doc).
    fn came(&mut self, ui: &Ui) -> Vec<Ask> {
        let has_pointer = ui.ctx().input(|input| input.pointer.has_pointer());
        let was_there = std::mem::replace(&mut self.had_pointer, has_pointer);
        if !std::mem::replace(&mut self.is_known, true) {
            return vec![Ask::Opened];
        }
        if has_pointer && !was_there { vec![Ask::Back] } else { Vec::new() }
    }
}

/// The page as a view's draw (module doc).
pub(crate) fn page(shown: Arc<Mutex<Model>>, post: Post<Mail>) -> Draw {
    let mut page = Page::default();
    Box::new(move |ui, _anchor| {
        let model = shown.lock().unwrap_or_else(PoisonError::into_inner).clone();
        for ask in page.show(ui, &model) {
            post.own(Mail::View(ask));
        }
    })
}

/// The groups of where the user stands.
fn state(ui: &mut Ui, model: &Model, asks: &mut Vec<Ask>) {
    if let Stand::Running { room, .. } = model.stand {
        uploads(ui, model, room, asks);
        ui.add_space(GROUP_GAP);
    }
    group_title(ui, t!("account.title"));
    card(ui, None, |ui, rows| {
        match &model.stand {
            Stand::Out => {
                let hint = t!("account.invited");
                rows.setting(ui, (LABEL, Some(hint)), |ui| {
                    if Button::primary(t!("account.start")).show(ui).clicked() {
                        asks.push(Ask::Start);
                    }
                });
            }
            Stand::Browser => {
                let words = t!("account.in_browser");
                if message(ui, words, Tone::Accent, Some(t!("account.open_again"))) {
                    asks.push(Ask::OpenAgain);
                }
            }
            Stand::Unread => {
                if model.trouble.is_none() {
                    message(ui, t!("account.unread"), Tone::Neutral, None);
                }
            }
            Stand::NoPlan => {
                rows.setting(ui, (t!("account.plan"), Some(t!("account.no_plan"))), |ui| {
                    account_page(ui, Button::primary(t!("account.open_page")), asks);
                });
            }
            Stand::Ended { until, is_due } => {
                let words = words::ended(until.as_deref(), *is_due);
                if message(ui, &words, Tone::Warning, Some(t!("account.open_page"))) {
                    asks.push(Ask::AccountPage);
                }
            }
            Stand::Running { payment_failed, used, limit, room } => {
                space(ui, rows, ((*used, *limit), *room, *payment_failed), asks);
            }
        }
        library(ui, rows, model, asks);
        if let Some(note) = &model.note {
            message(ui, note, Tone::Warning, None);
        }
        if let Some(trouble) = &model.trouble {
            let words = t!("account.no_answer", trouble);
            message(ui, &words, Tone::Warning, None);
        }
        if !matches!(model.stand, Stand::Out | Stand::Browser) {
            account(ui, rows, model, asks);
        }
    });
}

/// The clips in the cloud that this library does not have (`super`, module doc).
fn library(ui: &mut Ui, rows: &mut Rows, model: &Model, asks: &mut Vec<Ask>) {
    if model.adding.is_some() || model.is_searching {
        let far = match model.adding {
            Some((done, total)) => t!("restore.progress", done, total),
            None => t!("restore.searching").to_owned(),
        };
        rows.setting(ui, (t!("restore.title"), Some(&far)), |ui| {
            if model.is_searching {
                let button = Button::secondary(t!("restore.add")).with_icon(icons::PLUS).busy(true);
                ui.add_enabled_ui(false, |ui| button.show(ui));
            }
        });
        progress(ui, model.adding, &far);
        return;
    }
    if let Some(added) = model.added.filter(|_| model.not_added.is_none()) {
        message(ui, &t!("restore.added", count = added), Tone::Success, None);
    }
    if model.missing > 0 {
        let title = t!("restore.missing", count = model.missing);
        rows.setting(ui, (&title, Some(t!("restore.missing_hint"))), |ui| {
            let button = Button::secondary(t!("restore.add")).with_icon(icons::PLUS).busy(false);
            if button.show(ui).clicked() {
                asks.push(Ask::AddClips);
            }
        });
        if let Some(why) = &model.not_added {
            message(ui, &t!("restore.not_added", why), Tone::Warning, None);
        }
    }
}

/// The switch of the uploads and their state in words.
fn uploads(ui: &mut Ui, model: &Model, room: Room, asks: &mut Vec<Ask>) {
    group_title(ui, t!("status.title"));
    let (line, tone) = words::status(model, room);
    card(ui, None, |ui, rows| {
        let mut on = !model.is_paused;
        rows.setting(ui, (t!("status.upload"), None), |ui| {
            if switch(ui, &mut on, t!("status.upload")).changed() {
                asks.push(Ask::Pause(!on));
            }
        });
        message(ui, &line, tone, None);
        // One the user has not read yet and that does not show already.
        if let Some(problem) = &model.status.last_problem
            && tone != Tone::Error
            && room == Room::Fits
        {
            message(
                ui,
                &t!("status.last_problem", problem = &problem.message),
                Tone::Neutral,
                None,
            );
        }
    });
}

/// The used space as a line and a bar, and what is wrong with it or the plan.
fn space(
    ui: &mut Ui,
    rows: &mut Rows,
    (space, room, payment_failed): ((u64, u64), Room, bool),
    asks: &mut Vec<Ask>,
) {
    let used = words::used(space);
    rows.setting(ui, (t!("space.title"), Some(&used)), |ui| {
        account_page(ui, Button::secondary(t!("space.change_plan")), asks);
    });
    bar(ui, &used, space, room);
    if let Some((words, tone, fix)) = words::trouble(room, space, payment_failed)
        && message(ui, &words, tone, fix)
    {
        asks.push(Ask::AccountPage);
    }
}

/// The bar of the used space, named by its words.
fn bar(ui: &mut Ui, name: &str, (used, limit): (u64, u64), room: Room) {
    let palette = theme::palette(ui.ctx());
    let size = vec2(ui.available_width(), BAR + tokens::SPACE_M);
    let (slot, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, name));
    let track = Rect::from_min_size(
        slot.min + vec2(tokens::SPACE_L, 0.0),
        vec2((slot.width() - 2.0 * tokens::SPACE_L).max(0.0), BAR),
    );
    let color = match room {
        Room::Full => palette.error,
        _ if words::is_almost_full((used, limit)) => palette.warning,
        _ => palette.accent,
    };
    #[expect(clippy::cast_precision_loss, reason = "a share of a bar of some hundred pixels")]
    let share = (used as f32 / limit.max(1) as f32).clamp(0.0, 1.0);
    let painter = ui.painter();
    painter.rect_filled(track, BAR / 2.0, palette.control);
    // A little is visible as something: never narrower than round.
    let width = if used == 0 { 0.0 } else { (track.width() * share).max(BAR) };
    painter.rect_filled(Rect::from_min_size(track.min, vec2(width, BAR)), BAR / 2.0, color);
}

/// Who is signed in, the way to the account's page, and out.
fn account(ui: &mut Ui, rows: &mut Rows, model: &Model, asks: &mut Vec<Ask>) {
    if let Some(only) = model.leaving {
        message(ui, &words::leaving(only), Tone::Warning, None);
        rows.setting(ui, (t!("account.sign_out_ask"), None), |ui| {
            if Button::secondary(t!("account.sign_out")).show(ui).clicked() {
                asks.push(Ask::SignOutNow);
            }
            if Button::secondary(t!("account.stay")).show(ui).clicked() {
                asks.push(Ask::Stay);
            }
        });
        return;
    }
    let label =
        if model.email.is_some() { t!("account.signed_in_as") } else { t!("account.signed_in") };
    rows.setting(ui, (label, model.email.as_deref()), |ui| {
        if Button::secondary(t!("account.sign_out")).show(ui).clicked() {
            asks.push(Ask::SignOut);
        }
        if model.email.is_some() {
            account_page(ui, Button::secondary(t!("account.open")), asks);
        }
    });
}

/// `button`, which opens the account's page.
fn account_page(ui: &mut Ui, button: Button<'_>, asks: &mut Vec<Ask>) {
    if button.show(ui).clicked() {
        asks.push(Ask::AccountPage);
    }
}

/// What uploads and After upload: the kit's cards on this add-on's settings.
fn rules_group(ui: &mut Ui, form: &mut RulesForm, model: &Model, asks: &mut Vec<Ask>) {
    let settings = &model.settings;
    let mut rules = Rules::of(settings.upload_after, settings.kinds, Some(settings.after_upload));
    if rules::show(ui, form, &mut rules, &WORDS) {
        let mut taken = settings.clone();
        (taken.upload_after, taken.kinds) = (rules.upload_after(), rules.kinds());
        taken.after_upload = rules.after_upload().unwrap_or_default();
        asks.push(Ask::Rules(Box::new(taken)));
    }
    if model.can_share {
        ui.add_space(GROUP_GAP);
        links(ui, model, asks);
    }
}

/// Network and Upload hours: the kit's cards on this add-on's settings.
fn network_groups(ui: &mut Ui, row: &mut Row, model: &Model, asks: &mut Vec<Ask>) {
    let mut taken = model.settings.clone();
    let shown = Shown { speed: &model.speed, words: &PLACE, paused: model.is_paused };
    let did = network::show(ui, row, &mut taken.network, shown);
    if did.test {
        asks.push(Ask::Measure);
    }
    if did.changed {
        asks.push(Ask::Rules(Box::new(taken.normalized())));
    }
}

/// What a link plays.
fn links(ui: &mut Ui, model: &Model, asks: &mut Vec<Ask>) {
    group_title(ui, t!("link.title"));
    card(ui, None, |ui, rows| {
        let picked = model.settings.link_quality;
        let mut at = Quality::ALL.iter().position(|quality| *quality == picked).unwrap_or(0);
        rows.setting(ui, (t!("link.quality"), None), |ui| {
            let labels = Quality::ALL.map(Quality::label);
            if dropdown::choose(ui, Look::PANEL, &labels, &mut at, t!("link.quality"))
                && let Some(link_quality) = Quality::ALL.get(at).copied()
            {
                let taken = CloudStorageSettings { link_quality, ..model.settings.clone() };
                asks.push(Ask::Rules(Box::new(taken)));
            }
        });
        message(ui, words::plays(picked), Tone::Neutral, None);
    });
}

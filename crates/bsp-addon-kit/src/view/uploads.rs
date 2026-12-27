//! The Uploads card of a storage add-on's settings page ([`show`]): what the uploads do
//! (`crate::uploads::overview`), the same for every add-on that sends clips somewhere. From top to
//! bottom, each part only while it has something to say:
//!
//! - the switch that pauses the uploads;
//! - one line with their state, the time left included, which stands nowhere else;
//! - the figures in even columns: on their way, in the queue, at the place. One that is not known
//!   yet is a dash;
//! - while clips go up, how far all of it is, and a line per clip: its title, a thin bar, its
//!   percent, in the order they started;
//! - the files beside videos that are left to send;
//! - what an upload waits out now, and what failed, with "Try again".
//!
//! A click shows at once, before the control thread took it ([`Form`]). The card asks for no frame:
//! the control thread has the page drawn when something changed.

use bsp_i18n::{Text, decimal, integer, t};
use egui::accesskit::Role;
use egui::{Align, Rect, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette};
use ui_widgets::controls::chips::Tone;
use ui_widgets::controls::slider::progress_bar;
use ui_widgets::controls::toggles::switch;
use ui_widgets::layout::panel::{ROW_PAD_X, Rows, card, group_title, message_named};

use super::progress::bar;
use crate::uploads::jobs::CLIPS_AT_ONCE;
use crate::uploads::measure::MEASURING;
use crate::uploads::overview::{Details, Failed, Going, Left, Overview, Run, Share, State};
use crate::uploads::rates::mbit;

/// The height of a clip's line, its bar's width and the room of "100 %" (our own).
const CLIP_LINE: f32 = 26.0;
const CLIP_BAR: f32 = 112.0;
const PERCENT: f32 = 52.0;

/// The card in the add-on's words.
#[derive(Clone, Copy, Debug)]
pub struct UploadsWords {
    pub title: Text,
    /// The switch's label.
    pub switch: Text,
    /// The figure of the clips at the place ("In the cloud").
    pub stored: Text,
    /// The place is a folder: clips are copied there.
    pub is_copy: bool,
}

impl UploadsWords {
    /// How the kit's messages tell the two apart.
    const fn kind(&self) -> &'static str {
        if self.is_copy { "copy" } else { "upload" }
    }
}

/// What the user clicked and the control thread has not taken yet.
#[derive(Debug, Default)]
pub struct Form {
    paused: Option<bool>,
    /// The model's count of tries at the click.
    tried: Option<u64>,
}

/// What the card shows.
#[derive(Clone, Copy)]
pub struct Shown<'a> {
    pub overview: &'a Overview,
    pub is_paused: bool,
    /// The add-on's own word for why the uploads stopped, when the card beside it says more.
    pub stopped: Option<&'a str>,
}

/// What the user asked for this pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Did {
    pub pause: Option<bool>,
    pub try_again: bool,
}

/// Draws the card under its title (module doc).
pub fn show(ui: &mut Ui, form: &mut Form, words: &UploadsWords, shown: Shown<'_>) -> Did {
    let Shown { overview, is_paused, stopped } = shown;
    let mut did = Did::default();
    form.paused.take_if(|paused| *paused == is_paused);
    form.tried.take_if(|tried| overview.tries > *tried);
    group_title(ui, words.title.get());
    card(ui, None, |ui, rows| {
        let mut on = !form.paused.unwrap_or(is_paused);
        rows.setting(ui, (words.switch.get(), None), |ui| {
            if switch(ui, &mut on, words.switch.get()).changed() {
                form.paused = Some(!on);
                did.pause = Some(!on);
            }
        });
        let (line, tone) = line(overview, words.kind(), stopped);
        message_named(ui, &line, tone, None);
        if is_known(overview) {
            figures(ui, rows, overview, words);
        }
        if let Some(run) = &overview.run {
            let far = far(run);
            captioned(ui, (&far, None), run.share);
            for going in overview.going.iter().take(CLIPS_AT_ONCE) {
                clip(ui, going);
            }
            ui.add_space(tokens::SPACE_S);
        }
        if let Some(details) = &overview.details {
            rows.part(ui, tokens::SPACE_M);
            let (name, far) = details_words(details);
            captioned(ui, (name, Some(&far)), details.share);
        }
        if let Some(trouble) = &overview.trouble {
            message_named(ui, &t!("uploads.trouble", why = trouble), Tone::Neutral, None);
        }
        if let Some(failed) = &overview.failed {
            rows.part(ui, 0.0);
            let line = failed_words(failed, words.is_copy);
            let again = Some((t!("uploads.try_again"), Some(t!("uploads.try_again_name"))));
            let is_taken = form.tried.is_none();
            let press = |ui: &mut Ui| message_named(ui, &line, Tone::Error, again);
            if ui.add_enabled_ui(is_taken, press).inner {
                form.tried = Some(overview.tries);
                did.try_again = true;
            }
        }
    });
    did
}

/// Whether there is a figure to show: before the place is set up there is none.
const fn is_known(overview: &Overview) -> bool {
    overview.stored.is_some() || !matches!(overview.state, State::NotReady(_))
}

/// The state in one line and its tone.
fn line(overview: &Overview, kind: &str, stopped: Option<&str>) -> (String, Tone) {
    match &overview.state {
        State::Looking => (t!("uploads.looking").to_owned(), Tone::Neutral),
        State::UpToDate => (t!("uploads.up_to_date").to_owned(), Tone::Success),
        State::Partly => (t!("uploads.partly").to_owned(), Tone::Warning),
        State::Going(rest) => {
            let left = overview.run.and_then(|run| run.left);
            let going = match left {
                None => t!("uploads.going", kind),
                Some(Left::UnderAMinute) => t!("uploads.going_soon", kind),
                Some(Left::Minutes(minutes)) => t!("uploads.going_minutes", kind, minutes),
                Some(Left::Hours(hours)) => t!("uploads.going_hours", kind, hours),
            };
            let line = match rest {
                Some(why) => t!("uploads.rest", going, why),
                None => going,
            };
            (line, Tone::Accent)
        }
        State::Details => (t!("uploads.sends_details").to_owned(), Tone::Accent),
        State::Testing => (MEASURING.get().to_owned(), Tone::Accent),
        State::Starting => (t!("uploads.starting").to_owned(), Tone::Accent),
        State::NotReady(why) | State::Waiting(why) => (why.clone(), Tone::Warning),
        State::Held(why) => (t!("uploads.held", kind, why), Tone::Warning),
        State::Paused => (t!("uploads.paused", kind), Tone::Neutral),
        State::Stopped(why) => match stopped {
            Some(why) => (why.to_owned(), Tone::Warning),
            None => (why.clone(), Tone::Error),
        },
    }
}

/// "3.2 of 12 GB, 740 Mbit/s".
fn far(run: &Run) -> String {
    let (sent, total, unit) = sizes(run.sent, run.total);
    match run.rate {
        Some(rate) => t!("uploads.far_at", sent, total, unit, rate = mbit(rate)),
        None => t!("uploads.far", sent, total, unit),
    }
}

/// Two sizes in the unit of the second one, which has two digits or more in it or one behind the
/// comma. Both are rounded down, so the first is never the whole before it is.
fn sizes(sent: u64, total: u64) -> (String, String, &'static str) {
    const UNITS: [(u64, &str); 3] =
        [(1_000_000_000_000, "TB"), (1_000_000_000, "GB"), (1_000_000, "MB")];
    let (unit, name) = UNITS.into_iter().find(|(unit, _)| total >= *unit).unwrap_or((1_000, "KB"));
    let say = |bytes: u64| {
        let tenths = u32::try_from(bytes / (unit / 10)).unwrap_or(u32::MAX);
        if tenths < 100 && !tenths.is_multiple_of(10) {
            decimal(f64::from(tenths) / 10.0, 1)
        } else {
            integer(i64::from(tenths / 10))
        }
    };
    (say(sent), say(total), name)
}

fn details_words(details: &Details) -> (&'static str, String) {
    let Details { done, total, .. } = *details;
    (t!("uploads.details"), t!("uploads.details_far", done, total))
}

fn failed_words(failed: &Failed, is_copy: bool) -> String {
    let Failed { clips, details, why } = failed;
    match clips {
        0 => t!("uploads.failed_details", count = *details, why),
        _ if is_copy => t!("uploads.failed_copy", count = *clips, why),
        _ => t!("uploads.failed", count = *clips, why),
    }
}

/// The three figures in even columns, each a big number over its quiet name.
fn figures(ui: &mut Ui, rows: &mut Rows, overview: &Overview, words: &UploadsWords) {
    let (number, name) = (TypeRole::Title, TypeRole::Small);
    let height = 2.0 * tokens::SPACE_M + number.line_height() + name.line_height();
    let (rect, _) = rows.part(ui, height);
    let palette = theme::palette(ui.ctx());
    let inner = rect.shrink2(vec2(ROW_PAD_X, tokens::SPACE_M));
    let width = inner.width() / 3.0;
    let kind = words.kind();
    let going = t!("uploads.figure_going", kind);
    let figures = [
        (going.as_str(), Some(overview.going.len())),
        (t!("uploads.figure_queued"), overview.queued),
        (words.stored.get(), overview.stored),
    ];
    let mut left = inner.left();
    for (label, figure) in figures {
        let column = Rect::from_min_size(pos2(left, inner.top()), vec2(width, inner.height()));
        left += width;
        let said = figure.map_or_else(
            || "\u{2013}".to_owned(),
            |figure| integer(i64::try_from(figure).unwrap_or(i64::MAX)),
        );
        let response = ui.interact(column, ui.scope_id().with(("figure", label)), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{label}: {said}")));
        let room = (width - tokens::SPACE_S).max(0.0);
        let ink = if figure.is_some() { palette.text_primary } else { palette.text_secondary };
        let big = text::line(ui, &said, number.font(), ink, room);
        let small = text::line(ui, label, name.font(), palette.text_secondary, room);
        let under = column.top() + number.line_height();
        ui.painter().galley(column.min, big, ink);
        ui.painter().galley(pos2(column.left(), under), small, palette.text_secondary);
    }
}

/// A line of words, with others at its end, over the bar of `share` on the card's columns.
fn captioned(ui: &mut Ui, (words, end): (&str, Option<&str>), share: Share) {
    let palette = theme::palette(ui.ctx());
    let height = TypeRole::Body.line_height() + tokens::GAP_6;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let inner = rect.shrink2(vec2(ROW_PAD_X, 0.0));
    let after = end.map_or(0.0, |end| {
        end_line(ui, (inner.right(), inner.top()), end, &palette) + tokens::SPACE_M
    });
    let room = (inner.width() - after).max(0.0);
    let line = text::line(ui, words, TypeRole::Body.font(), palette.text_primary, room);
    ui.painter().galley(inner.min, line, palette.text_primary);
    let name = end.map_or_else(|| words.to_owned(), |end| format!("{words}: {end}"));
    bar(ui, Some(share.fraction()), &name);
}

/// Quiet words that end at `right`; their width.
fn end_line(ui: &Ui, (right, top): (f32, f32), words: &str, palette: &Palette) -> f32 {
    let font = TypeRole::Body.font();
    let line = text::line(ui, words, font, palette.text_secondary, f32::INFINITY);
    let width = line.size().x;
    ui.painter().galley(pos2(right - width, top), line, palette.text_secondary);
    width
}

/// A clip on its way: its title, cut where the bar begins, and how far it is.
fn clip(ui: &mut Ui, going: &Going) {
    let palette = theme::palette(ui.ctx());
    let size = vec2(ui.available_width(), CLIP_LINE);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let inner = rect.shrink2(vec2(ROW_PAD_X, 0.0));
    let title = if going.title.is_empty() { t!("uploads.untitled") } else { &going.title };
    let share = Share::of(going.done, going.total);
    let bar_left = inner.right() - PERCENT - CLIP_BAR;
    let room = (bar_left - tokens::SPACE_M - inner.left()).max(0.0);
    let line = text::line(ui, title, TypeRole::Body.font(), palette.text_secondary, room);
    let top = inner.center().y - line.size().y / 2.0;
    let is_cut = line.elided;
    ui.painter().galley(pos2(inner.left(), top), line, palette.text_secondary);
    let percent = t!("uploads.percent", percent = share.percent());
    end_line(ui, (inner.right(), top), &percent, &palette);
    let slot =
        Rect::from_min_max(pos2(bar_left, rect.top()), pos2(bar_left + CLIP_BAR, rect.bottom()));
    let layout = egui::Layout::left_to_right(Align::Center);
    let mut child = ui.new_child(UiBuilder::new().max_rect(slot).layout(layout));
    progress_bar(&mut child, Some(share.fraction()), CLIP_BAR, title);
    if is_cut {
        response.on_hover_text(title);
    }
}

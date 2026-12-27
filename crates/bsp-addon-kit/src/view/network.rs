//! The Network and Upload hours cards of an add-on that uploads over the user's line: the S3
//! add-on's and Backspin Cloud's pages draw the same two groups, so they live here once. They are
//! open like every other group, so nothing has to be unfolded first. Each row holds one kind of control, so the card's controls
//! stand in one column (`ui_widgets::layout::column`):
//!
//! - **Limit upload speed:** a switch, off unless the user turns it on; while on, "Upload at
//!   most" with the rate typed or stepped in a unit the user picks. A measurement never sets
//!   it: the limit is the user's alone.
//! - **Your upload speed:** the line's upload speed, typed in the same control; until the user
//!   types it, the speed test's (the rate to the place over the uploads' connections,
//!   so at most what the place takes). Uploads go only while 80 % of
//!   it is free, so they wait while this PC's other traffic uses 20 % of it; the level itself is
//!   not a setting.
//! - **Speed test:** the upload rate the last test measured and when, "Test speed", and the
//!   test's life while it runs (`super::speed`).
//! - **Upload on metered connections:** a switch.
//! - **Upload hours:** any time, or windows of days and hours; each window has its days, its
//!   start and its end hour and a remove button.
//!
//! The cards work on the add-on's [`NetworkLimits`] and say its place's words ([`PlaceWords`]).
//! [`show`] says what the user did ([`Did`]), so the add-on posts its whole rules at once, as with
//! the rules' cards (`super::rules`).

use bsp_cloud::settings::{MAX_TIME_WINDOWS, NetworkLimits, TimeWindow, Weekdays};
use bsp_i18n::t;
use bsp_model::units::Bitrate;
use egui::Ui;
use ui_theme::theme::{icons, tokens};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::chips::Tone;
use ui_widgets::controls::dropdown::{self, Look};
use ui_widgets::controls::number::{self, Rate};
use ui_widgets::controls::stepper::stepper;
use ui_widgets::controls::toggles::switch;
use ui_widgets::layout::page as frame;
use ui_widgets::layout::panel::{Rows, card, group_title, message};

use super::speed::Row;
use crate::uploads::measure::{PlaceWords, Speed};

/// The limit a switched-on limit starts at (our own number; the user types the line's own).
const LIMIT_START: Bitrate = Bitrate::from_mbps(50);
/// The day sets a window offers.
fn day_sets() -> [(Weekdays, &'static str); 3] {
    [
        (Weekdays::ALL, t!("hours.every_day")),
        (Weekdays::WORKDAYS, t!("hours.weekdays")),
        (Weekdays::of(&[5, 6]), t!("hours.weekends")),
    ]
}

/// What the user did on the cards in a pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Did {
    /// The limits changed.
    pub changed: bool,
    /// "Test speed" was clicked.
    pub test: bool,
}

/// What the cards show besides the limits.
#[derive(Clone, Copy)]
pub struct Shown<'a> {
    pub speed: &'a Speed,
    pub words: &'a PlaceWords,
    /// The user paused the uploads: a line says where to switch them on.
    pub paused: bool,
}

/// Draws both groups (module doc), the speed test's row with its memory `row`.
pub fn show(ui: &mut Ui, row: &mut Row, net: &mut NetworkLimits, shown: Shown<'_>) -> Did {
    let mut did = Did::default();
    group_title(ui, t!("network.title"));
    card(ui, None, |ui, rows| {
        did.changed |= speed_limit(ui, rows, net);
        let free = 100 - NetworkLimits::BUSY_SHARE_PERCENT;
        let hint =
            if net.line.is_some() { t!("network.typed", free) } else { t!("network.tested", free) };
        rows.setting(ui, (t!("network.speed"), Some(&hint)), |ui| {
            let spec = Rate {
                name: t!("network.line"),
                range: NetworkLimits::LINE,
                signs: (t!("network.lower"), t!("network.higher")),
            };
            let mut line = net.capacity();
            if number::rate(ui, &mut line, &spec) {
                net.line = Some(line);
                net.quiet_line = net.busy_level();
                did.changed = true;
            }
        });
        did.test = row.show(ui, rows, (net.measured, shown.speed), shown.words);
        rows.setting(ui, (t!("network.metered"), None), |ui| {
            did.changed |= switch(ui, &mut net.metered, t!("network.metered")).changed();
        });
    });
    if shown.paused {
        message(ui, t!("network.paused"), Tone::Neutral, None);
    }
    ui.add_space(frame::LINE_GAP);
    group_title(ui, t!("hours.title"));
    card(ui, None, |ui, rows| did.changed |= hours(ui, rows, net));
    did
}

/// The speed limit's switch and, while it is on, its rate; whether they changed it.
fn speed_limit(ui: &mut Ui, rows: &mut Rows, net: &mut NetworkLimits) -> bool {
    let mut changed = false;
    let mut limited = net.rate_limit.is_some();
    rows.setting(ui, (t!("network.limit"), None), |ui| {
        if switch(ui, &mut limited, t!("network.limit")).changed() {
            net.rate_limit = limited.then_some(LIMIT_START);
            net.by_hand.rate_limit = true;
            changed = true;
        }
    });
    if let Some(mut rate) = net.rate_limit {
        rows.setting(ui, (t!("network.at_most"), None), |ui| {
            let spec = Rate {
                name: t!("network.limit_name"),
                range: NetworkLimits::RATE_LIMIT,
                signs: (t!("network.slower"), t!("network.faster")),
            };
            if number::rate(ui, &mut rate, &spec) {
                net.rate_limit = Some(rate);
                net.by_hand.rate_limit = true;
                changed = true;
            }
        });
    }
    changed
}

/// The upload hours: a row per window and one to add; whether they changed.
fn hours(ui: &mut Ui, rows: &mut Rows, net: &mut NetworkLimits) -> bool {
    let mut changed = false;
    let mut remove = None;
    if net.hours.is_empty() {
        rows.setting(ui, (t!("hours.any"), Some(t!("hours.any_note"))), |ui| {
            if Button::secondary(t!("hours.set")).show(ui).clicked() {
                net.hours.push(TimeWindow { days: Weekdays::ALL, start: 22 * 60, end: 7 * 60 });
                changed = true;
            }
        });
        return changed;
    }
    for (index, window) in net.hours.iter_mut().enumerate() {
        let name = t!("hours.name", number = index + 1);
        let label = if index == 0 { t!("hours.between") } else { "" };
        rows.setting(ui, (label, None), |ui| {
            if Button::icon_small(icons::X, t!("hours.remove")).show(ui).clicked() {
                remove = Some(index);
            }
            changed |= hour(ui, &mut window.end, (t!("hours.earlier_end"), t!("hours.later_end")));
            changed |=
                hour(ui, &mut window.start, (t!("hours.earlier_start"), t!("hours.later_start")));
            let sets = day_sets();
            let mut at = sets.iter().position(|(days, _)| *days == window.days).unwrap_or(0);
            let labels = sets.map(|(_, label)| label);
            if dropdown::choose(ui, Look::PANEL, &labels, &mut at, &name)
                && let Some((days, _)) = sets.get(at)
            {
                window.days = *days;
                changed = true;
            }
        });
    }
    if let Some(index) = remove {
        net.hours.remove(index);
        changed = true;
    }
    if net.hours.len() < MAX_TIME_WINDOWS {
        rows.setting(ui, ("", None), |ui| {
            if Button::subtle(t!("hours.add")).with_icon(icons::PLUS).show(ui).clicked() {
                net.hours.push(TimeWindow { days: Weekdays::ALL, start: 22 * 60, end: 7 * 60 });
                changed = true;
            }
        });
    }
    changed
}

/// A stepper over whole hours of the day at `minute`; whether it moved.
fn hour(ui: &mut Ui, minute: &mut u16, names: (&str, &str)) -> bool {
    let shown = format!("{:02}:{:02}", *minute / 60, *minute % 60);
    let step = stepper(ui, &shown, names, tokens::ROW_STEPPER_WIDTH);
    let hour = *minute / 60;
    let moved = if step.less.clicked() {
        Some((hour + 23) % 24)
    } else if step.more.clicked() {
        Some((hour + 1) % 24)
    } else {
        None
    };
    moved.is_some_and(|hour| {
        *minute = hour * 60;
        true
    })
}

//! The speed test's row in the Network group (`super::network`). The test's life reads on the
//! row itself, sparse (rule `ui`):
//!
//! - **Started at once.** The click turns the button into a disabled "Testing…" in the same
//!   pass, before the control thread has taken the ask ([`Row`] holds the click until the
//!   model's count of asks passes it), so a second click cannot start a second test.
//! - **While it runs** a line under the row says what it does and how long: "Testing upload speed…
//!   84 Mbit/s, 6 s left" (the test is the upload alone, a few seconds). An asked test that waits
//!   says what holds it ("Waiting: a game is running."). The page has no frame of its own: the app
//!   sends one only on input or when the page asks (`super::OpenView`). So while a test
//!   runs or waits the page asks for its next frame after [`TICK`], the control thread's round,
//!   which also brings the new countdown: one frame a second, never one per display frame.
//! - **Done.** The row's hint shows the new result with its time, and a short "Tested" with a
//!   check stands beside the button for [`MOMENT_HOLD`], then fades, as the library's
//!   "Uploaded" moment does; during its last [`motion::SLOW`] it asks for
//!   frames.
//! - **Failed.** The error in words under the row, in the error tone, and the button says
//!   "Try again"; it stays until the user asks again or a later test ends well. The control
//!   thread logs it once.

use std::time::Duration;

use bsp_cloud::settings::LineMeasurement;
use bsp_i18n::{Text, t, text};
use egui::Ui;
use ui_theme::theme::{self, icons, motion};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::chips::Tone;
use ui_widgets::layout::panel::{Rows, message};

use crate::uploads::measure::{PlaceWords, Run, Speed};
use crate::uploads::rates::mbit;

/// While a test runs or waits, the page's next frame comes after this: the control thread's
/// round (`crate::uploads::gates::TICK`), which moves the countdown (module doc).
pub const TICK: Duration = Duration::from_secs(1);
/// The "Tested" moment stands this long before it fades (the library's `MOMENT_HOLD`, our own).
pub const MOMENT_HOLD: f64 = 2.4;

/// The button's words at rest, running and after a failure.
pub const TEST: Text = text!("speed.test");
pub const TESTING: Text = text!("speed.testing");
pub const TRY_AGAIN: Text = text!("speed.again");
/// The moment's words.
pub const TESTED: Text = text!("speed.tested");

/// The row's memory between passes (module doc).
#[derive(Default)]
pub struct Row {
    /// The model's asks when the user clicked, until the control thread took the click.
    clicked: Option<u64>,
    /// The results the row has seen; `None` before its first pass, so a page that opens after
    /// a test shows no moment for it.
    seen: Option<u64>,
    /// When the "Tested" moment began, on the frame clock.
    moment: Option<f64>,
}

impl Row {
    /// Draws the row into `rows` and its line under it (module doc): the last test's result and the
    /// life of the one that runs; whether the user asks for a test.
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        rows: &mut Rows,
        (found, speed): (Option<LineMeasurement>, &Speed),
        words: &PlaceWords,
    ) -> bool {
        let mut is_asked = false;
        let now = ui.input(|input| input.time);
        if self.clicked.is_some_and(|at| speed.asks > at) {
            self.clicked = None;
        }
        if self.seen.is_some_and(|seen| speed.done > seen) {
            self.moment = Some(now);
        }
        self.seen = Some(speed.done);
        let run = speed.run.clone().or_else(|| self.clicked.map(|_| Run::Starting));
        if run.is_some() {
            self.moment = None;
        }
        let hint = measured(found, speed, words);
        rows.setting(ui, (t!("speed.title"), Some(&hint)), |ui| {
            let label = match (&run, &speed.failed) {
                (Some(_), _) => TESTING,
                (None, Some(_)) => TRY_AGAIN,
                (None, None) => TEST,
            };
            let width = Button::secondary(TEST.get())
                .width(ui)
                .max(Button::secondary(TESTING.get()).width(ui));
            let button = Button::secondary(label.get()).min_width(width);
            if ui.add_enabled_ui(run.is_none(), |ui| button.show(ui)).inner.clicked() {
                self.clicked = Some(speed.asks);
                is_asked = true;
            }
            if let Some(left) =
                self.moment.map(|at| MOMENT_HOLD - (now - at)).filter(|left| *left > 0.0)
            {
                tested(ui, moment_opacity(ui.ctx(), left));
            } else {
                self.moment = None;
            }
        });
        match (&run, &speed.failed) {
            (Some(run), _) => {
                let tone =
                    if matches!(run, Run::Waiting(_)) { Tone::Warning } else { Tone::Accent };
                message(ui, &running(run, words), tone, None);
                ui.ctx().request_repaint_after(TICK);
            }
            (None, Some(why)) => {
                message(ui, &t!("speed.failed", why), Tone::Error, None);
            }
            (None, None) => {}
        }
        is_asked
    }
}

/// What the speed test measured, in one line: the upload rate to the place, over as many
/// connections as the uploads use (it never sets the speed limit, which is the
/// user's alone), and when, in local time (module doc, Done).
fn measured(found: Option<LineMeasurement>, speed: &Speed, words: &PlaceWords) -> String {
    let Some(found) = found else {
        return t!("speed.never").to_owned();
    };
    let at = found.at.with_offset_minutes(speed.offset_minutes).to_civil();
    let today = speed.local_now.to_civil();
    let (rate, time) = (mbit(found.upload), format!("{:02}:{:02}", at.hour, at.minute));
    let to = words.to;
    if (at.year, at.month, at.day) == (today.year, today.month, today.day) {
        t!("speed.measured_today", rate, to, time)
    } else {
        t!("speed.measured", rate, to, day = at.day, month = month(at.month), time)
    }
}

/// The short name of the month `number`, from 1.
fn month(number: u8) -> &'static str {
    let names = [
        t!("month.jan"),
        t!("month.feb"),
        t!("month.mar"),
        t!("month.apr"),
        t!("month.may"),
        t!("month.jun"),
        t!("month.jul"),
        t!("month.aug"),
        t!("month.sep"),
        t!("month.oct"),
        t!("month.nov"),
        t!("month.dec"),
    ];
    names.get(usize::from(number).saturating_sub(1)).copied().unwrap_or_default()
}

/// The line under a running or waiting speed test (module doc, While it runs).
fn running(run: &Run, words: &PlaceWords) -> String {
    match run {
        Run::Waiting(why) => why.clone(),
        Run::Starting => t!("speed.starting").to_owned(),
        Run::Uploading { left, rate: Some(rate) } => {
            t!("speed.uploading_at", rate = mbit(*rate), left = *left)
        }
        Run::Uploading { left, rate: None } => t!("speed.uploading", left = *left),
        Run::Reading { left } => t!("speed.reading", from = words.from, left = *left),
    }
}

/// The "Tested" moment at `opacity`: the check and the word in the success ink.
fn tested(ui: &mut Ui, opacity: f32) {
    let ink = theme::palette(ui.ctx()).success;
    ui.scope(|ui| {
        ui.multiply_opacity(opacity);
        let label = egui::RichText::new(TESTED.get()).color(ink);
        ui.label(label);
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(icons::SIZE_SMALL, icons::SIZE_SMALL),
            egui::Sense::hover(),
        );
        icons::paint(ui.painter(), icons::CHECK, rect.center(), icons::SIZE_SMALL, ink);
    });
}

/// The moment's opacity with `left` seconds of it to go: whole until its last
/// [`motion::SLOW`], then fading; under reduced motion whole to its end. Asks for the frame
/// where the fade starts, and frames while it fades. The same curve as the library's
/// "Uploaded" moment, which keeps its own private copy (`ui_library`, card).
fn moment_opacity(ctx: &egui::Context, left: f64) -> f32 {
    let fade = f64::from(motion::seconds(ctx, motion::SLOW));
    if left > fade {
        ctx.request_repaint_after(Duration::from_secs_f64(left - fade));
        return 1.0;
    }
    ctx.request_repaint();
    #[expect(clippy::cast_possible_truncation, reason = "a fraction for an opacity")]
    let part = (left / fade).clamp(0.0, 1.0) as f32;
    part
}

#[cfg(test)]
mod tests {
    use bsp_model::time::WallTime;
    use bsp_model::units::Bitrate;

    use super::*;

    #[test]
    fn the_result_of_a_test_reads_with_its_date_in_local_time() {
        // 12 Nov 2026, 21:30 UTC.
        let now = WallTime::from_unix_millis(1_794_519_000_000);
        let speed = Speed { local_now: now, offset_minutes: 60, ..Speed::default() };
        let word = text!("speed.tested");
        let words = PlaceWords {
            to: word,
            from: word,
            at: word,
            tested: |_| String::new(),
            typed: |_| String::new(),
        };
        let earlier = LineMeasurement {
            at: WallTime::from_unix_millis(1_794_000_000_000),
            interface: 7,
            upload: Bitrate::from_mbps(121),
            download: None,
        };
        let line = measured(Some(earlier), &speed, &words);
        assert!(line.ends_with("; tested 6 Nov 22:20."), "another day, local time: {line}");
    }
}

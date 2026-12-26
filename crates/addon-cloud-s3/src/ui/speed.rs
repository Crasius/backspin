//! The speed test's row in the Network group (`super::network`). The test's life reads on the
//! row itself, sparse (rule `ui`):
//!
//! - **Started at once.** The click turns the button into a disabled "Testing…" in the same
//!   pass, before the control thread has taken the ask ([`Row`] holds the click until the
//!   model's count of asks passes it), so a second click cannot start a second test.
//! - **While it runs** a line under the row says what it does and how long: "Testing upload speed…
//!   84 Mbit/s, 6 s left" (the test is the upload alone, a few seconds). An asked test that waits
//!   says what holds it ("Waiting: a game is running."). The page has no frame of its own: the app
//!   sends one only on input or when the page asks (`bsp_addon_kit::view::thread`). So while a test
//!   runs or waits the page asks for its next frame after [`TICK`], the control thread's round,
//!   which also brings the new countdown: one frame a second, never one per display frame.
//! - **Done.** The row's hint shows the new result with its time, and a short "Tested" with a
//!   check stands beside the button for [`MOMENT_HOLD`], then fades, as the library's
//!   "Uploaded" moment does; during its last [`motion::SLOW`] it asks for
//!   frames.
//! - **Failed.** The error in words under the row, in the error tone, and the button says
//!   "Try again"; it stays until the user asks again or a later test ends well. The control
//!   thread logs it once (`crate::upload::status::Board::problem`).

use std::time::Duration;

use bsp_i18n::{Text, t, text};
use bsp_model::time::WallTime;
use bsp_model::units::Bitrate;
use egui::Ui;
use ui_theme::theme::{self, icons, motion};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::chips::Tone;
use ui_widgets::layout::panel::{Rows, message};

use super::{Ask, Model, words};

/// While a test runs or waits, the page's next frame comes after this: the control thread's
/// round (`crate::upload::gates::TICK`), which moves the countdown (module doc).
pub(super) const TICK: Duration = Duration::from_secs(1);
/// The "Tested" moment stands this long before it fades (the library's `MOMENT_HOLD`, our own).
pub(super) const MOMENT_HOLD: f64 = 2.4;

/// The button's words at rest, running and after a failure.
pub(super) const TEST: Text = text!("speed.test");
pub(super) const TESTING: Text = text!("speed.testing");
pub(super) const TRY_AGAIN: Text = text!("speed.again");
/// The moment's words.
pub(super) const TESTED: Text = text!("speed.tested");

/// What the page shows of the speed test (module doc); the control thread fills it
/// (`crate::upload::measure::Measuring::shown`).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Speed {
    /// A test runs or waits.
    pub(crate) run: Option<Run>,
    /// Why the last test failed, while no other runs.
    pub(crate) failed: Option<String>,
    /// The user's asks the control thread took.
    pub(crate) asks: u64,
    /// The tests that ended with a result.
    pub(crate) done: u64,
    /// Now, in local time, for the result's day.
    pub(crate) local_now: WallTime,
    /// Minutes to add to UTC for local time.
    pub(crate) offset_minutes: i32,
}

/// A test that runs or waits: its step and, in whole seconds, the time the step has left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Run {
    /// Asked, held back: what holds it, as a sentence.
    Waiting(String),
    /// Taken, before the upload.
    Starting,
    /// The rate so far, from its first second on.
    Uploading {
        left: u32,
        rate: Option<Bitrate>,
    },
    Reading {
        left: u32,
    },
}

/// The row's memory between passes (module doc).
#[derive(Default)]
pub(crate) struct Row {
    /// The model's asks when the user clicked, until the control thread took the click.
    clicked: Option<u64>,
    /// The results the row has seen; `None` before its first pass, so a page that opens after
    /// a test shows no moment for it.
    seen: Option<u64>,
    /// When the "Tested" moment began, on the frame clock.
    moment: Option<f64>,
}

impl Row {
    /// Draws the row into `rows` and its line under it (module doc).
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        rows: &mut Rows,
        model: &Model,
        asks: &mut Vec<Ask>,
    ) {
        let speed = &model.speed;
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
        let measured = words::measured(model.cloud.network.measured, speed);
        rows.setting(ui, (t!("speed.title"), Some(&measured)), |ui| {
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
                asks.push(Ask::Measure);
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
                message(ui, &words::running(run), tone, None);
                ui.ctx().request_repaint_after(TICK);
            }
            (None, Some(why)) => {
                message(ui, &t!("speed.failed", why), Tone::Error, None);
            }
            (None, None) => {}
        }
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

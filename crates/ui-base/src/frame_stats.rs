//! The frame stats overlay (Ctrl+Shift+F): frame rate, CPU frame and UI build time as percentiles
//! of the last [`HISTORY`] frames and a sparkline against the 240 Hz and 165 Hz budgets, the
//! monitor's refresh rate, the renderer, the zoom and font atlas, and the memory: the heap's live
//! bytes and the largest caches ([`crate::runtime::holders`]). Samples are recorded every frame,
//! shown or not, so the numbers are there the moment the overlay opens; recording costs three
//! ring-buffer pushes.
//!
//! egui is reactive: an idle app draws no frames, so the frame rate is "frames in the last
//! second", which drops to the overlay's own slow refresh while nothing moves. The UI build time
//! comes from the app's [`bsp_model::time::Clock`] (RS-ENG-01), measured around its `ui()`.

use std::collections::VecDeque;
use std::time::Duration;

use bsp_model::time::TimeSpan;
use egui::{Align2, Key, Modifiers, Order, Rect, Sense, Stroke, Ui, pos2, vec2};
use raw_window_handle::HasWindowHandle;

use crate::platform::{self, gl::Renderer};
use crate::runtime;
use ui_theme::narrow;
use ui_theme::theme::{self, Palette, tokens};

/// Whole-frame budgets of the target monitors, in milliseconds.
pub const BUDGET_240_HZ_MS: f32 = 1000.0 / 240.0;
pub const BUDGET_165_HZ_MS: f32 = 1000.0 / 165.0;
/// Frames kept for the percentiles and the sparkline.
pub const HISTORY: usize = 240;
/// The open overlay refreshes this often while the app is otherwise idle.
const IDLE_REFRESH_SECONDS: f32 = 0.25;
/// Re-read the monitor's refresh rate this often (the window may move to another monitor).
const MONITOR_POLL_SECONDS: f64 = 0.5;
const SPARK_HEIGHT: f32 = 40.0;
const SPARK_SCALE_MS: f32 = 2.0 * BUDGET_240_HZ_MS;
/// Caches the memory line names, the largest first.
const SHOWN_HOLDERS: usize = 4;

/// p50, p95 and p99 of a set of samples (nearest rank).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Percentiles {
    pub p50: f32,
    pub p95: f32,
    pub p99: f32,
}

impl Percentiles {
    pub fn of(samples: impl IntoIterator<Item = f32>) -> Self {
        let mut sorted: Vec<f32> =
            samples.into_iter().filter(|sample| sample.is_finite()).collect();
        sorted.sort_unstable_by(f32::total_cmp);
        let at = |quantile: f32| {
            let last = sorted.len().saturating_sub(1);
            sorted.get(nearest_rank(last, quantile)).copied().unwrap_or_default()
        };
        Self { p50: at(0.50), p95: at(0.95), p99: at(0.99) }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a rank within a 240-sample history"
)]
fn nearest_rank(last: usize, quantile: f32) -> usize {
    (last as f32 * quantile).round() as usize
}

/// The font atlas's size in texels.
#[expect(
    clippy::redundant_closure_for_method_calls,
    reason = "the suggested method path does not satisfy the closure's higher-ranked lifetime"
)]
pub fn atlas_size(ctx: &egui::Context) -> [usize; 2] {
    ctx.fonts(|fonts| fonts.font_image_size())
}

pub struct FrameStats {
    renderer: Renderer,
    /// The CPU time per frame (UI, tessellation and paint, not the wait for the display), in ms.
    frame_ms: VecDeque<f32>,
    /// Time spent in the app's `ui()`, in ms.
    ui_ms: VecDeque<f32>,
    /// Input time of the recent frames, in seconds.
    times: VecDeque<f64>,
    refresh_hz: Option<u32>,
    refresh_checked_at: Option<f64>,
}

impl FrameStats {
    /// `renderer` from [`platform::gl::renderer`] on the creation context's GL context.
    pub fn new(renderer: Renderer) -> Self {
        Self {
            renderer,
            frame_ms: VecDeque::with_capacity(HISTORY),
            ui_ms: VecDeque::with_capacity(HISTORY),
            times: VecDeque::with_capacity(HISTORY),
            refresh_hz: None,
            refresh_checked_at: None,
        }
    }

    /// Records this frame (its UI build took `ui_build`, the whole frame before it `cpu`), toggles the overlay on Ctrl+Shift+F and
    /// paints it while `shown`. True when the toggle changed `shown`, so the app saves its
    /// settings. Call at the very end of the app's `ui()`.
    pub fn finish(
        &mut self,
        ui: &Ui,
        window: &impl HasWindowHandle,
        (ui_build, cpu): (TimeSpan, Option<Duration>),
        shown: &mut bool,
    ) -> bool {
        let ctx = ui.ctx();
        let now = ctx.input(|input| input.time);
        self.record(now, ui_build, cpu);
        let toggled = toggle(ctx, shown);
        if *shown {
            let is_due =
                self.refresh_checked_at.is_none_or(|checked| now - checked >= MONITOR_POLL_SECONDS);
            if is_due {
                self.refresh_hz = platform::monitor_refresh_hz(window);
                self.refresh_checked_at = Some(now);
            }
            self.show(ctx, now);
            ctx.request_repaint_after_secs(IDLE_REFRESH_SECONDS);
        }
        toggled
    }

    /// One frame's samples: its input time, the UI build and the CPU time of the frame before.
    pub fn record(&mut self, now: f64, ui_build: TimeSpan, cpu: Option<Duration>) {
        push(&mut self.ui_ms, narrow(ui_build.as_secs_f64() * 1000.0));
        push(&mut self.times, now);
        if let Some(cpu) = cpu {
            push(&mut self.frame_ms, cpu.as_secs_f32() * 1000.0);
        }
    }

    /// The overlay's text lines for this frame.
    pub fn lines(&self, ctx: &egui::Context, now: f64) -> Vec<String> {
        let fps = self.times.iter().filter(|time| now - **time <= 1.0).count();
        let frame = Percentiles::of(self.frame_ms.iter().copied());
        let ui = Percentiles::of(self.ui_ms.iter().copied());
        let atlas = atlas_size(ctx);
        let refresh = self.refresh_hz.map_or("unknown".to_owned(), |hz| format!("{hz} Hz"));
        let software = if self.renderer.is_software { " (software)" } else { "" };
        vec![
            format!("{fps:>3} fps   dt {:.2} ms", ctx.input(|input| input.unstable_dt) * 1000.0),
            format!(
                "CPU frame  p50 {:.2}  p95 {:.2}  p99 {:.2} ms",
                frame.p50, frame.p95, frame.p99
            ),
            format!("UI build   p50 {:.2}  p95 {:.2}  p99 {:.2} ms", ui.p50, ui.p95, ui.p99),
            format!("budget {BUDGET_240_HZ_MS:.2} ms @240 Hz, {BUDGET_165_HZ_MS:.2} ms @165 Hz"),
            format!(
                "monitor {refresh}, zoom {:.0} %, font atlas {}x{}",
                ctx.pixels_per_point() * 100.0,
                atlas[0],
                atlas[1]
            ),
            format!("{}, {}{software}", self.renderer.api, self.renderer.device),
            format!("heap {} live", megabytes(platform::heap::live_bytes())),
            memory_line(&runtime::holders()),
        ]
    }

    fn show(&self, ctx: &egui::Context, now: f64) {
        let palette = theme::palette(ctx);
        let lines = self.lines(ctx, now);
        egui::Area::new(egui::Id::unique("ui-base frame stats"))
            .order(Order::Debug)
            .anchor(Align2::RIGHT_TOP, vec2(-tokens::SPACE_M, 52.0))
            .interactable(false)
            .show(ctx, |ui| {
                theme::style::words_frame(&palette).show(ui, |ui| {
                    let font = tokens::TypeRole::Small.font();
                    for line in &lines {
                        ui.label(
                            egui::RichText::new(line)
                                .font(font.clone())
                                .color(palette.text_primary),
                        );
                    }
                    ui.add_space(tokens::SPACE_XS);
                    self.sparkline(ui, &palette);
                });
            });
    }

    /// One column per frame (CPU frame time), with the 240 Hz and 165 Hz budgets as lines.
    fn sparkline(&self, ui: &mut Ui, palette: &Palette) {
        let width = narrow_count(HISTORY);
        let (rect, _) = ui.allocate_exact_size(vec2(width, SPARK_HEIGHT), Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, tokens::RADIUS_SMALL, palette.panel);
        let y_of = |ms: f32| rect.bottom() - (ms / SPARK_SCALE_MS).clamp(0.0, 1.0) * rect.height();
        let start = rect.left() + narrow_count(HISTORY - self.frame_ms.len());
        for (index, ms) in self.frame_ms.iter().enumerate() {
            let color = if *ms <= BUDGET_240_HZ_MS {
                palette.success
            } else if *ms <= BUDGET_165_HZ_MS {
                palette.warning
            } else {
                palette.error
            };
            let x = start + narrow_count(index);
            let column = Rect::from_min_max(pos2(x, y_of(*ms)), pos2(x + 1.0, rect.bottom()));
            painter.rect_filled(column, 0, color);
        }
        for (budget, color) in
            [(BUDGET_240_HZ_MS, palette.text_secondary), (BUDGET_165_HZ_MS, palette.warning)]
        {
            painter.hline(rect.x_range(), y_of(budget), Stroke::new(1.0, color));
        }
    }
}

/// Ctrl+Shift+F flips `shown`; true when it did.
fn toggle(ctx: &egui::Context, shown: &mut bool) -> bool {
    let pressed =
        ctx.input_mut(|input| input.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::F));
    if pressed {
        *shown = !*shown;
    }
    pressed
}

#[expect(clippy::cast_precision_loss, reason = "megabytes for display")]
fn megabytes(bytes: usize) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

/// The largest caches and their bytes: "thumbnails 12.0 MB, galleys 1.5 MB".
fn memory_line(holders: &[(&str, usize)]) -> String {
    let shown: Vec<String> = holders
        .iter()
        .take(SHOWN_HOLDERS)
        .map(|(name, bytes)| format!("{name} {}", megabytes(*bytes)))
        .collect();
    if shown.is_empty() { "caches empty".to_owned() } else { shown.join(", ") }
}

fn push<T>(samples: &mut VecDeque<T>, sample: T) {
    if samples.len() == HISTORY {
        samples.pop_front();
    }
    samples.push_back(sample);
}

#[expect(clippy::cast_precision_loss, reason = "a column count within the 240-frame history")]
fn narrow_count(count: usize) -> f32 {
    count as f32
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::time::Duration;

    use bsp_model::time::TimeSpan;

    use super::{FrameStats, HISTORY, Percentiles, memory_line, push};
    use crate::platform::gl::Renderer;

    #[test]
    fn percentiles_pick_nearest_ranks() {
        let samples = (1..=100_u8).map(f32::from);
        let percentiles = Percentiles::of(samples);
        assert_eq!((percentiles.p50, percentiles.p95, percentiles.p99), (51.0, 95.0, 99.0));
        assert_eq!(Percentiles::of([]), Percentiles::default());
    }

    #[test]
    fn keeps_the_last_frames_only() {
        let mut samples = VecDeque::new();
        for value in 0..HISTORY + 10 {
            push(&mut samples, value);
        }
        assert_eq!((samples.len(), samples.front()), (HISTORY, Some(&10)));
    }

    #[test]
    fn the_lines_count_frames_of_the_last_second_and_name_the_caches() {
        let ctx = egui::Context::default();
        // The atlas line reads the fonts, which exist after the first pass.
        let mut first = ctx.run_ui(egui::RawInput::default(), |_| {});
        first.textures_delta.clear();
        let mut stats =
            FrameStats::new(Renderer { api: "OpenGL 4.6".to_owned(), ..Renderer::default() });
        let cpu = Some(Duration::from_millis(3));
        for frame in 0..10_u8 {
            stats.record(f64::from(frame) * 0.2, TimeSpan::from_millis(2), cpu);
        }
        let lines = stats.lines(&ctx, 1.85);
        assert!(lines.first().is_some_and(|line| line.starts_with("  5 fps")), "{lines:?}");
        assert!(lines.iter().any(|line| line.contains("UI build   p50 2.00")), "{lines:?}");
        assert_eq!(
            memory_line(&[("thumbnails", 3 << 20), ("galleys", 1 << 19)]),
            "thumbnails 3.0 MB, galleys 0.5 MB"
        );
    }
}

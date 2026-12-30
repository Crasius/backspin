//! The app in its window: the one place that knows what opens it.

use std::time::Duration;

use ui_base::platform::gl;
use ui_shell::App as _;

use crate::app;

/// Opens the window titled `title` on `parts` and runs it to its close.
pub fn run(parts: app::Parts, title: &str) -> eframe::Result {
    let options = eframe::NativeOptions { viewport: app::viewport(title), ..Default::default() };
    eframe::run_native(
        title,
        options,
        Box::new(|cc| {
            let renderer = cc.gl.as_deref().map(gl::renderer).unwrap_or_default();
            Ok(Box::new(Window(app::start((&cc.egui_ctx, cc), renderer, parts))))
        }),
    )
}

struct Window(app::App);

impl eframe::App for Window {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.0.raw_input_hook(ctx, raw);
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.0.logic(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let cpu = frame.info().cpu_usage.map(Duration::from_secs_f32);
        self.0.ui(ui, &ui_shell::Frame::new(frame, cpu));
    }
}

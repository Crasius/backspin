//! The app in its window: the one place that knows what opens it.

use std::sync::Arc;

use ui_shell::{Ahead, Problem, Setup};

use crate::app;

/// Opens the window titled `title` on `parts` and runs it to its close; `ahead` is the graphics device
/// begun before.
pub fn run(ahead: Ahead, parts: app::Parts, title: &str) -> Result<(), Problem> {
    ui_shell::run(Setup {
        viewport: app::viewport(title),
        clock: Arc::clone(&parts.clock),
        ahead,
        app: Box::new(|ctx, window| Box::new(app::start((ctx, window), parts))),
    })
}

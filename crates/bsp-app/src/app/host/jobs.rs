//! The work of add-ons the user can watch, as one card in the corner where the exports stand
//! ([`crate::app::exports`]), in their card's look: the first job with its bar, the others as lines
//! under it. Its X cancels the first; the rest go on. Nothing stands there without a job, and a
//! finished one just goes: what came of it the add-on says itself.

use std::borrow::Cow;

use backspin_contract::link::{JobState, ToHost};
use bsp_i18n::t;
use egui::{Context, Rect};
use ui_widgets::feedback::job_card::{self, Act, Lines};

use crate::app::App;

/// How many jobs stand under the first; the others wait unseen.
const MOST: usize = 4;

#[derive(Default)]
pub struct Jobs {
    /// The jobs with the names of their add-ons.
    running: Vec<(JobState, String)>,
    cancelled: Option<u64>,
}

/// Every pass: the jobs as they are now, and what the user cancelled.
pub fn follow(app: &mut App) {
    let addons = app.host.places.addons();
    let name_of = |id: &str| {
        let addon = addons.iter().find(|addon| addon.package.id == id);
        addon.map_or_else(|| id.to_owned(), |addon| addon.package.name.clone())
    };
    let jobs = &mut app.exports.addon_jobs;
    jobs.running = app
        .host
        .places
        .jobs()
        .into_iter()
        .map(|job| {
            let name = name_of(&job.addon);
            (job, name)
        })
        .collect();
    if let Some(job) = jobs.cancelled.take() {
        app.host.places.send(ToHost::CancelJob(job));
    }
}

impl Jobs {
    /// Draws the card at the lower right of `free`; its place, or none.
    pub fn show(&mut self, ctx: &Context, free: Rect) -> Option<Rect> {
        let ((first, name), rest) = self.running.split_first()?;
        let parts: Vec<String> = rest.iter().map(|(job, _)| part(job)).collect();
        let lines = Lines {
            mark: None,
            title: Cow::Borrowed(first.title.as_str()),
            chevron: None,
            close: Act::Cancel,
            what: Some((name, "")),
            bar: first.part.map(|part| (part, false)),
            meta: (!first.text.is_empty() || first.part.is_some())
                .then(|| (Cow::Borrowed(first.text.as_str()), Cow::Owned(part(first)))),
            rows: rest
                .iter()
                .zip(&parts)
                .take(MOST)
                .map(|((job, _), part)| (None, job.title.as_str(), part.as_str()))
                .collect(),
            notes: Vec::new(),
            ways: Vec::new(),
        };
        let shown = job_card::show_lines(ctx, t!("addon.jobs"), &lines, free);
        if shown.act == Some(Act::Cancel) {
            self.cancelled = Some(first.id);
            ctx.request_repaint();
        }
        Some(shown.rect)
    }
}

/// How far a job is: "40 %".
fn part(job: &JobState) -> String {
    job.part.map_or_else(String::new, |part| format!("{:.0} %", part.clamp(0.0, 1.0) * 100.0))
}

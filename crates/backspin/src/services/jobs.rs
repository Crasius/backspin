//! Work the user can watch: a line in the app's activity list with its progress.
//!
//! ```ignore
//! let job = jobs::start("Sending to Discord");
//! job.part(0.5);
//! // the job ends when the last `job` is dropped, however the handler ends
//! ```
//!
//! Whatever takes long takes `.progress(..)`: a job, or a `State<f32>` that a view of the add-on
//! shows itself.

use std::rc::Rc;

use backspin_contract::op::Op;

use crate::run::{self, Ask};
use crate::state::State;

/// A job; it goes on until it is dropped.
#[derive(Clone)]
pub struct Job(Rc<Ask<()>>);

/// Starts a line in the activity list. The user can stop it there: the handler that started it then
/// ends where it waits, and what it holds ends with it.
pub fn start(title: impl Into<String>) -> Job {
    let job = run::work_only(Op::Job { title: title.into() });
    run::watch(job.ticket());
    Job(Rc::new(job))
}

impl Job {
    /// How far it is, 0 to 1.
    pub fn part(&self, part: f32) {
        self.say(Some(part), "");
    }

    /// What it does right now.
    pub fn text(&self, text: &str) {
        self.say(None, text);
    }

    pub(crate) fn say(&self, part: Option<f32>, text: &str) {
        let job = self.0.ticket();
        run::order(Op::JobProgress { job, part, text: text.to_owned() });
    }
}

/// Where the parts of long work are shown: `&job`, a `&State<f32>` with 0 to 1 that a view shows, or both,
/// `.progress((&job, &self.part))`.
pub struct Progress(Box<dyn Fn(f32)>);

impl From<&Job> for Progress {
    fn from(job: &Job) -> Self {
        let job = job.clone();
        Self(Box::new(move |part| job.part(part)))
    }
}

impl From<&State<f32>> for Progress {
    fn from(shown: &State<f32>) -> Self {
        let shown = shown.clone();
        Self(Box::new(move |part| shown.set(part)))
    }
}

impl From<(&Job, &State<f32>)> for Progress {
    fn from((job, shown): (&Job, &State<f32>)) -> Self {
        let (job, shown) = (Self::from(job), Self::from(shown));
        Self(Box::new(move |part| {
            job.part(part);
            shown.part(part);
        }))
    }
}

impl Progress {
    pub(crate) fn part(&self, part: f32) {
        (self.0)(part);
    }
}

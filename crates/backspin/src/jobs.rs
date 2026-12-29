//! Work the user can watch: a line in the app's activity list with its progress.
//!
//! ```ignore
//! let job = jobs::start("Sending to Discord");
//! job.part(0.5);
//! // the job ends when the last `job` is dropped, however the handler ends
//! ```

use std::rc::Rc;

use backspin_contract::op::Op;

use crate::run::{self, Ask};

/// A job; it goes on until it is dropped.
#[derive(Clone)]
pub struct Job(Rc<Ask<()>>);

/// Starts a line in the activity list. The user can stop it there: the handler that started it then
/// ends where it waits, and what it holds ends with it.
pub fn start(title: impl Into<String>) -> Job {
    let job = run::work_only(Op::Job { title: title.into() });
    run::watch(job.number());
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
        let job = self.0.number();
        run::order(Op::JobProgress { job, part, text: text.to_owned() });
    }
}

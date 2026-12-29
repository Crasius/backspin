//! What came of it: what the add-on asked for, said and failed at.

use backspin_contract::clip::ClipId;
use backspin_contract::message::{Level, ToAddon};
use backspin_contract::op::{Compose, Fault, FaultKind, HttpRequest, MediaOp, Target};

use super::{Op, TestApp};
use crate::Addon;
use crate::event::Event;
use crate::run::{self};

#[expect(clippy::multiple_inherent_impl, reason = "the app's part for what came of it")]
impl<T: Addon> TestApp<T> {
    /// Everything the add-on asked the app to do.
    pub fn did(&self) -> &[Op] {
        &self.did
    }

    /// The clip the add-on opened last.
    pub fn opened_clip(&self) -> Option<ClipId> {
        self.did.iter().rev().find_map(|op| match op {
            Op::Open(Target::Clip { clip, .. }) => Some(*clip),
            _ => None,
        })
    }

    pub fn requests(&self) -> Vec<&HttpRequest> {
        let requests = self.did.iter().filter_map(|op| match op {
            Op::Http(own) => Some(own),
            _ => None,
        });
        requests.collect()
    }

    /// The videos it had made.
    pub fn videos(&self) -> Vec<&Compose> {
        let videos = self.did.iter().filter_map(|op| match op {
            Op::Media(MediaOp::Compose(own)) => Some(own),
            _ => None,
        });
        videos.collect()
    }

    /// What the user was told went wrong.
    pub fn failed(&self) -> &[String] {
        self.looked_at[0].set(self.failed.len());
        &self.failed
    }

    /// The same errors with everything that led to them, as the log and `backspin dev` say them.
    pub fn details(&self) -> &[String] {
        self.looked_at[0].set(self.failed.len());
        &self.details
    }

    /// The log: warnings of the SDK stand here too.
    pub fn logged(&self) -> &[(Level, String)] {
        self.looked_at[1].set(self.logged.len());
        &self.logged
    }

    /// Whether it holds something open: a job, an offer, a recording, or a request that is still on
    /// its way.
    pub fn holds(&self, fits: impl Fn(&Op) -> bool) -> bool {
        self.open.iter().any(|(_, op)| fits(op))
    }

    /// The user stops the job of this title in the activity list.
    pub fn stops_job(&mut self, title: &str) {
        let is_it = |op: &Op| matches!(op, Op::Job { title: own } if own == title);
        let at = self.open.iter().position(|(_, op)| is_it(op));
        let (ticket, _) = self.open.remove(at.unwrap_or_else(|| panic!("no job `{title}` runs")));
        let text = "The user stopped it".to_owned();
        let result = Err(Fault { kind: FaultKind::Declined, text });
        self.tell(ToAddon::Done { ticket, result });
    }

    /// The events it told others, as `E`.
    pub fn published<E: Event>(&self) -> Vec<E> {
        let _entered = run::enter(&self.runtime);
        let own = self.published.iter().filter(|(topic, _)| topic == E::TOPIC);
        own.filter_map(|(_, data)| E::read(data)).collect()
    }
}

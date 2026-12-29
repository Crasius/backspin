//! How it goes at the place, in the words of the contract (`super`, How it goes).

use backspin_contract::clip::{Time, mins, secs};
use backspin_contract::storage::{
    self as said, Brought, Check, Doing, Failed, StorageState, Upload,
};
use bsp_model::units::ByteSize;

use super::{PlaceDesk, Test, count};
use crate::copies::{Desk as _, Shown};
use crate::uploads::overview::{Left, Run, State};

#[expect(clippy::multiple_inherent_impl, reason = "the desk's part for how it goes")]
impl PlaceDesk {
    /// How it goes, from what the round found.
    pub(super) fn state(&self, shown: &Shown) -> StorageState {
        let overview = &shown.overview;
        let (doing, because) = doing(&overview.state);
        let check = match &self.tested {
            _ if self.test == Test::Running => Check::Running,
            _ if self.is_due() => Check::Due,
            Some(Err(why)) => Check::Failed(why.said()),
            Some(Ok(found)) => Check::Passed {
                can_delete: found.can_delete,
                free: found.free.map(ByteSize::as_bytes),
            },
            None => match self.way.standing().memory.check() {
                Some(check) => Check::Passed { can_delete: check.can_delete, free: None },
                None => Check::None,
            },
        };
        let measured = self.limits.measured.filter(|_| self.is_networked);
        let found = measured.map(|found| said::Found {
            at: Time(found.at.as_unix_millis()),
            upload: u64::from(found.upload.as_bps()),
        });
        let (failed, details) = (overview.failed.as_ref(), overview.details.as_ref());
        StorageState {
            doing,
            because: because.unwrap_or_default(),
            trouble: overview.trouble.clone().unwrap_or_default(),
            is_paused: shown.is_paused,
            has_passed: self.way.standing().memory.check().is_some(),
            check,
            going: overview.going.iter().filter_map(|clip| clip.parse().ok()).collect(),
            waiting: overview.queued.map(count),
            stored: overview.stored.map(count),
            run: overview.run.as_ref().map(upload),
            details: details.map(|own| said::Details {
                done: count(own.done),
                total: count(own.total),
                part: own.share.fraction(),
            }),
            failed: failed.map(|own| Failed {
                clips: count(own.clips),
                details: count(own.details),
                because: own.why.clone(),
            }),
            tries: overview.tries,
            speed: said::Speed { found, ..shown.speed.clone() },
            missing: count(self.looks.missing),
            bringing: self.looks.bringing,
            brought: self.brought(),
        }
    }

    /// What the looks came to, once there is anything to say of them.
    fn brought(&self) -> Option<Brought> {
        let because = self.looks.because.clone();
        let is_said = self.looks.brought.is_some() || !because.is_empty();
        is_said.then(|| Brought { clips: self.looks.brought.unwrap_or_default(), because })
    }
}

/// What the uploads do in the words of the contract, and why.
fn doing(state: &State) -> (Doing, Option<String>) {
    match state {
        State::Looking => (Doing::Looking, None),
        State::UpToDate => (Doing::UpToDate, None),
        State::Partly => (Doing::Partly, None),
        State::Going(held) => (Doing::Uploading, held.clone()),
        State::Details => (Doing::Details, None),
        State::Starting => (Doing::Starting, None),
        State::Testing => (Doing::Testing, None),
        State::NotReady(why) => (Doing::NotReady, Some(why.clone())),
        State::Held(why) => (Doing::Held, Some(why.clone())),
        State::Waiting(why) => (Doing::Waiting, Some(why.clone())),
        State::Paused => (Doing::Paused, None),
        State::Stopped(why) => (Doing::Stopped, Some(why.clone())),
    }
}

fn upload(run: &Run) -> Upload {
    Upload {
        sent: run.sent,
        total: run.total,
        part: run.share.fraction(),
        rate: run.rate.map(|rate| u64::from(rate.as_bps())),
        left: run.left.map(|left| match left {
            Left::UnderAMinute => secs(30),
            Left::Minutes(minutes) => mins(i64::from(minutes)),
            Left::Hours(hours) => mins(i64::from(hours) * 60),
        }),
    }
}

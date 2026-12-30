//! What a clip's move does next, from what its files say now: pure, so every order of steps and
//! every point a crash can leave behind is a line of a test.
//!
//! Nothing here remembers what the move did before. [`Facts`] are read from the disk when the clip's
//! turn comes, so a move that goes on after a crash decides as one that never stopped. What the disk
//! does not tell is in [`Case`]: what Y answered about its copy, which holds only for the moment and
//! is asked again after a crash.
//!
//! X is a storage place. Y is one too, or this PC or a folder ([`Goal`]). The bytes go from where they
//! are, the video on this PC or the copy in X ([`Source`]), right to Y.
//!
//! **To a storage place or a folder**
//!
//! | The clip | Step |
//! |---|---|
//! | not in Y as it is | [`Step::Carry`], from its video here, else from X |
//! | recorded in Y before the move, or the copy in X is to go on a word that is not fresh | [`Step::Prove`] |
//! | proven in Y, the copy in X is to go | [`Step::Delete`] |
//! | in a folder and nowhere else any more | [`Step::Leave`]: it leaves the library |
//! | nothing left | [`Step::Done`] |
//!
//! **To this PC** the video in the library's folder is the goal itself:
//!
//! | The clip | Step |
//! |---|---|
//! | no video here, a copy in X | [`Step::Carry`]; the video stays |
//! | its video here is the one X has a copy of, and that copy is to go | [`Step::Delete`] |
//! | its video here is another one (it was cut since) | [`Step::Differs`]: the copy stays |
//! | its video here, nothing left | [`Step::Done`] |
//!
//! **The clip is never without its video or a checked copy.** Y's copy counts only when it stands
//! for the video ([`Facts::is_in_y`]): checked by its add-on, of the video as it is on this PC or,
//! without one, of the same video as X's. A copy that is only younger may be of the clip before it was
//! cut. That is what the clip's files say, and they may be wrong: Y's
//! folder, bucket or account may be another one now, and an object may be gone. So a copy that is
//! recorded there already is asked for directly before the delete at X, and also when nothing is
//! deleted. One that this very move made was proven then, and that word is fresh. Y says that it is
//! not there: the clip goes there again.

use bsp_model::clip::ClipCopy;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;

use super::super::ClipEntry;

/// One place's copy of a clip, as the sidecar records it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    pub size: ByteSize,
    pub modified: WallTime,
    pub recorded: WallTime,
    /// It is checked and stands for the video.
    pub stands: bool,
}

impl Held {
    pub fn of(copy: &ClipCopy) -> Self {
        Self {
            size: copy.size,
            modified: copy.file_modified,
            recorded: copy.recorded,
            stands: copy.stands_for_video,
        }
    }

    /// The size and time of the video it is a copy of.
    const fn video(&self) -> (ByteSize, WallTime) {
        (self.size, self.modified)
    }
}

/// What a clip's files say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// The size and time of the video on this PC.
    pub here: Option<(ByteSize, WallTime)>,
    pub in_x: Option<Held>,
    pub in_y: Option<Held>,
    /// Whether the copies in X and Y are of the same bytes, where the places said enough to tell.
    pub is_same: Option<bool>,
    /// A place that is neither X nor Y holds a checked copy.
    pub elsewhere: bool,
}

/// What Y is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Goal {
    /// The storage place of another add-on.
    #[default]
    Place,
    ThisPc,
    Folder,
}

/// What the move knows beside the files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Case {
    pub goal: Goal,
    /// The copies in X are to go.
    pub delete: bool,
    /// What Y said of the copy the files name, a moment ago.
    pub said: Said,
}

/// What Y said of its copy ([`Case::said`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Said {
    #[default]
    Nothing,
    /// It has it.
    Has,
    /// It does not have it.
    HasNot,
}

/// Where the bytes come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Here,
    X,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The clip goes to Y, which says then what it has.
    Carry(Source),
    /// Y is asked whether it has the copy the files name.
    Prove,
    /// X's copy goes.
    Delete,
    /// The clip leaves the library: it is only in the folder now.
    Leave,
    Done,
    /// The video here is not the one X has a copy of, so the copy stays.
    Differs,
    /// The clip has neither its video here nor a checked copy in X.
    Nowhere,
}

impl Facts {
    /// The facts of `entry`, its video on this PC when it `is_here`, for a move from the add-on
    /// `x` to the add-on `y`.
    pub fn of(entry: &ClipEntry, is_here: bool, (x, y): (&str, &str)) -> Self {
        let here = is_here.then_some((entry.size, entry.modified));
        let copies = &entry.sidecar.copies;
        let held = |addon: &str| {
            let own = copies.iter().filter(|copy| copy.addon.as_str() == addon);
            // An add-on that had another target before may have left that one's entry: the one of
            // the video as it is comes first.
            own.map(Held::of)
                .max_by_key(|held| (held.stands, Some(held.video()) == here, held.recorded))
        };
        let is_other = |copy: &&ClipCopy| ![x, y].contains(&copy.addon.as_str());
        let elsewhere = copies.iter().filter(is_other).any(|copy| copy.stands_for_video);
        Self { here, in_x: held(x), in_y: held(y), is_same: None, elsewhere }
    }

    /// Whether Y holds the clip as it is now, by the clip's files (module doc).
    pub fn is_in_y(&self) -> bool {
        let Some(y) = self.in_y.filter(|y| y.stands) else { return false };
        match (self.here, self.in_x) {
            (Some(video), _) => y.video() == video,
            (None, Some(x)) => self.is_same.unwrap_or(y.video() == x.video()),
            (None, None) => true,
        }
    }

    /// Whether a move takes the clip: X holds a checked copy. One that is recorded in Y as well
    /// comes along, because only Y can say whether it is still there (module doc).
    pub fn moves(&self) -> bool {
        self.in_x.is_some_and(|x| x.stands)
    }

    pub fn next(&self, case: Case) -> Step {
        let x = self.in_x.filter(|x| x.stands);
        let source = self.here.map(|_| Source::Here).or_else(|| x.map(|_| Source::X));
        let carry = source.map_or(Step::Nowhere, Step::Carry);
        if case.goal == Goal::ThisPc {
            return match (self.here, x) {
                (None, _) => carry,
                (Some(video), Some(x)) if case.delete && x.video() == video => Step::Delete,
                (Some(_), Some(_)) if case.delete => Step::Differs,
                (Some(_), _) => Step::Done,
            };
        }
        if case.said == Said::HasNot || !self.is_in_y() {
            return carry;
        }
        if self.in_x.is_some() {
            return match case.said {
                Said::Has if case.delete => Step::Delete,
                Said::Has => Step::Done,
                _ => Step::Prove,
            };
        }
        // A copy that was to go went, and with it the last of the clip in the library.
        let is_last = self.here.is_none() && !self.elsewhere && case.delete;
        if case.goal == Goal::Folder && is_last { Step::Leave } else { Step::Done }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: ByteSize = ByteSize::from_mib(100);
    const FROM_X: Step = Step::Carry(Source::X);
    const FROM_HERE: Step = Step::Carry(Source::Here);
    const KEEP: Case = Case { goal: Goal::Place, delete: false, said: Said::Nothing };
    const DELETE: Case = Case { delete: true, ..KEEP };

    fn at(millis: i64) -> WallTime {
        WallTime::from_unix_millis(millis)
    }

    /// A checked copy, recorded at `recorded`, of the video written at time 1.
    fn copy(recorded: i64) -> Held {
        Held { size: SIZE, modified: at(1), recorded: at(recorded), stands: true }
    }

    fn only_in_x() -> Facts {
        Facts { in_x: Some(copy(10)), ..Facts::default() }
    }

    fn on_this_pc_too() -> Facts {
        Facts { here: Some((SIZE, at(1))), ..only_in_x() }
    }

    /// The files after `step` went well.
    fn after(facts: Facts, step: Step, goal: Goal) -> Facts {
        match step {
            Step::Carry(_) if goal == Goal::ThisPc => Facts { here: Some((SIZE, at(1))), ..facts },
            Step::Carry(_) => Facts { in_y: Some(copy(20)), ..facts },
            Step::Delete => Facts { in_x: None, ..facts },
            _ => facts,
        }
    }

    /// The steps from `facts` to the end; the clip has its video or a checked copy after each.
    fn steps(mut facts: Facts, mut case: Case) -> Vec<Step> {
        let mut steps = Vec::new();
        loop {
            let step = facts.next(case);
            if matches!(step, Step::Carry(_) | Step::Prove) {
                case.said = Said::Has;
            }
            facts = after(facts, step, case.goal);
            let mut copies = [facts.in_x, facts.in_y].into_iter().flatten();
            let is_safe = facts.here.is_some() || copies.any(|copy| copy.stands);
            assert!(is_safe, "{step:?} left {facts:?}");
            if matches!(step, Step::Done | Step::Differs) {
                return steps;
            }
            steps.push(step);
            if step == Step::Leave {
                return steps;
            }
            assert!(steps.len() < 8, "{steps:?}");
        }
    }

    /// The video on this PC goes up; one that is only in X goes right from there. It never touches
    /// this PC, and the video that was here stays.
    #[test]
    fn a_clip_goes_to_a_place_from_where_its_bytes_are() {
        assert_eq!(steps(only_in_x(), KEEP), [FROM_X]);
        assert_eq!(steps(only_in_x(), DELETE), [FROM_X, Step::Delete]);
        assert_eq!(steps(on_this_pc_too(), KEEP), [FROM_HERE]);
        assert_eq!(steps(on_this_pc_too(), DELETE), [FROM_HERE, Step::Delete]);
        assert_eq!(Facts::default().next(DELETE), Step::Nowhere);
    }

    /// A crash after any step: the move goes on from the files alone and does no step twice but
    /// the question to Y, whose answer does not outlive the program.
    #[test]
    fn a_move_cut_off_after_any_step_goes_on_with_the_next_one() {
        for goal in [Goal::Place, Goal::ThisPc, Goal::Folder] {
            for delete in [false, true] {
                let case = Case { goal, delete, ..KEEP };
                let whole = steps(only_in_x(), case);
                let mut facts = only_in_x();
                for (done, step) in whole.iter().enumerate() {
                    facts = after(facts, *step, goal);
                    let mut rest = whole[done + 1..].to_vec();
                    if goal != Goal::ThisPc && facts.in_x.is_some() {
                        rest.insert(0, Step::Prove);
                    }
                    // The clip that left is gone from the library; the move knows it did.
                    if *step != Step::Leave {
                        assert_eq!(steps(facts, case), rest, "{goal:?}, {delete}, {step:?}");
                    }
                }
            }
        }
    }

    /// Nothing is deleted at X on the word of a copy that is not checked or is of another video, however
    /// young it is; and Y is asked first for a copy that was recorded before.
    #[test]
    fn the_copy_in_x_goes_only_after_the_copy_in_y_is_proven() {
        let here = Some((SIZE, at(1)));
        let unchecked = Held { stands: false, ..copy(20) };
        let other = Held { modified: at(2), ..copy(20) };
        for y in [None, Some(unchecked), Some(other)] {
            let facts = Facts { here, in_y: y, ..only_in_x() };
            assert_eq!(facts.next(DELETE), FROM_HERE, "{y:?}");
        }
        for y in [None, Some(unchecked), Some(other)] {
            let facts = Facts { in_y: y, ..only_in_x() };
            assert_eq!(facts.next(DELETE), FROM_X, "{y:?}");
        }
        let both = Facts { in_y: Some(copy(20)), ..only_in_x() };
        // What the places say of the bytes counts more than the time of a file.
        assert_eq!(Facts { is_same: Some(false), ..both }.next(DELETE), FROM_X);
        let touched = Facts { in_y: Some(other), is_same: Some(true), ..only_in_x() };
        assert_eq!(steps(touched, DELETE), [Step::Prove, Step::Delete]);
        assert_eq!(steps(both, DELETE), [Step::Prove, Step::Delete]);
        assert_eq!(steps(both, KEEP), [Step::Prove], "kept: is it still there?");
        assert_eq!(steps(Facts { here, ..both }, DELETE), [Step::Prove, Step::Delete]);
    }

    /// What the files say of Y is no more than a claim: Y says that the copy is not there, and the
    /// clip goes there again, whatever becomes of the copy in X.
    #[test]
    fn a_copy_that_is_not_there_is_made_again() {
        let both = Facts { in_y: Some(copy(20)), ..only_in_x() };
        for case in [KEEP, DELETE] {
            let absent = Case { said: Said::HasNot, ..case };
            assert_eq!(both.next(absent), FROM_X);
            assert_eq!(Facts { here: Some((SIZE, at(1))), ..both }.next(absent), FROM_HERE);
        }
    }

    /// To this PC: the video comes and stays, a clip that is here counts at once, and the copy goes
    /// only while the video here is the one it is of.
    #[test]
    fn to_this_pc_the_video_stays_and_only_its_own_copy_goes() {
        let keep = Case { goal: Goal::ThisPc, ..KEEP };
        let delete = Case { goal: Goal::ThisPc, ..DELETE };
        assert_eq!(steps(only_in_x(), keep), [FROM_X]);
        assert_eq!(steps(only_in_x(), delete), [FROM_X, Step::Delete]);
        assert_eq!(steps(on_this_pc_too(), keep), []);
        assert_eq!(steps(on_this_pc_too(), delete), [Step::Delete]);
        let cut = Facts { here: Some((ByteSize::from_mib(1), at(9))), ..only_in_x() };
        assert_eq!((cut.next(keep), cut.next(delete)), (Step::Done, Step::Differs));
        assert_eq!(Facts::default().next(delete), Step::Nowhere);
    }

    /// To a folder: the clip leaves the library only where its copies were to go, and while neither
    /// its video nor another place holds it.
    #[test]
    fn a_clip_leaves_the_library_only_when_it_is_in_the_folder_alone() {
        let keep = Case { goal: Goal::Folder, ..KEEP };
        let delete = Case { goal: Goal::Folder, ..DELETE };
        assert_eq!(steps(only_in_x(), keep), [FROM_X]);
        assert_eq!(steps(only_in_x(), delete), [FROM_X, Step::Delete, Step::Leave]);
        assert_eq!(steps(on_this_pc_too(), delete), [FROM_HERE, Step::Delete]);
        let elsewhere = Facts { elsewhere: true, ..only_in_x() };
        assert_eq!(steps(elsewhere, delete), [FROM_X, Step::Delete]);
        let there = Facts { in_y: Some(copy(20)), ..only_in_x() };
        assert_eq!(steps(there, delete), [Step::Prove, Step::Delete, Step::Leave]);
    }
}

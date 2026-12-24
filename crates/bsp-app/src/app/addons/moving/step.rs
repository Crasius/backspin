//! What a clip's move does next, from what its files say now: pure, so every order of steps and
//! every point a crash can leave behind is a line of a test.
//!
//! Nothing here remembers what the move did before. [`Facts`] are read from the disk before every
//! step, so a move that goes on after a crash decides as one that never stopped. What the disk
//! does not tell is in [`Case`]: whether the move fetched the video, which is written down before
//! the fetch (`super::run`), and what Y answered about its copy, which holds only for the moment
//! and is asked again after a crash.
//!
//! | The clip | Step |
//! |---|---|
//! | not in Y as it is, its video here | [`Step::Upload`] |
//! | not in Y as it is, no video here, a copy in X | [`Step::Fetch`] |
//! | recorded in Y before the move, or the copy in X is to go | [`Step::Prove`] |
//! | proven in Y, the copy in X is to go | [`Step::Delete`] |
//! | in Y, its video fetched for the move | [`Step::Remove`] |
//! | in Y, nothing left | [`Step::Done`] |
//!
//! **The clip is never without its video or a checked copy.** Y's copy counts only when it stands
//! for the video ([`Facts::is_in_y`]): checked by its add-on, of the video as it is on this PC or,
//! without one, no older than X's. That is what the clip's files say, and they may be wrong: Y's
//! folder, bucket or account may be another one now, and an object may be gone. So Y is asked for
//! the copy directly before every delete at X, and also for one that was recorded before the move
//! when nothing is deleted. Y says that it is not there: the clip goes up again. The video leaves
//! last, through Y's add-on, which asks its place for the copy at that moment.

use bsp_model::clip::ClipCopy;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;
use bsp_store::library::ClipEntry;

/// One place's copy of a clip, as the sidecar records it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    pub size: ByteSize,
    pub modified: WallTime,
    pub recorded: WallTime,
    /// It is checked and stands for the video.
    pub stands: bool,
}

/// What a clip's files say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    /// The size and time of the video on this PC.
    pub here: Option<(ByteSize, WallTime)>,
    pub in_x: Option<Held>,
    pub in_y: Option<Held>,
    /// The user brought the clip back to this PC by hand: its video stays.
    pub brought_back: bool,
}

/// What the move knows beside the files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts of one step")]
pub struct Case {
    /// The move fetched the video.
    pub fetched: bool,
    /// The copies in X are to go.
    pub delete: bool,
    /// Y answered just now that it has the copy the files name.
    pub proven: bool,
    /// Y answered that it does not have it.
    pub absent: bool,
    /// The move sent the clip to Y in this run of the app, and Y's add-on checked the copy then.
    pub uploaded: bool,
    /// The move gives the clip up (a failure, Stop): a fetched video leaves, nothing else.
    pub gives_up: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    X,
    Y,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// X brings the video, of this size, to this PC.
    Fetch(ByteSize),
    Upload,
    /// Y is asked whether it has the copy the files name.
    Prove,
    Delete,
    /// The fetched video leaves this PC on the word of this place's copy.
    Remove(Place),
    Done,
    /// The clip has neither its video here nor a checked copy in X.
    Nowhere,
}

impl Held {
    /// The size and time of the video it is a copy of.
    fn video(&self) -> (ByteSize, WallTime) {
        (self.size, self.modified)
    }
}

impl Facts {
    /// The facts of `entry`, its video on this PC when it `is_here`, for a move from the add-on
    /// `x` to the add-on `y`.
    pub fn of(entry: &ClipEntry, is_here: bool, (x, y): (&str, &str)) -> Self {
        let here = is_here.then_some((entry.size, entry.modified));
        let held = |addon: &str| {
            let own = entry.sidecar.copies.iter().filter(|copy| copy.addon.as_str() == addon);
            // An add-on that had another target before may have left that one's entry: the one of
            // the video as it is comes first.
            own.map(held_of)
                .max_by_key(|held| (held.stands, Some(held.video()) == here, held.recorded))
        };
        Self { here, in_x: held(x), in_y: held(y), brought_back: entry.sidecar.brought_back }
    }

    /// Whether Y holds the clip as it is now, by the clip's files (module doc).
    pub fn is_in_y(&self) -> bool {
        let Some(y) = self.in_y.filter(|y| y.stands) else { return false };
        match (self.here, self.in_x) {
            (Some(video), _) => y.video() == video,
            (None, Some(x)) => y.video() == x.video() || y.recorded >= x.recorded,
            (None, None) => true,
        }
    }

    /// Whether a move takes the clip: X holds a checked copy. One that is recorded in Y as well
    /// comes along, because only Y can say whether it is still there (module doc).
    pub fn moves(&self) -> bool {
        self.in_x.is_some_and(|x| x.stands)
    }

    pub fn next(&self, case: Case) -> Step {
        let leaves = case.fetched && !self.brought_back;
        if case.gives_up {
            return self.lets_go().filter(|_| leaves).map_or(Step::Done, Step::Remove);
        }
        if case.absent || !self.is_in_y() {
            return match (self.here, self.in_x.filter(|x| x.stands)) {
                (Some(_), _) => Step::Upload,
                (None, Some(x)) => Step::Fetch(x.size),
                (None, None) => Step::Nowhere,
            };
        }
        if self.in_x.is_some() {
            if !case.proven && (case.delete || !case.uploaded) {
                return Step::Prove;
            }
            if case.delete {
                return Step::Delete;
            }
        }
        if self.here.is_some() && leaves { Step::Remove(Place::Y) } else { Step::Done }
    }

    /// The place whose copy lets the video on this PC go, X first; `None` without a video here or
    /// without a copy of it as it is.
    fn lets_go(&self) -> Option<Place> {
        let video = self.here?;
        let stands =
            |held: Option<Held>| held.is_some_and(|held| held.stands && held.video() == video);
        if stands(self.in_x) { Some(Place::X) } else { stands(self.in_y).then_some(Place::Y) }
    }
}

fn held_of(copy: &ClipCopy) -> Held {
    Held {
        size: copy.size,
        modified: copy.file_modified,
        recorded: copy.recorded,
        stands: copy.stands_for_video,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: ByteSize = ByteSize::from_mib(100);

    fn at(millis: i64) -> WallTime {
        WallTime::from_unix_millis(millis)
    }

    /// A checked copy, recorded at `recorded`, of the video written at time 1.
    fn copy(recorded: i64) -> Held {
        Held { size: SIZE, modified: at(1), recorded: at(recorded), stands: true }
    }

    const NOWHERE: Facts = Facts { here: None, in_x: None, in_y: None, brought_back: false };

    fn only_in_x() -> Facts {
        Facts { in_x: Some(copy(10)), ..NOWHERE }
    }

    /// The files after `step` went well.
    fn after(facts: Facts, step: Step) -> Facts {
        match step {
            Step::Fetch(_) => Facts { here: Some((SIZE, at(1))), ..facts },
            Step::Upload => Facts { in_y: Some(copy(20)), ..facts },
            Step::Delete => Facts { in_x: None, ..facts },
            Step::Remove(_) => Facts { here: None, ..facts },
            Step::Prove | Step::Done | Step::Nowhere => facts,
        }
    }

    /// The steps from `facts` to the end; the clip has its video or a checked copy after each.
    fn steps(mut facts: Facts, mut case: Case) -> Vec<Step> {
        let mut steps = Vec::new();
        loop {
            let step = facts.next(case);
            case.fetched |= matches!(step, Step::Fetch(_));
            case.proven |= step == Step::Prove;
            case.uploaded |= step == Step::Upload;
            facts = after(facts, step);
            let mut copies = [facts.in_x, facts.in_y].into_iter().flatten();
            let is_safe = facts.here.is_some() || copies.any(|copy| copy.stands);
            assert!(is_safe, "{step:?} left {facts:?}");
            if step == Step::Done {
                return steps;
            }
            steps.push(step);
            assert!(steps.len() < 8, "{steps:?}");
        }
    }

    #[test]
    fn a_clip_only_in_x_goes_through_this_pc_and_leaves_it_as_it_was() {
        let (fetch, remove) = (Step::Fetch(SIZE), Step::Remove(Place::Y));
        let keep = Case::default();
        assert_eq!(steps(only_in_x(), keep), [fetch, Step::Upload, remove]);
        let delete = Case { delete: true, ..keep };
        let deleting = [fetch, Step::Upload, Step::Prove, Step::Delete, remove];
        assert_eq!(steps(only_in_x(), delete), deleting);
    }

    #[test]
    fn a_video_that_was_on_this_pc_stays() {
        let here = Facts { here: Some((SIZE, at(1))), ..only_in_x() };
        let delete = Case { delete: true, ..Case::default() };
        assert_eq!(steps(here, Case::default()), [Step::Upload]);
        let deleting = [Step::Upload, Step::Prove, Step::Delete];
        assert_eq!(steps(here, delete), deleting);
        // The user brought the clip back while the move held its fetched video.
        let kept = Facts { brought_back: true, ..here };
        assert_eq!(steps(kept, Case { fetched: true, ..delete }), deleting);
    }

    /// A crash after any step: the move goes on from the files alone and does no step twice but
    /// the question to Y, whose answer does not outlive the app.
    #[test]
    fn a_move_cut_off_after_any_step_goes_on_with_the_next_one() {
        for delete in [false, true] {
            let whole = steps(only_in_x(), Case { delete, ..Case::default() });
            let mut facts = only_in_x();
            for (done, step) in whole.iter().enumerate() {
                facts = after(facts, *step);
                // The fetch is written down before it is asked for, so this survives the crash.
                let again = steps(facts, Case { fetched: true, delete, ..Case::default() });
                let mut rest = whole[done + 1..].to_vec();
                let is_kept = !delete && matches!(step, Step::Upload | Step::Remove(_));
                if is_kept || *step == Step::Prove {
                    rest.insert(0, Step::Prove);
                }
                assert_eq!(again, rest, "after {step:?}, delete: {delete}");
            }
        }
    }

    /// Nothing is deleted at X on the word of a copy that is not checked, is of another video or
    /// is older than X's; and Y is asked first, with the video on this PC as without it, for a copy
    /// the move made as for one that was recorded before.
    #[test]
    fn the_copy_in_x_goes_only_after_the_copy_in_y_is_proven() {
        let delete = Case { delete: true, ..Case::default() };
        let here = Some((SIZE, at(1)));
        let unchecked = Held { stands: false, ..copy(20) };
        let other = Held { modified: at(2), ..copy(20) };
        let older = Held { modified: at(0), ..copy(5) };
        for y in [None, Some(unchecked), Some(other)] {
            let facts = Facts { here, in_y: y, ..only_in_x() };
            assert_eq!(facts.next(delete), Step::Upload, "{y:?}");
        }
        for y in [None, Some(unchecked), Some(older)] {
            let facts = Facts { in_y: y, ..only_in_x() };
            assert_eq!(facts.next(delete), Step::Fetch(SIZE), "{y:?}");
        }
        let both = Facts { in_y: Some(copy(20)), ..only_in_x() };
        assert_eq!(steps(both, delete), [Step::Prove, Step::Delete]);
        assert_eq!(steps(both, Case::default()), [Step::Prove], "kept: is it still there?");
        let on_the_pc = Facts { here, ..both };
        assert_eq!(steps(on_the_pc, delete), [Step::Prove, Step::Delete]);
        let uploaded = Case { uploaded: true, ..delete };
        assert_eq!(on_the_pc.next(uploaded), Step::Prove, "however short ago it went up");
    }

    /// What the files say of Y is no more than a claim: Y says that the copy is not there, and the
    /// clip goes up again, whatever becomes of the copy in X.
    #[test]
    fn a_copy_that_is_not_there_is_made_again() {
        let both = Facts { in_y: Some(copy(20)), ..only_in_x() };
        let on_the_pc = Facts { here: Some((SIZE, at(1))), ..both };
        for delete in [false, true] {
            let absent = Case { absent: true, delete, ..Case::default() };
            assert_eq!(both.next(absent), Step::Fetch(SIZE), "delete: {delete}");
            assert_eq!(on_the_pc.next(absent), Step::Upload, "delete: {delete}");
        }
    }

    #[test]
    fn a_clip_given_up_loses_only_its_fetched_video_and_never_its_last_copy() {
        let up = Case { gives_up: true, delete: true, ..Case::default() };
        let fetched = Case { fetched: true, ..up };
        let here = Facts { here: Some((SIZE, at(1))), ..only_in_x() };
        assert_eq!(here.next(up), Step::Done, "the user's own video stays");
        assert_eq!(here.next(fetched), Step::Remove(Place::X));
        let moved = Facts { in_x: None, in_y: Some(copy(20)), ..here };
        assert_eq!(moved.next(fetched), Step::Remove(Place::Y));
        let cut = Facts { here: Some((ByteSize::from_mib(1), at(9))), ..here };
        assert_eq!(cut.next(fetched), Step::Done, "no copy is of the video as it is");
        assert_eq!(only_in_x().next(fetched), Step::Done);
        assert_eq!(NOWHERE.next(Case::default()), Step::Nowhere);
    }

    #[test]
    fn a_move_takes_what_x_holds_also_when_y_is_recorded_to_hold_it() {
        let both = Facts { in_y: Some(copy(20)), ..only_in_x() };
        assert!(only_in_x().moves() && both.moves());
        let unchecked = Facts { in_x: Some(Held { stands: false, ..copy(10) }), ..NOWHERE };
        assert!(!unchecked.moves() && !NOWHERE.moves());
    }
}

//! Every order of the steps of a clip, every point a crash can leave behind, and the two videos of one
//! clip that must not take each other's place.

use super::*;

const SIZE: ByteSize = ByteSize::from_mib(100);
const CUT: ByteSize = ByteSize::from_mib(7);
const FROM_X: Step = Step::Carry(Source::X);
const FROM_HERE: Step = Step::Carry(Source::Here);
const KEEP: Case = Case { goal: Goal::Place, delete: false, said: Said::Nothing };
const DELETE: Case = Case { delete: true, ..KEEP };
const GOALS: [Goal; 3] = [Goal::Place, Goal::ThisPc, Goal::Folder];

/// A checked copy of the whole video.
const COPY: Option<Held> = Some(Held { size: SIZE, stands: true });
const ONLY_IN_X: Facts =
    Facts { here: None, in_x: COPY, in_y: None, is_ours: false, elsewhere: false };
const HERE_TOO: Facts = Facts { here: Some(SIZE), ..ONLY_IN_X };

/// The files after `step` went well.
fn after(facts: Facts, step: Step, goal: Goal) -> Facts {
    match step {
        Step::Carry(_) if goal == Goal::ThisPc => Facts { here: Some(SIZE), ..facts },
        Step::Carry(_) => Facts { in_y: COPY, is_ours: goal == Goal::Place, ..facts },
        Step::Delete => Facts { in_x: None, ..facts },
        _ => facts,
    }
}

/// The steps from `facts` to the end where a comparison comes to `compared`. The clip has its video or a
/// checked copy after each, and X's goes only behind a copy that counts.
fn steps(mut facts: Facts, mut case: Case, compared: Said) -> Vec<Step> {
    let mut steps = Vec::new();
    loop {
        let step = facts.next(case);
        match step {
            Step::Compare => case.said = compared,
            // What came to this PC or into a folder was proven as it came.
            Step::Carry(_) if case.goal != Goal::Place => case.said = Said::Same,
            Step::Carry(_) => case.said = Said::Nothing,
            Step::Delete => {
                let counts = if case.goal == Goal::Place {
                    facts.is_ours && facts.in_y == COPY
                } else {
                    case.said == Said::Same
                };
                assert!(counts, "X's copy went behind {facts:?}, {case:?}");
            }
            _ => {}
        }
        facts = after(facts, step, case.goal);
        let mut copies = [facts.in_x, facts.in_y].into_iter().flatten();
        let is_safe = facts.here.is_some() || copies.any(|copy| copy.stands);
        assert!(is_safe, "{step:?} left {facts:?}");
        if matches!(step, Step::Done | Step::Differs | Step::Nowhere) {
            if step != Step::Done {
                steps.push(step);
            }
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
    let steps = |facts, case| steps(facts, case, Said::Nothing);
    assert_eq!(steps(ONLY_IN_X, KEEP), [FROM_X]);
    assert_eq!(steps(ONLY_IN_X, DELETE), [FROM_X, Step::Delete]);
    assert_eq!(steps(HERE_TOO, KEEP), [FROM_HERE]);
    assert_eq!(steps(HERE_TOO, DELETE), [FROM_HERE, Step::Delete]);
    assert_eq!(Facts::default().next(DELETE), Step::Nowhere);
}

/// A crash after any step: the move goes on from the files alone. To a place it does no step twice; what
/// is on this PC or in a folder is read once more.
#[test]
fn a_move_cut_off_after_any_step_goes_on_with_the_next_one() {
    for goal in GOALS {
        for delete in [false, true] {
            let case = Case { goal, delete, ..KEEP };
            let whole = steps(ONLY_IN_X, case, Said::Same);
            let mut facts = ONLY_IN_X;
            for (done, step) in whole.iter().enumerate() {
                facts = after(facts, *step, goal);
                let mut rest = whole[done + 1..].to_vec();
                let is_compared = goal == Goal::Folder || goal == Goal::ThisPc && delete;
                if is_compared && facts.in_x.is_some() {
                    rest.insert(0, Step::Compare);
                }
                // The clip that left is gone from the library; the move knows it did.
                if *step != Step::Leave {
                    let what = format!("{goal:?}, {delete}, {step:?}");
                    assert_eq!(steps(facts, case, Said::Same), rest, "{what}");
                }
            }
        }
    }
}

/// Regression: the cut is in one place and the whole video in the other. A mere copy put the whole one in
/// the place of the cut, and a move deleted one of the two. No race was needed.
#[test]
fn two_videos_of_a_clip_both_stay_whichever_way_it_goes() {
    let cut = Some(Held { size: CUT, stands: true });
    for (x, y) in [(COPY, cut), (cut, COPY)] {
        for case in [KEEP, DELETE] {
            let facts = Facts { in_x: x, in_y: y, ..ONLY_IN_X };
            assert_eq!(steps(facts, case, Said::Other), [Step::Compare, Step::Differs]);
        }
    }
    // The same length says nothing: the bytes were compared.
    let both = Facts { in_y: COPY, ..ONLY_IN_X };
    assert_eq!(steps(both, DELETE, Said::Other), [Step::Compare, Step::Differs]);
}

/// Regression: the video here was cut, and X still has the whole one. It went up from here and X's was
/// deleted.
#[test]
fn a_video_here_that_is_not_the_one_in_x_moves_nothing() {
    for goal in [Goal::Place, Goal::Folder] {
        for case in [Case { goal, ..KEEP }, Case { goal, ..DELETE }] {
            let cut = Facts { here: Some(CUT), ..ONLY_IN_X };
            assert_eq!(cut.next(case), Step::Differs);
            let both = Facts { in_y: Some(Held { size: CUT, stands: true }), ..cut };
            assert_eq!(both.next(case), Step::Differs);
        }
    }
}

/// Regression: a copy that was in Y before let X's go, and another PC could be taking that very one away.
/// Now a move that deletes makes its own, and a mere copy has nothing left to do.
#[test]
fn a_copy_from_before_lets_nothing_go() {
    let both = Facts { in_y: COPY, ..ONLY_IN_X };
    assert_eq!(steps(both, KEEP, Said::Same), [Step::Compare]);
    assert_eq!(steps(both, DELETE, Said::Same), [Step::Compare, FROM_X, Step::Delete]);
    let here_too = Facts { here: Some(SIZE), ..both };
    assert_eq!(steps(here_too, DELETE, Said::Same), [Step::Compare, FROM_HERE, Step::Delete]);
    // One that is ours and was found not to be whole is none.
    let unchecked = Facts { in_y: Some(Held { size: SIZE, stands: false }), is_ours: true, ..both };
    assert_eq!(steps(unchecked, DELETE, Said::Same), [Step::Compare, FROM_X, Step::Delete]);
    assert_eq!(steps(unchecked, KEEP, Said::Same), [Step::Compare, FROM_X]);
}

/// What the files say of Y is no more than a claim: Y does not have the copy, and the clip goes there
/// again, whatever becomes of the copy in X.
#[test]
fn a_copy_that_is_not_there_is_made_again() {
    let both = Facts { in_y: COPY, ..ONLY_IN_X };
    assert_eq!(steps(both, KEEP, Said::Gone), [Step::Compare, FROM_X]);
    assert_eq!(steps(both, DELETE, Said::Gone), [Step::Compare, FROM_X, Step::Delete]);
}

/// To this PC: the video comes and stays, a clip that is here counts at once, and the copy goes
/// only while the video here is the one it is of.
#[test]
fn to_this_pc_the_video_stays_and_only_its_own_copy_goes() {
    let keep = Case { goal: Goal::ThisPc, ..KEEP };
    let delete = Case { goal: Goal::ThisPc, ..DELETE };
    assert_eq!(steps(ONLY_IN_X, keep, Said::Nothing), [FROM_X]);
    assert_eq!(steps(ONLY_IN_X, delete, Said::Nothing), [FROM_X, Step::Delete]);
    assert_eq!(steps(HERE_TOO, keep, Said::Nothing), []);
    assert_eq!(steps(HERE_TOO, delete, Said::Same), [Step::Compare, Step::Delete]);
    // Regression: the same length and time were enough.
    assert_eq!(steps(HERE_TOO, delete, Said::Other), [Step::Compare, Step::Differs]);
    let cut = Facts { here: Some(CUT), ..ONLY_IN_X };
    assert_eq!((cut.next(keep), cut.next(delete)), (Step::Done, Step::Differs));
    assert_eq!(Facts::default().next(delete), Step::Nowhere);
}

/// To a folder: the clip leaves the library only where its copies were to go, and while neither
/// its video nor another place holds it. Another video of the clip there stays, and the clip goes beside it.
#[test]
fn a_clip_leaves_the_library_only_when_it_is_in_the_folder_alone() {
    let keep = Case { goal: Goal::Folder, ..KEEP };
    let delete = Case { goal: Goal::Folder, ..DELETE };
    let on_its_way = |facts, case| steps(facts, case, Said::Same);
    assert_eq!(on_its_way(ONLY_IN_X, keep), [FROM_X]);
    assert_eq!(on_its_way(ONLY_IN_X, delete), [FROM_X, Step::Delete, Step::Leave]);
    assert_eq!(on_its_way(HERE_TOO, delete), [FROM_HERE, Step::Delete]);
    let elsewhere = Facts { elsewhere: true, ..ONLY_IN_X };
    assert_eq!(on_its_way(elsewhere, delete), [FROM_X, Step::Delete]);
    let there = Facts { in_y: COPY, ..ONLY_IN_X };
    assert_eq!(on_its_way(there, delete), [Step::Compare, Step::Delete, Step::Leave]);
    let beside = [Step::Compare, FROM_X, Step::Delete, Step::Leave];
    assert_eq!(steps(there, delete, Said::Other), beside);
}

/// X's copy went without the move: what is on this PC goes to Y all the same, and nothing else happens.
#[test]
fn a_clip_whose_copy_in_x_is_gone_still_goes_from_this_pc() {
    let here = Facts { in_x: None, ..HERE_TOO };
    assert_eq!(steps(here, DELETE, Said::Nothing), [FROM_HERE]);
    let there = Facts { in_y: COPY, here: None, ..here };
    assert_eq!(steps(there, DELETE, Said::Nothing), []);
}

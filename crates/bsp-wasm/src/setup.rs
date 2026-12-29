//! What a module adds to Backspin, asked while its package is made ([`crate::Engine::setup_of`]).
//!
//! What it says is written into the package and holds for everybody, so it may not hang on the
//! time, the clips or anything else of one PC. It is asked twice, on two PCs that have nothing in
//! common, and refused when it does not say the same.

use backspin_contract::clip::{Clip, ClipId, Time};
use backspin_contract::message::{FromAddon, GameRun, Level, RunId, ToAddon};
use backspin_contract::op::{Answer, Question};
use backspin_contract::package::Setup;

use crate::{Code, Engine, Instance, Limits, Unusable};

type Result<T> = std::result::Result<T, String>;

/// A PC in use: another day, another time zone, a game that runs, a clip, every secret set.
fn in_use(question: Question) -> Answer {
    let clip = |id| Clip { id, game: "cs2".to_owned(), title: "Ace".to_owned(), ..Clip::default() };
    match question {
        Question::Now => Answer::Now(Time(1_790_000_000_000)),
        Question::Offset(_) => Answer::Offset(120),
        Question::Clip(id) => Answer::Clip(Some(Box::new(clip(id)))),
        Question::Clips(_) => Answer::Clips(vec![clip(ClipId(1))]),
        Question::HasSecret(_) => Answer::HasSecret(true),
        Question::Running => {
            let (id, game, game_name) = (RunId(1), "cs2".to_owned(), "Counter-Strike 2".to_owned());
            Answer::Running(vec![GameRun { id, game, game_name, ..GameRun::default() }])
        }
        other => other.unanswered(),
    }
}

pub(crate) fn ask(engine: &Engine, code: &Code) -> std::result::Result<Setup, Unusable> {
    asked_twice(engine, code).map_err(Unusable)
}

fn asked_twice(engine: &Engine, code: &Code) -> Result<Setup> {
    let setup = said(engine, code, |question| question.unanswered())?;
    let elsewhere = said(engine, code, in_use)?;
    if setup != elsewhere {
        return Err(format!(
            "`setup` says something else on another PC. It is asked once, when the package is made, \
             so it may not look at the time, the clips or a saved value.\n{}",
            first_difference(&setup, &elsewhere)
        ));
    }
    let problems = setup.problems();
    if problems.is_empty() { Ok(setup) } else { Err(problems.join("\n       ")) }
}

fn said(engine: &Engine, code: &Code, pc: fn(Question) -> Answer) -> Result<Setup> {
    let made = Instance::new(engine, code, Limits::default(), pc);
    let mut addon = made.map_err(|error| format!("it does not start: {error}"))?;
    let answers =
        addon.handle(&ToAddon::Setup).map_err(|trap| format!("`setup` stopped: {trap}"))?;
    let mut setup = None;
    for answer in answers {
        match answer {
            FromAddon::Setup(own) => setup = Some(*own),
            FromAddon::Log { level: Level::Error, text } => return Err(format!("`setup`: {text}")),
            _ => {}
        }
    }
    setup.ok_or_else(|| {
        "it does not say what it adds; is `backspin::export!(..)` at the end of lib.rs?".to_owned()
    })
}

fn first_difference(one: &Setup, other: &Setup) -> String {
    let lines = |setup| format!("{setup:#?}");
    let (one, other) = (lines(one), lines(other));
    let mut pairs = one.lines().zip(other.lines());
    let (one, other) = pairs.find(|(one, other)| one != other).unwrap_or(("less", "more"));
    format!("       here:      {}\n       elsewhere: {}", one.trim(), other.trim())
}

#[cfg(test)]
mod tests {
    use backspin_contract::place::{Contribution, Place};

    use super::*;

    #[test]
    fn a_difference_is_shown_with_the_line_it_is_in() {
        let of = |title: &str| Setup {
            contributions: vec![Contribution::new("page".to_owned(), Place::Page, title)],
            ..Setup::default()
        };
        let said = first_difference(&of("Monday"), &of("Tuesday"));
        assert!(said.contains(r#"here:      title: "Monday""#), "{said}");
        assert!(said.contains(r#"elsewhere: title: "Tuesday""#), "{said}");
    }
}

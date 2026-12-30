//! What a module adds to Backspin, asked while its package is made ([`crate::Engine::setup_of`]).
//!
//! What it says is written into the package and holds for everybody, so it may not hang on the
//! time, the clips or anything else of one PC. It is asked twice, on two PCs that have nothing in
//! common, and refused when it does not say the same.
//!
//! Then every place is shown once ([`crate::Engine::try_out`]), so a view that stops, or that
//! writes where it may only read, is found before anybody has the package.

use backspin_contract::CONTRACT;
use backspin_contract::area::{self, Gives};
use backspin_contract::clip::{Clip, ClipId, Span, Time};
use backspin_contract::message::{FromAddon, GameRun, Level, RunId, ToAddon, ViewId};
use backspin_contract::op::{Answer, Question, Words};
use backspin_contract::package::Setup;
use backspin_contract::place::{Contribution, Does, Place, Subject, Wall, WallFilter};

use crate::{Code, Engine, Instance, Limits, Unusable};

type Result<T> = std::result::Result<T, String>;

/// What is played where an add-on is for every game.
const GAME: &str = "cs2";

fn clip(id: ClipId, game: &str) -> Clip {
    let length = Span(30_000);
    Clip { id, game: game.to_owned(), title: "Ace".to_owned(), length, ..Clip::default() }
}

/// A PC in use: another day, another time zone, a game that runs, a clip, every secret set.
fn in_use(question: Question) -> Answer {
    match question {
        Question::Now => Answer::Now(Time(1_790_000_000_000)),
        Question::Offset(_) => Answer::Offset(120),
        Question::Clip(id) => Answer::Clip(Some(Box::new(clip(id, GAME)))),
        Question::Clips(_) => Answer::Clips(vec![clip(ClipId(1), GAME)]),
        Question::HasSecret(_) => Answer::HasSecret(true),
        Question::Running => {
            let (id, game, game_name) = (RunId(1), GAME.to_owned(), "Counter-Strike 2".to_owned());
            Answer::Running(vec![GameRun { id, game, game_name, ..GameRun::default() }])
        }
        other => other.unanswered(),
    }
}

pub(crate) fn ask(engine: &Engine, code: &Code) -> std::result::Result<Setup, Unusable> {
    asked_twice(engine, code).map_err(Unusable)
}

/// What it says to a user who reads the language of `words`.
pub(crate) fn ask_in(
    engine: &Engine,
    code: &Code,
    words: &Words,
) -> std::result::Result<Setup, Unusable> {
    let words = Box::new(words.clone());
    let pc = move |question| match question {
        Question::Words => Answer::Words(Some(words.clone())),
        other => other.unanswered(),
    };
    said(engine, code, pc).map_err(Unusable)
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

fn said(
    engine: &Engine,
    code: &Code,
    pc: impl Fn(Question) -> Answer + Send + 'static,
) -> Result<Setup> {
    let made = Instance::new(engine, code, Limits::default(), pc);
    let mut addon = made.map_err(|error| format!("it does not start: {error}"))?;
    let answers =
        addon.handle(&ToAddon::Setup).map_err(|trap| format!("`setup` stopped: {trap}"))?;
    let mut setup = None;
    for answer in answers {
        match answer {
            FromAddon::Setup { contract, .. } if contract != CONTRACT => {
                return Err(format!(
                    "it is built with generation {contract} of the contract, and this tool makes \
                     packages of generation {CONTRACT}. Take the crate `backspin` and the tool \
                     `backspin` of the same version."
                ));
            }
            FromAddon::Setup { setup: own, .. } => setup = Some(*own),
            FromAddon::Log { level: Level::Error, text } => return Err(format!("`setup`: {text}")),
            _ => {}
        }
    }
    setup.ok_or_else(|| {
        "it does not say what it adds; is `backspin::export!(..)` at the end of lib.rs?".to_owned()
    })
}

pub(crate) fn try_places(
    engine: &Engine,
    code: &Code,
    setup: &Setup,
) -> std::result::Result<(), Unusable> {
    let mut addon = Instance::new(engine, code, Limits::default(), in_use)?;
    for (own, view) in setup.contributions.iter().zip(1..) {
        let Some(subject) = subject_for(own) else { continue };
        let show = ToAddon::Show { view: ViewId(view), contribution: own.id.clone(), subject };
        // What the SDK says of a view that does more than read begins with its method.
        let refused = |text: String| {
            Unusable(if text.starts_with('`') { text } else { format!("`{}`: {text}", own.id) })
        };
        let answers = addon.handle(&show).map_err(|trap| refused(format!("it stopped: {trap}")))?;
        for answer in answers {
            if let FromAddon::Log { level: Level::Error, text } = answer {
                return Err(refused(text));
            }
        }
    }
    Ok(())
}

/// What an area of the app is about when it is tried; nothing for a region of another add-on.
fn subject_of_area(name: &str, one: Clip) -> Option<Subject> {
    Some(match area::named(name)?.gives {
        Gives::Nothing => Subject::None,
        Gives::Game => Subject::Game(one.game),
        Gives::Clip => Subject::Clip(Box::new(one)),
        Gives::Clips => Subject::Clips(vec![one]),
        Gives::Wall => {
            let filter = WallFilter { game: Some(one.game), ..WallFilter::default() };
            Subject::Wall(Wall { id: 0, filter, count: 1, all: 1 })
        }
    })
}

/// What a place is about when it is tried; nothing for one that only runs, or whose subject only
/// another add-on knows.
fn subject_for(own: &Contribution) -> Option<Subject> {
    if own.does == Does::Runs {
        return None;
    }
    let game = own.game.clone().unwrap_or_else(|| GAME.to_owned());
    let one = clip(ClipId(1), &game);
    Some(match own.place {
        Place::Page
        | Place::Status
        | Place::FirstStart
        | Place::Rail
        | Place::Settings
        | Place::Quick
        | Place::Storage => Subject::None,
        Place::WallHead | Place::GameSettings => Subject::Game(game),
        Place::Wall => Subject::Library { game, clips: vec![one] },
        Place::Card | Place::ClipMenu | Place::GroupMenu => Subject::Clips(vec![one]),
        Place::Details
        | Place::PlayerPanel
        | Place::PlayerDetails
        | Place::Moments
        | Place::Lane => Subject::Clip(Box::new(one)),
        Place::Overlay => {
            let layer = own.layer.clone().unwrap_or_default();
            // The app shows a film by itself.
            if layer.film.is_some() {
                return None;
            }
            let drawn = Box::new(layer.at_first(1080.0));
            let clip = Box::new(one);
            Subject::Frames { clip, from: Span(0), step_us: 16_667, count: 2, drawn }
        }
        Place::Region(ref name) => return subject_of_area(name, one),
        Place::Sheet
        | Place::Command
        | Place::ShownHead
        | Place::WallTool
        | Place::Tray
        | Place::Point(_) => return None,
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

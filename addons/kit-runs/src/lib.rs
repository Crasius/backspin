//! Games with scored runs, the aim trainers: every clip knows the run it shows, as a type.
//!
//! ```ignore
//! let run = clip.fact_from::<Run>("kovaaks")?;
//! ```
//!
//! - **One run per clip.** A clip that shows parts of several runs, a long recording, carries the
//!   one it shows the longest part of.
//! - **Whichever comes first.** The game writes a run's file as the run ends, and the clip is
//!   saved some seconds later or was saved in the middle of the run. The run is written on the
//!   clips that are there, and on each clip that is saved after it.
//! - **Earlier runs.** To know whether a run is a highscore the recorder also reads the older
//!   files of its scenario. They are asked about after the run itself, and a run that ended before
//!   the newest one is no news.

use std::cell::RefCell;
use std::collections::VecDeque;

use backspin::prelude::*;
use bsp_integration::Game;

/// The longest recording that is looked at for a run in it.
const LONGEST: Span = mins(6 * 60);
/// The runs of a recording of this length, at a minute each.
const KEPT: usize = 6 * 60;

/// The run a clip shows. Any add-on reads it with `clip.fact_from::<Run>("kovaaks")`.
#[fact("run")]
#[derive(Default)]
pub struct Run {
    /// What the game ranks the run within, in the game's own words: two scores compare only when
    /// their series are equal.
    pub series: String,
    /// What the user reads: `VT FlyTS Advanced S5`.
    pub scenario: String,
    /// As the game wrote it, not rounded; higher is better.
    pub score: f64,
}

/// A finished run and when it was played.
struct Played {
    run: Run,
    began: Time,
    ended: Time,
}

impl Played {
    /// How much of the run `clip` shows.
    fn shown_in(&self, clip: &Clip) -> Span {
        clip.ends().min(self.ended) - clip.created.max(self.began)
    }
}

/// The last runs, the newest at the end; gone with the add-on.
#[derive(Default)]
struct Runs(RefCell<VecDeque<Played>>);

/// Brings `game` as `kit_game::install` does, and writes its runs on its clips.
pub fn install<T: Addon>(app: &mut Setup<T>, game: &'static Game) {
    app.may(Permission::Game, "to write the run and its score on the clips you save");
    app.on(move |_: &T, ClipSaved(clip): ClipSaved| {
        if clip.game == game.id {
            inject::<Runs>().settle([clip]);
        }
    });
    kit_game::install(app, game).seen(|_, seen| {
        let Some(run) = seen.run else { return };
        let ended = run.ended.map_or(seen.at, |ended| seen.at.min(Time(ended.as_unix_millis())));
        let scenario = run.facets.first().map_or(&run.series, |facet| &facet.value);
        let played = Played {
            run: Run { series: run.series.clone(), scenario: scenario.clone(), score: run.score },
            began: ended - Span(run.length.as_millis()),
            ended,
        };
        let runs = inject::<Runs>();
        if runs.keep(played) {
            let clips = clips::find().game(&seen.game.id);
            runs.settle(clips.since(ended - LONGEST).until(ended).all());
        }
    });
}

impl Runs {
    /// Whether `played` is news (crate doc, Earlier runs).
    fn keep(&self, played: Played) -> bool {
        let mut runs = self.0.borrow_mut();
        let is_news = runs.back().is_none_or(|last| last.ended < played.ended);
        if is_news {
            if runs.len() == KEPT {
                runs.pop_front();
            }
            runs.push_back(played);
        }
        is_news
    }

    /// Writes on each of `clips` the run it shows the longest part of.
    fn settle(&self, clips: impl IntoIterator<Item = Clip>) {
        let runs = self.0.borrow();
        let shown = |clip: &Clip| {
            let parts = runs.iter().map(|played| (played.shown_in(clip), &played.run));
            let most = parts.filter(|(part, _)| *part > Span(0)).max_by_key(|(part, _)| *part);
            most.map(|(_, run)| run.clone()).filter(|run| clip.fact::<Run>().as_ref() != Some(run))
        };
        let changed = clips.into_iter().filter_map(|clip| Some((clip.id, shown(&clip)?)));
        clips::set_facts(changed.collect::<Vec<_>>());
    }
}

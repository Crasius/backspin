//! What the user's PCs tell each other of their moves (`bsp_cloud::target::word`): one small file for each move, at the
//! place its clips leave and at the one they go to. It is a courtesy, so that two moves do not do the same
//! work or run past each other. No clip's safety rests on it (`super::way`, The rule).
//!
//! - **What a file says** its name does: which move it is, and whether that one waits. When it was last alive
//!   is when it was written, by the place's own clock. It is written again every [`EVERY`], and one that is
//!   older than [`LEFT_BEHIND`] was left behind and goes.
//! - **Who goes.** A move that is about to begin waits while a living one is there. Of two that began in
//!   the same moment, and see each other at the next look, the one with the smaller id goes on: that is the
//!   one that was ordered first, as far as the clocks of the PCs agree. The one that waits writes a word for
//!   each look alone, to know the time there, and looks again every [`EVERY`].
//! - **A place that does not take or show such a file stops nothing.** Backspin Cloud gets none: its files
//!   count for the user's storage and have to belong to a clip.

use std::sync::Arc;

use bsp_cloud::target::word::{self, Word};
use bsp_cloud::target::{Problem, Recorded, RemoteRef, Target, TargetError};
use bsp_i18n::{Kept, kept};
use bsp_model::time::TimeSpan;

use super::ends::End;

/// How often a move says that it lives, and one that waits looks (our own).
pub(super) const EVERY: TimeSpan = TimeSpan::from_secs(60);
/// The age of a word nobody writes any more (our own).
const LEFT_BEHIND: TimeSpan = TimeSpan::from_secs(10 * 60);

const NAME: &str = "backspin-move-";
const GOES: &str = ".json";
const WAITS: &str = "-waits.json";

/// The words of the move `id` at its places (module doc).
pub(super) struct Words {
    id: String,
    /// How often it wrote one, so that no two have the same bytes.
    count: u32,
    places: Vec<Place>,
}

struct Place {
    name: String,
    target: Arc<dyn Target>,
    /// The word there, and whether it says that the move goes.
    own: Option<(Recorded, bool)>,
}

impl Words {
    pub(super) fn new<'a>(id: &str, ends: impl IntoIterator<Item = &'a Arc<dyn End>>) -> Self {
        let place =
            |end: &Arc<dyn End>| Some(Place { name: end.name(), target: end.words()?, own: None });
        Self { id: id.to_owned(), count: 0, places: ends.into_iter().filter_map(place).collect() }
    }

    /// Ends what is asked of the places right now.
    pub(super) fn hangs_up(&self) -> impl FnOnce() + Send + 'static {
        let all: Vec<_> = self.places.iter().map(|own| Arc::clone(&own.target)).collect();
        move || all.iter().for_each(|own| own.hang_up())
    }

    /// Looks at each place for others and says there that this move is on: that it goes, once nobody goes
    /// before it. Why it has to wait.
    pub(super) fn look(&mut self) -> Option<Kept> {
        let is_on = self.places.iter().any(|own| matches!(own.own, Some((_, true))));
        if !is_on && let Some(why) = self.look_as(false) {
            return Some(why);
        }
        self.look_as(true)
    }

    fn look_as(&mut self, goes: bool) -> Option<Kept> {
        for place in &mut self.places {
            self.count += 1;
            match place.look((&self.id, self.count), goes) {
                Ok(true) => {
                    let name = place.name.clone();
                    self.take_back();
                    return Some(kept!("carry.another_pc", name));
                }
                Ok(false) => {}
                Err(error) => tracing::debug!("No word at {}: {error}", place.name),
            }
        }
        None
    }

    /// The move is over, or waits: nobody has to mind it.
    pub(super) fn take_back(&mut self) {
        self.places.iter_mut().for_each(Place::take_back);
    }
}

impl Place {
    /// Writes a word there and reads the others'; whether one of them goes first.
    fn look(&mut self, (id, count): (&str, u32), goes: bool) -> Result<bool, TargetError> {
        if self.own.as_ref().is_some_and(|(_, was)| *was != goes) {
            self.take_back();
        }
        let name = format!("{NAME}{id}{}", if goes { GOES } else { WAITS });
        let text = format!(r#"{{"move":"{id}","word":{count}}}"#);
        let before = self.own.take().map(|(own, _)| own);
        let target = self.target.as_ref();
        let own = word::write(target, (&name, &text), before.as_ref()).or_else(|error| {
            if !error.is(Problem::Taken) {
                return Err(error);
            }
            // The program of this very move ended without taking it back.
            target.words(&name)?.iter().for_each(|own| clear(target, own));
            word::write(target, (&name, &text), None)
        })?;
        self.own = Some((own, goes));
        let words = target.words(NAME)?;
        // Without the time there nobody can tell who lives.
        let Some(now) = words.iter().find(|own| own.name == name).map(|own| own.written) else {
            return Ok(false);
        };
        let mut is_first = true;
        for other in &words {
            let their = other.name.strip_prefix(NAME).and_then(|own| own.strip_suffix(GOES));
            let Some(their) = their.filter(|own| *own != id) else { continue };
            let age = now.as_unix_millis() - other.written.as_unix_millis();
            if age >= LEFT_BEHIND.as_millis() {
                clear(target, other);
            } else if !other.name.ends_with(WAITS) {
                is_first &= goes && id < their;
            }
        }
        Ok(!is_first)
    }

    fn take_back(&mut self) {
        let Some((own, _)) = self.own.take() else { return };
        if let Err(error) = self.target.delete(&own) {
            tracing::debug!("A word stays at {}: {error}", self.name);
        }
    }
}

/// Removes a word that was left behind.
fn clear(target: &dyn Target, word: &Word) {
    let object = word.object.clone();
    let stat = target.stat(&RemoteRef::named(object.clone()));
    if let Err(error) = stat.and_then(|stat| target.delete(&Recorded { object, stat })) {
        tracing::debug!("The word {} stays: {error}", word.name);
    }
}

#[cfg(test)]
#[path = "word_tests.rs"]
mod tests;

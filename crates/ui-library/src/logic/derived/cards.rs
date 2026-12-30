//! The words of the clips ([`Cards`]), each made when it is first asked for: the wall reads those of the few
//! cards in view and a search those of every clip, while each change of the library asks for the days alone.
//! **At rest** it holds an entry the model has too for each clip, and the words somebody asked for since the
//! last change.

use std::cell::OnceCell;
use std::sync::Arc;

use bsp_store::library::ClipEntry;

use crate::logic::filter;
use crate::logic::words::{self, Day};

/// The words of one card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipTexts {
    pub title: String,
    /// "THE FINALS, 0:31, 22:38" ([`words::meta`]).
    pub meta: String,
}

/// The words of every clip, in the model's order, at one UTC offset and in one language.
#[derive(Default)]
pub(super) struct Cards {
    offset_minutes: i32,
    all: Vec<Card>,
}

struct Card {
    entry: Arc<ClipEntry>,
    day: Day,
    texts: OnceCell<ClipTexts>,
    /// What the search looks through, lowercase.
    haystack: OnceCell<String>,
}

impl Cards {
    pub fn of(shown: &[Arc<ClipEntry>], offset_minutes: i32) -> Self {
        let card = |entry: &Arc<ClipEntry>| Card {
            entry: Arc::clone(entry),
            day: Day::of(entry.sidecar.created, offset_minutes),
            texts: OnceCell::new(),
            haystack: OnceCell::new(),
        };
        Self { offset_minutes, all: shown.iter().map(card).collect() }
    }

    pub fn day(&self, index: usize) -> Option<Day> {
        self.all.get(index).map(|card| card.day)
    }

    pub fn texts(&self, index: usize) -> Option<&ClipTexts> {
        let card = self.all.get(index)?;
        Some(card.texts.get_or_init(|| {
            let sidecar = &card.entry.sidecar;
            let (game, offset) = (&sidecar.game_name, self.offset_minutes);
            let meta = words::meta(game, sidecar.duration, sidecar.created, offset);
            ClipTexts { title: words::title(sidecar), meta }
        }))
    }

    /// The clips with a card's words, and those with what the search looks through.
    #[cfg(test)]
    pub fn made(&self) -> (usize, usize) {
        let texts = self.all.iter().filter(|card| card.texts.get().is_some());
        let haystacks = self.all.iter().filter(|card| card.haystack.get().is_some());
        (texts.count(), haystacks.count())
    }

    pub fn haystack(&self, index: usize) -> Option<&str> {
        let card = self.all.get(index)?;
        let made = || filter::search_text(&card.entry, &words::title(&card.entry.sidecar));
        Some(card.haystack.get_or_init(made))
    }
}

//! The words of the user's language, asked for once and kept.

use backspin_contract::op::{Answer, Question, Words};

use super::{InUse, Outside, ask, with};
use crate::words::Learned;

/// The words of the user's language, or `None` in English; a view that says one is drawn again
/// when the language changes.
pub(crate) fn words() -> Option<&'static Learned> {
    with(|own| {
        if let Some(view) = own.drawing.get()
            && own.reads_words.replace(Some(view)) != Some(view)
        {
            own.readers.borrow_mut().entry(Outside::Words).or_default().insert(view);
        }
    });
    if let InUse::Is(words) = with(|own| own.words.get()) {
        return words;
    }
    let words = match ask(Question::Words) {
        Answer::Words(Some(words)) => Some(learned(*words)),
        _ => None,
    };
    with(|own| own.words.set(InUse::Is(words)));
    words
}

fn learned(words: Words) -> &'static Learned {
    with(|own| {
        let mut learned = own.learned.borrow_mut();
        let same = learned.iter().find(|own| own.words.language == words.language);
        same.copied().unwrap_or_else(|| {
            let new: &'static Learned = Box::leak(Box::new(Learned::new(words)));
            learned.push(new);
            new
        })
    })
}

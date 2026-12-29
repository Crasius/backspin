//! What a clip's file keeps in English, said in the language in use: the words of its marker
//! kinds (`super::kinds`) and the mode of its match (`super::facets`).
//!
//! - **The file stays in English** (`Text::source`), so it reads the same whatever language the
//!   recorder spoke when it cut the clip, and an equal word stays one filter entry.
//! - **A word is said by what it is**: the kept word of a kind is looked up among the words the
//!   kinds of that id have in English, and where one is equal, that one's words in the language in
//!   use stand for it. A kind nobody declares, and a word a game has since renamed, read as kept.
//! - **Who knows the words**: the kinds of older files (`super::legacy`), which hold the base's
//!   bookmark, are this crate's. A game's own come from the registry, which knows every game
//!   (`bsp_games::name_words`): a program that shows clips hands them over at its start, and again
//!   when it learned of another game ([`know_games`]). This crate depends on no game, so without them a game's own words read as
//!   kept.
//!
//! **Bound**: one entry per kind and mode the games declare, for the process.

use std::sync::{PoisonError, RwLock, RwLockReadGuard};

use bsp_i18n::Text;

use super::facets::FacetKind;
use super::legacy;
use crate::event::{EventDef, ValueWords, Words};
use crate::game::ModeDef;

/// The kinds and the match modes the games declare (module doc).
#[derive(Debug)]
struct Declared {
    kinds: Vec<&'static EventDef>,
    modes: Vec<&'static ModeDef>,
}

static GAMES: RwLock<Declared> = RwLock::new(Declared { kinds: Vec::new(), modes: Vec::new() });

fn games() -> RwLockReadGuard<'static, Declared> {
    GAMES.read().unwrap_or_else(PoisonError::into_inner)
}

/// Takes the `kinds` and `modes` of every game, whose words clips keep (module doc), in the place
/// of those it had.
pub fn know_games(
    kinds: impl IntoIterator<Item = &'static EventDef>,
    modes: impl IntoIterator<Item = &'static ModeDef>,
) {
    let known = Declared { kinds: kinds.into_iter().collect(), modes: modes.into_iter().collect() };
    *GAMES.write().unwrap_or_else(PoisonError::into_inner) = known;
}

/// The words of every declared kind of the id `id`, the older files' first.
fn declared(id: &str) -> impl Iterator<Item = (Words, Option<ValueWords>)> {
    let games = games();
    let own = games.kinds.iter().filter(|def| def.id == id).map(|def| (def.words, def.value));
    let own: Vec<_> = own.collect();
    legacy::words(id).into_iter().chain(own)
}

/// `kept`, a word of the kind `id`, in the language in use; `texts` are the texts of a kind it
/// may be.
pub(super) fn of_kind<'a, T: IntoIterator<Item = Text>>(
    id: &str,
    kept: &'a str,
    texts: impl Fn(Words, Option<ValueWords>) -> T,
) -> &'a str {
    said(kept, declared(id).flat_map(|(words, value)| texts(words, value)))
}

/// `value`, a facet of `kind` as a clip keeps it, in the language in use: a mode the app names
/// itself ("Competitive and Premier"). A map, a scenario and a mode the game names are names.
pub fn facet(kind: FacetKind, value: &str) -> &str {
    if kind != FacetKind::Mode {
        return value;
    }
    said(value, games().modes.iter().map(|mode| mode.label))
}

fn said(kept: &str, mut texts: impl Iterator<Item = Text>) -> &str {
    texts.find(|text| text.source() == kept).map_or(kept, |text| text.get())
}

#[cfg(test)]
mod tests {
    use bsp_i18n::{LANGUAGES, Language, set_language, text};

    use crate::clip::kinds::{self, MarkerKind, describe};
    use crate::clip::test_markers::{marker, valued};
    use crate::clip::{ClipKind, FacetKind, clip_file_stem, event_title};
    use crate::game::ModeDef;
    use crate::time::WallTime;

    /// The words follow the language, the kept ones stay: a title joins them with German nouns
    /// in capitals, a word nobody declares and one the file spells its own way read as kept.
    #[test]
    fn kept_words_are_said_in_the_language_in_use() {
        let markers = [marker("headshot"), marker("kill"), marker("kill"), marker("round_win")];
        let kinds = describe(&markers, &[]);
        let title = || event_title(&markers, &kinds, ClipKind::Auto);
        let label = |id: &str, value| kinds::label_of(&kinds, &valued(id, value));
        assert_eq!(title().as_deref(), Some("3 kills, 1 headshot"));
        set_language(Language::of_tag("de").unwrap());
        assert_eq!(title().as_deref(), Some("3 Kills, 1 Kopfschuss"));
        let file =
            |kind| clip_file_stem("Game", WallTime::default(), kind, None, (&markers, &kinds));
        assert!(file(ClipKind::Auto).ends_with(" 3 kills, 1 headshot"), "a file's name is English");
        assert!(file(ClipKind::Recording).ends_with(" Recording"));
        assert_eq!([label("multi_kill", 5), label("multi_kill", 3)], ["Ace", "3K"]);
        assert_eq!(label("round_win", 0), "Runde gewonnen");
        let own = MarkerKind { many: "Frags".to_owned(), ..kinds[0].clone() };
        assert_eq!((own.many(), own.one()), ("Frags", "Kopfschuss"));
        let unknown = MarkerKind { id: "dance".to_owned(), ..kinds[0].clone() };
        assert_eq!(unknown.one(), "Headshot", "a kind nobody declares reads as kept");
        let written = serde_json::to_string(&describe(&markers, &[])).unwrap();
        assert!(written.contains(r#""one":"Headshot""#), "{written}");
        set_language(&LANGUAGES[0]);
        assert_eq!(title().as_deref(), Some("3 kills, 1 headshot"));
    }

    /// The library's filters say a mode the app names in the language in use; a map and a mode
    /// the game names read as kept.
    #[test]
    fn a_mode_the_app_names_is_said_in_the_language_in_use() {
        const NAME: bsp_i18n::Text = text!("facet.mode.one");
        static MODE: ModeDef = ModeDef {
            key: "mode",
            label: NAME,
            in_a_match: NAME,
            on_by_default: true,
            switch: true,
        };
        super::know_games([], [&MODE]);
        set_language(Language::of_tag("de").unwrap());
        assert_eq!(super::facet(FacetKind::Mode, "Mode"), "Modus");
        assert_eq!(super::facet(FacetKind::Map, "Mode"), "Mode");
        assert_eq!(super::facet(FacetKind::Mode, "Ranked"), "Ranked");
        set_language(&LANGUAGES[0]);
        assert_eq!(super::facet(FacetKind::Mode, "Mode"), "Mode");
    }
}

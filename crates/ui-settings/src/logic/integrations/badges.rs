//! The badges under a game's banner: one row of short facts, each a sign and one to three words,
//! with what it means in its tooltip. Nobody reads a paragraph under a banner; a badge is read at a
//! glance and its hint is there for whoever wants it.
//!
//! - **The game's facts** ([`facts`]): what its crate declares (`bsp_integration::Fact`):
//!   Battlefield 6's "No REDSEC", Overwatch's "16:9 only". The words are the crate's, the sign
//!   comes from the fact's kind.
//! - **A HUD game's needs** ([`needs`]): what its screen rules need of the game's settings, from
//!   its declaration (`bsp_integration::HudNeeds`) and, once the app read them
//!   (`crate::game_settings`), the language and colour mode the game is set to. A language badge
//!   names the HUD languages ("English", "EN · DE", "Any language") and a colour badge says
//!   "Default colours" for a profile that reads a hue. Each carries a check once the read says the
//!   game is set to what they need, and turns into a warning ("Game in German", "Colour-blind on")
//!   when it is set to something else, since the auto clips find nothing until the user changes
//!   that setting. A setting not known (no file, nothing in it, or the read is not in yet) reads
//!   plain. A game without screen rules has no needs badges.
//! - **The budget** ([`fits`]): a label holds at most [`MAX_WORDS`] words and a hint is one
//!   sentence of at most [`MAX_HINT_WORDS`], each without a run of spaces. The tests hold every
//!   shipped game's facts to it.

use std::borrow::Cow;

use bsp_integration::language::language_name;
use bsp_integration::{ColourMode, ColourNeed, Fact, FactKind, HudDef, HudNeeds};

use crate::game_settings::Found;

/// The most words of a badge's label (our own budget: read at a glance).
pub const MAX_WORDS: usize = 3;
/// The most words of a badge's hint (our own budget: one short sentence).
pub const MAX_HINT_WORDS: usize = 16;
/// The HUD language code that stands for every language (a profile that reads no words).
const ANY: &str = "any";

/// What a badge is about: the sign it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    /// A fact of the game (`bsp_integration::FactKind`).
    Fact(FactKind),
    /// The game languages the auto clips read.
    Language,
    /// The colour mode they need.
    Colours,
}

/// Whether the game is set to what a badge needs (module doc, A HUD game's needs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// Nothing to check, or the setting is not known.
    Plain,
    /// The game is set to what it needs: a check.
    Set,
    /// The game is set to something else: the warning sign in the warning ink.
    Warning,
}

/// One badge (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Badge {
    pub sign: Sign,
    pub label: Cow<'static, str>,
    /// Its tooltip: one short sentence.
    pub hint: Cow<'static, str>,
    pub mark: Mark,
}

impl Badge {
    fn plain(sign: Sign, label: impl Into<Cow<'static, str>>, hint: String) -> Self {
        Self { sign, label: label.into(), hint: hint.into(), mark: Mark::Plain }
    }
}

/// The badges of a game's declared facts, in their order.
pub fn facts(facts: &'static [Fact]) -> Vec<Badge> {
    facts
        .iter()
        .map(|fact| Badge {
            sign: Sign::Fact(fact.kind),
            label: Cow::Borrowed(fact.label),
            hint: Cow::Borrowed(fact.hint),
            mark: Mark::Plain,
        })
        .collect()
}

/// The needs badges of the game named `game`, whose HUD profiles are `hud` and whose needs are
/// `needs`, for the settings `found` (module doc, A HUD game's needs): the language's, then the
/// colours' where the profile reads a hue.
pub fn needs(game: &str, hud: &HudDef, needs: &HudNeeds, found: &Found) -> Vec<Badge> {
    let language = language(game, hud, found.language.as_deref());
    let colours = colours(game, needs.colours, found.colours.as_ref());
    std::iter::once(language).chain(colours).collect()
}

/// The language badge for the game's language `code`, where it is known.
fn language(game: &str, hud: &HudDef, code: Option<&str>) -> Badge {
    if hud.languages.iter().any(|language| language.code == ANY) {
        let hint = "Auto clips work in every game language.".to_owned();
        return Badge::plain(Sign::Language, "Any language", hint);
    }
    let names: Vec<&str> = hud.languages.iter().map(|language| language.name).collect();
    let list = listed(&names);
    let label = match hud.languages {
        [one] => one.name.to_owned(),
        // Two or three by code; more by the first two and how many follow.
        [first, second, rest @ ..] if rest.len() > 1 => {
            format!("{} · {} +{}", upper(first.code), upper(second.code), rest.len())
        }
        all => all.iter().map(|language| upper(language.code)).collect::<Vec<_>>().join(" · "),
    };
    let plain = Badge::plain(Sign::Language, label, format!("Auto clips need the game in {list}."));
    let Some(code) = code else { return plain };
    if hud.for_game_language(code).is_some() {
        return Badge { mark: Mark::Set, ..plain };
    }
    let name = language_name(code);
    // A name of two words ("Brazilian Portuguese") would break the budget: its code then.
    let short = name.filter(|name| !name.contains(' ')).map_or_else(|| upper(code), str::to_owned);
    let set_to = name.unwrap_or(code);
    Badge {
        sign: Sign::Language,
        label: format!("Game in {short}").into(),
        hint: format!("{game} is set to {set_to}; auto clips need {list}.").into(),
        mark: Mark::Warning,
    }
}

/// The colour badge for the game's colour mode `mode`, where it is known; `None` for a profile
/// that reads no hue.
fn colours(game: &str, need: ColourNeed, mode: Option<&ColourMode>) -> Option<Badge> {
    const LABEL: &str = "Default colours";
    let hint = match need {
        ColourNeed::Any => return None,
        ColourNeed::DefaultOnly(_) => "Colour-blind modes are not supported.".to_owned(),
        ColourNeed::Listed(modes, _) => format!("{} works too.", listed(modes)),
    };
    let plain = Badge::plain(Sign::Colours, LABEL, hint);
    let Some(mode) = mode else { return Some(plain) };
    if need.allows(mode) {
        return Some(Badge { mark: Mark::Set, ..plain });
    }
    let name = match mode {
        ColourMode::ColourBlind(name) => name.as_str(),
        ColourMode::Default => return Some(plain),
    };
    let hint = match need {
        ColourNeed::Listed(modes, _) => {
            format!("Switch {game} from {name} to the default colours or {}.", listed(modes))
        }
        _ => format!("Turn off {name} in {game} for auto clips."),
    };
    Some(Badge {
        sign: Sign::Colours,
        label: "Colour-blind on".into(),
        hint: hint.into(),
        mark: Mark::Warning,
    })
}

/// "English", "English or German", "English, German or French".
fn listed(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

/// A language code as a badge shows it: "EN", "PT-BR".
fn upper(code: &str) -> String {
    code.to_ascii_uppercase()
}

/// The words of `text`: its runs without spaces that hold a letter or a digit ("&" and "·" are
/// no words).
pub fn words(text: &str) -> usize {
    text.split(' ').filter(|word| word.chars().any(char::is_alphanumeric)).count()
}

/// Whether `badge` keeps the budget (module doc, The budget).
pub fn fits(badge: &Badge) -> bool {
    let tidy = |text: &str| !text.contains("  ") && text.trim() == text && !text.is_empty();
    let one_sentence =
        badge.hint.ends_with('.') && !badge.hint.trim_end_matches('.').contains(". ");
    tidy(&badge.label)
        && tidy(&badge.hint)
        && one_sentence
        && words(&badge.label) <= MAX_WORDS
        && words(&badge.hint) <= MAX_HINT_WORDS
}

#[cfg(test)]
mod tests {
    use bsp_integration::HudLanguage;
    use bsp_model::game::GameId;

    use super::*;

    const EN: HudLanguage = HudLanguage { code: "en", name: "English", files: &[] };
    const DE: HudLanguage = HudLanguage { code: "de", name: "German", files: &[] };
    const FR: HudLanguage = HudLanguage { code: "fr", name: "French", files: &[] };
    const ANY_LANGUAGE: HudLanguage = HudLanguage { code: ANY, name: "any language", files: &[] };
    const NO_HUE: HudNeeds = HudNeeds { language: None, colours: ColourNeed::Any };
    const DEFAULT: HudNeeds = HudNeeds { language: None, colours: ColourNeed::DefaultOnly(None) };

    fn found(language: Option<&str>, colours: Option<ColourMode>) -> Found {
        Found { language: language.map(str::to_owned), colours }
    }

    /// The label, the hint and the mark of each badge.
    fn read(badges: &[Badge]) -> Vec<(&str, &str, Mark)> {
        badges.iter().map(|badge| (&*badge.label, &*badge.hint, badge.mark)).collect()
    }

    #[test]
    fn the_language_badge_names_the_hud_languages_checks_a_match_and_warns_of_another() {
        let one = HudDef { languages: &[EN] };
        let badge = |hud: &HudDef, code: Option<&str>| {
            needs("THE FINALS", hud, &NO_HUE, &found(code, None)).remove(0)
        };
        let plain = badge(&one, None);
        assert_eq!(
            (&*plain.label, &*plain.hint, plain.mark, plain.sign),
            ("English", "Auto clips need the game in English.", Mark::Plain, Sign::Language)
        );
        assert_eq!(badge(&one, Some("en-US")).mark, Mark::Set, "a regional form of English");
        let german = badge(&one, Some("de-DE"));
        assert_eq!(
            read(&[german]),
            [(
                "Game in German",
                "THE FINALS is set to German; auto clips need English.",
                Mark::Warning
            )]
        );
        let brazil = badge(&one, Some("pt-BR"));
        assert_eq!(&*brazil.label, "Game in PT-BR", "a name of two words by its code");
        assert!(brazil.hint.contains("Brazilian Portuguese"), "{}", brazil.hint);
        assert_eq!(&*badge(&one, Some("tlh")).label, "Game in TLH", "a language without a name");
        let three = HudDef { languages: &[EN, DE, FR] };
        assert_eq!(&*badge(&three, None).label, "EN · DE · FR");
        assert_eq!(
            &*badge(&three, None).hint,
            "Auto clips need the game in English, German or French."
        );
        let five = HudDef { languages: &[EN, DE, FR, EN, DE] };
        assert_eq!(&*badge(&five, None).label, "EN · DE +3");
        let any = HudDef { languages: &[ANY_LANGUAGE] };
        assert_eq!(
            read(&[badge(&any, Some("de"))]),
            [("Any language", "Auto clips work in every game language.", Mark::Plain)],
            "every language works, whatever the game is set to"
        );
    }

    #[test]
    fn the_colour_badge_shows_for_a_hue_reading_profile_and_warns_of_a_colour_blind_mode() {
        let one = HudDef { languages: &[EN] };
        let blind = |name: &str| Some(ColourMode::ColourBlind(name.to_owned()));
        let colours = |needs: &HudNeeds, mode: Option<ColourMode>| {
            let mut all = super::needs("THE FINALS", &one, needs, &found(None, mode));
            (all.len() == 2).then(|| all.remove(1))
        };
        assert_eq!(colours(&NO_HUE, blind("Protanopia")), None, "reads no hue, no badge");
        let plain = colours(&DEFAULT, None).unwrap();
        assert_eq!(
            read(std::slice::from_ref(&plain)),
            [("Default colours", "Colour-blind modes are not supported.", Mark::Plain)]
        );
        assert_eq!(plain.sign, Sign::Colours);
        assert_eq!(colours(&DEFAULT, Some(ColourMode::Default)).unwrap().mark, Mark::Set);
        assert_eq!(
            read(&[colours(&DEFAULT, blind("Tritanopia")).unwrap()]),
            [(
                "Colour-blind on",
                "Turn off Tritanopia in THE FINALS for auto clips.",
                Mark::Warning
            )]
        );
        let listed =
            HudNeeds { language: None, colours: ColourNeed::Listed(&["Deuteranopia"], None) };
        assert_eq!(&*colours(&listed, None).unwrap().hint, "Deuteranopia works too.");
        assert_eq!(colours(&listed, blind("deuteranopia")).unwrap().mark, Mark::Set);
        assert_eq!(
            &*colours(&listed, blind("Protanopia")).unwrap().hint,
            "Switch THE FINALS from Protanopia to the default colours or Deuteranopia."
        );
        // The language's mismatch does not touch the colours' badge.
        let both = needs("THE FINALS", &one, &DEFAULT, &found(Some("de"), None));
        assert_eq!(
            both.iter().map(|badge| badge.mark).collect::<Vec<_>>(),
            [Mark::Warning, Mark::Plain]
        );
    }

    /// Every shipped game's facts and needs keep the budget: no label over three words, no hint
    /// over one short sentence, no run of spaces (Deadlock's note once held one).
    #[test]
    fn every_badge_of_every_shipped_game_keeps_the_word_budget() {
        let mut seen = 0;
        for game in bsp_games::catalog().games() {
            let Some(def) = bsp_games::by_id(&game.id) else { continue };
            let mut badges = facts(def.auto_clip_facts);
            if let Some((hud, needs)) = def.hud.as_ref().zip(bsp_games::hud_needs(&game.id)) {
                let blind = Some(ColourMode::ColourBlind("Tritanopia".to_owned()));
                for found in [found(None, None), found(Some("pt-BR"), blind)] {
                    badges.extend(super::needs(&game.name, hud, &needs, &found));
                }
            }
            for badge in &badges {
                assert!(fits(badge), "{}: {badge:?}", game.name);
            }
            seen += badges.len();
        }
        assert!(seen > 10, "the shipped games have badges: {seen}");
        let spaced = Badge::plain(Sign::Language, "Made for  English", "One.".to_owned());
        assert!(!fits(&spaced), "a run of spaces");
        let long = Badge::plain(Sign::Language, "Kill and assist badges", "One.".to_owned());
        assert!(!fits(&long), "four words");
        let two = Badge::plain(Sign::Language, "English", "One. Two.".to_owned());
        assert!(!fits(&two), "two sentences");
        assert_eq!(words("Kill & assist badges"), 3, "a sign is no word");
    }

    #[test]
    fn the_shipped_facts_read_as_their_badges() {
        let labels = |id: &str| {
            let game = bsp_games::by_id(&GameId::new(id)).unwrap();
            facts(game.auto_clip_facts).into_iter().map(|badge| badge.label).collect::<Vec<_>>()
        };
        assert_eq!(labels("battlefield-6"), ["No REDSEC"]);
        assert_eq!(labels("overwatch"), ["16:9 only", "POTG clips"]);
        // What a source reads is the sources' to say, and what the HUD was made for the
        // language badge's: no game declares either as a fact.
        for id in ["valorant", "deadlock", "cs2"] {
            assert!(labels(id).is_empty(), "{id}: nothing to say, no badge");
        }
    }
}

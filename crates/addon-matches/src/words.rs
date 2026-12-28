//! What the add-on says of a match in a clip's menu.

use crate::matches::Match;
use bsp_i18n::t;

/// "Kha'Zix 8/3/12, Victory"; in Arena "Kha'Zix 8/3/12, 3rd place".
pub fn label(found: &Match) -> String {
    let score = title(found);
    result(found).map_or_else(|| score.clone(), |result| format!("{score}, {result}"))
}

/// "Kha'Zix 8/3/12".
pub fn title(found: &Match) -> String {
    format!("{} {}", found.champion, score(found))
}

/// [`label`] beside the champion's picture, which stands for the name: "8/3/12 Victory".
pub fn beside_portrait(found: &Match) -> String {
    let score = score(found);
    result(found).map_or_else(|| score.clone(), |result| format!("{score} {result}"))
}

pub fn score(found: &Match) -> String {
    format!("{}/{}/{}", found.kills, found.deaths, found.assists)
}

/// How the match ended, as far as it is known.
pub fn result(found: &Match) -> Option<String> {
    match (found.place, found.won) {
        (Some(place), _) => Some(t!("match.place", place)),
        (None, Some(true)) => Some(t!("match.victory").to_owned()),
        (None, Some(false)) => Some(t!("match.defeat").to_owned()),
        (None, None) => None,
    }
}

/// "ARAM: Mayhem, 18 min"; on Summoner's Rift with its queue, "Summoner's Rift, Flex, 18 min".
pub fn about(found: &Match) -> String {
    let queue = found.queue.filter(|_| is_rift(&found.mode)).and_then(queue);
    let parts = [mode(&found.mode)].into_iter().chain(queue);
    format!("{}, {} min", parts.collect::<Vec<_>>().join(", "), found.seconds / 60)
}

/// Whether the mode `id` is played on Summoner's Rift, where only the queue tells the kinds of
/// match apart: every other mode says it itself.
fn is_rift(id: &str) -> bool {
    matches!(id, "CLASSIC" | "SWIFTPLAY")
}

/// The queue `id` as players call it, by Riot's list
/// (<https://static.developer.riotgames.com/docs/lol/queues.json>); `None` for one we do not know.
fn queue(id: i64) -> Option<&'static str> {
    Some(match id {
        0 => t!("queue.custom"),
        400 | 430 => t!("queue.normal"),
        420 => t!("queue.solo"),
        440 => t!("queue.flex"),
        480 => t!("queue.swiftplay"),
        490 => t!("queue.quickplay"),
        700 => t!("queue.clash"),
        830..=850 | 870..=890 => t!("queue.bots"),
        _ => return None,
    })
}

/// A Counter-Strike 2 mode, which a match's file keeps in English, in the app's language.
pub fn cs2_mode(kept: &str) -> &str {
    let known = game_cs2::MODES.iter().find(|mode| mode.label.source() == kept);
    known.map_or(kept, |mode| mode.label.get())
}

/// A mode as players call it; one we do not know as the game does.
pub fn mode(id: &str) -> &str {
    match id {
        id if is_rift(id) => t!("mode.rift"),
        "ARAM" => "ARAM",
        "KIWI" => t!("mode.mayhem"),
        "CHERRY" => t!("mode.arena"),
        "PRACTICETOOL" => t!("mode.practice"),
        other => other,
    }
}

/// What the players call the server the client names `platform`.
pub fn region(platform: &str) -> &str {
    match platform {
        "LA1" => "LAN",
        "LA2" => "LAS",
        "NA1" => "NA",
        "EUW1" => "EUW",
        "EUN1" => "EUNE",
        "BR1" => "BR",
        "TR1" => "TR",
        "JP1" => "JP",
        "OC1" => "OCE",
        "ME1" => "MENA",
        "SG2" => "SEA",
        "TW2" => "TW",
        "VN2" => "VN",
        other => other,
    }
}

/// The player by the role the game's log names; `None` in a mode without roles.
pub fn role(id: &str) -> Option<&'static str> {
    Some(match id {
        "TOP" => t!("role.top"),
        "JUNGLE" => t!("role.jungle"),
        "MIDDLE" => t!("role.mid"),
        "BOTTOM" => t!("role.bot"),
        "UTILITY" => t!("role.support"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(mode: &str, won: Option<bool>, place: Option<u32>) -> Match {
        Match {
            started: 0,
            ended: 0,
            champion: "Kha'Zix".to_owned(),
            kills: 8,
            deaths: 3,
            assists: 12,
            mode: mode.to_owned(),
            seconds: 18 * 60 + 20,
            won,
            place,
            confirmed: true,
            champion_id: None,
            game: None,
            queue: None,
        }
    }

    #[test]
    fn a_match_reads_in_one_line_with_its_result() {
        assert_eq!(label(&found("KIWI", Some(true), None)), "Kha'Zix 8/3/12, Victory");
        assert_eq!(label(&found("CLASSIC", Some(false), None)), "Kha'Zix 8/3/12, Defeat");
        assert_eq!(label(&found("KIWI", None, None)), "Kha'Zix 8/3/12");
    }

    #[test]
    fn arena_reads_as_a_place() {
        let places = [1, 2, 3, 4, 8].map(|place| label(&found("CHERRY", Some(true), Some(place))));
        let said = places.map(|said| said.replace("Kha'Zix 8/3/12, ", ""));
        assert_eq!(said, ["1st place", "2nd place", "3rd place", "4th place", "8th place"]);
    }

    #[test]
    fn the_details_say_the_mode_and_the_length() {
        let about = |mode| about(&found(mode, None, None));
        assert_eq!(about("KIWI"), "ARAM: Mayhem, 18 min");
        assert_eq!(about("CLASSIC"), "Summoner's Rift, 18 min");
        assert_eq!(about("NEWMODE"), "NEWMODE, 18 min");
    }

    /// On Summoner's Rift the queue stands beside the map, in the language the app speaks now.
    #[test]
    fn a_match_on_the_rift_says_its_queue_in_the_apps_language() {
        let said = |mode: &str, queue| about(&Match { queue, ..found(mode, None, None) });
        let rift = |queue| said("CLASSIC", Some(queue));
        for (queue, word) in [
            (420, "SoloQ"),
            (440, "Flex"),
            (400, "Normal"),
            (430, "Normal"),
            (490, "Quickplay"),
            (700, "Clash"),
            (0, "Custom"),
            (890, "Co-op vs. AI"),
        ] {
            assert_eq!(rift(queue), format!("Summoner's Rift, {word}, 18 min"));
        }
        assert_eq!(said("SWIFTPLAY", Some(480)), "Summoner's Rift, Swiftplay, 18 min");
        assert_eq!(rift(9999), "Summoner's Rift, 18 min", "one we do not know");
        assert_eq!(said("KIWI", Some(2400)), "ARAM: Mayhem, 18 min", "the mode says it");
        for (tag, words) in [
            (
                "es",
                [
                    "Grieta del Invocador, SoloQ, 18 min",
                    "Grieta del Invocador, Personalizada, 18 min",
                ],
            ),
            (
                "de",
                [
                    "Kluft der Beschwörer, SoloQ, 18 min",
                    "Kluft der Beschwörer, Freies Spiel, 18 min",
                ],
            ),
        ] {
            bsp_i18n::set_language(bsp_i18n::Language::of_tag(tag).unwrap());
            assert_eq!([rift(420), rift(0)], words);
        }
    }
}

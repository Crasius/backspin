//! What the add-on says of a match in a clip's menu.

use crate::matches::Match;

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

fn score(found: &Match) -> String {
    format!("{}/{}/{}", found.kills, found.deaths, found.assists)
}

/// How the match ended, as far as it is known.
pub fn result(found: &Match) -> Option<String> {
    match (found.place, found.won) {
        (Some(place), _) => Some(format!("{place}{} place", ordinal(place))),
        (None, Some(true)) => Some("Victory".to_owned()),
        (None, Some(false)) => Some("Defeat".to_owned()),
        (None, None) => None,
    }
}

/// The ending of a place's number; a match has fewer than eleven teams.
fn ordinal(place: u32) -> &'static str {
    match place {
        1 => "st",
        2 => "nd",
        3 => "rd",
        _ => "th",
    }
}

/// "ARAM: Mayhem, 18 min. 4 clips from this match."
pub fn details(found: &Match, clips: usize) -> String {
    let s = if clips == 1 { "" } else { "s" };
    format!("{}. {clips} clip{s} from this match.", about(found))
}

/// "ARAM: Mayhem, 18 min"
pub fn about(found: &Match) -> String {
    format!("{}, {} min", mode(&found.mode), found.seconds / 60)
}

/// A mode as players call it; one we do not know as the game does.
fn mode(id: &str) -> &str {
    match id {
        "CLASSIC" => "Summoner's Rift",
        "ARAM" => "ARAM",
        "KIWI" => "ARAM: Mayhem",
        "CHERRY" => "Arena",
        "PRACTICETOOL" => "Practice Tool",
        other => other,
    }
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
    fn the_details_say_mode_length_and_clips() {
        let details = |mode, clips| details(&found(mode, None, None), clips);
        assert_eq!(details("KIWI", 4), "ARAM: Mayhem, 18 min. 4 clips from this match.");
        assert_eq!(details("CLASSIC", 1), "Summoner's Rift, 18 min. 1 clip from this match.");
        assert_eq!(details("NEWMODE", 2), "NEWMODE, 18 min. 2 clips from this match.");
    }
}

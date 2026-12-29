//! Puts the clips of an evening together on the wall, and those of an aim trainer by scenario.

use backspin::prelude::*;

#[derive(Default)]
struct Sessions;

#[derive(Settings)]
struct Prefs {
    #[setting(range = 0..=12, default = 5, unit = "h")]
    turns_at: u8,
}

impl Addon for Sessions {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        app.every_wall(t!("by_evening"), Self::evening_of, Self::evening);
        app.wall("kovaaks", t!("by_scenario"), Self::scenario_of, Self::scenario);
        app.wall("aimlab", t!("by_scenario"), Self::scenario_of, Self::scenario);
    }
}

impl Sessions {
    fn evening_of(&self, clip: &Clip) -> Option<Day> {
        Some(evening(clip))
    }

    /// Among several games `VALORANT`, `20:14 to 23:40 · 9 clips · 31 kills`: the wall says the day.
    /// Alone the game is known, and `Friday, 27 December` takes its place.
    fn evening(&self, clips: &[&Clip]) -> Heading {
        // The newest comes first.
        let (Some(last), Some(first)) = (clips.first(), clips.last()) else {
            return Heading::default();
        };
        let kills: usize = clips.iter().map(|clip| clip.moments_of("kill").count()).sum();
        let kills = (kills > 0).then(|| t!("kills", count = kills));
        let (from, to) = (first.created.clock(), last.ends().clock());
        // The words of one clip stand on its card, where only the start has room.
        let (when, count) = match clips.len() {
            1 => (from.clone(), None),
            count => (t!("from_to", from = &from, to = &to), Some(t!("clips", count))),
        };
        let says = |when: &str| {
            let words = [Some(when.to_owned()), count.clone(), kills.clone()];
            words.into_iter().flatten().collect::<Vec<_>>().join(" · ")
        };
        let alone = row((heading(name(first)), text(says(&when)).muted()));
        let when = match count.is_some() && is_night(first) {
            true => t!("night_from_to", from, to),
            false => when,
        };
        Heading::new(&first.game_name).line(says(&when)).single_game_view(alone)
    }

    fn scenario_of(&self, clip: &Clip) -> Option<String> {
        clip.session("scenario").map(str::to_owned)
    }

    /// `Popcorn`, `4 clips · last on Friday, 27 December`
    fn scenario(&self, clips: &[&Clip]) -> Heading {
        let Some(last) = clips.first() else { return Heading::default() };
        let day = last.created.day().name();
        Heading::new(last.session("scenario").unwrap_or_default()).line(t!(
            "last_on",
            count = clips.len(),
            day
        ))
    }
}

fn evening(clip: &Clip) -> Day {
    (clip.created - hours(settings::<Prefs>().turns_at.into())).day()
}

/// Whether all of the evening whose first clip is `first` was played after midnight. The name of
/// its evening over clips from 01:30 reads as a mistake, so it is a night.
fn is_night(first: &Clip) -> bool {
    first.created.day() != evening(first)
}

/// `Monday, 28 December`
fn name(first: &Clip) -> String {
    match is_night(first) {
        true => t!("night", day = first.created.day().name()),
        false => evening(first).name(),
    }
}

backspin::export!(Sessions);

#[cfg(test)]
mod tests {
    use backspin::test::{TestApp, clip};

    use super::*;

    /// 14 November 2023, 18:00.
    const SIX_PM: Time = Time(1_699_984_800_000);

    fn at(later: Span) -> Clip {
        Clip { created: SIX_PM + later, ..clip("cs2") }
    }

    #[test]
    fn an_evening_goes_on_past_midnight() {
        let mut app = TestApp::<Sessions>::new();
        let kill = Moment { kind: "kill".into(), ..Moment::default() };
        let title = |heading: &backspin::contract::place::Heading| {
            heading.single_game_view.as_ref().unwrap().words()[0].to_owned()
        };
        let first = app.clip(Clip { moments: vec![kill], ..at(mins(14)) });
        let late = app.clip(at(hours(8)));
        let next = app.clip(at(hours(24)));

        let wall = app.wall("cs2");

        assert_eq!(wall.len(), 2);
        assert_eq!((&wall[0].clips, &wall[1].clips), (&vec![next], &vec![late, first]));
        // Among several games the wall says the day, and the heading whose clips these are.
        let heading = &wall[1].heading;
        assert_eq!((&*heading.title, title(heading)), ("cs2", "Tuesday, 14 November".to_owned()));
        assert_eq!(heading.line, "18:14 to 02:00 · 2 clips · 1 kill");

        app.settings(&Prefs { turns_at: 0 });
        let wall = app.wall("cs2");
        assert_eq!(title(&wall[0].heading), "Wednesday, 15 November");
        assert_eq!((&wall[0].clips, &wall[1].clips), (&vec![next, late], &vec![first]));
    }

    #[test]
    fn what_was_played_only_after_midnight_is_called_a_night() {
        let mut app = TestApp::<Sessions>::new();
        app.clip(at(hours(8)));
        let says = |app: &mut TestApp<Sessions>| {
            let heading = app.wall("cs2").remove(0).heading;
            let alone = heading.single_game_view.as_ref().unwrap().words().join(", ");
            (heading.line.clone(), alone)
        };
        let of_one = ("02:00".to_owned(), "Night to Wednesday, 15 November, 02:00".to_owned());
        assert_eq!(says(&mut app), of_one, "there is no more room on its card");

        app.clip(at(hours(9)));
        let (line, alone) = says(&mut app);
        assert_eq!(line, "Night, 02:00 to 03:00 · 2 clips");
        assert_eq!(alone, "Night to Wednesday, 15 November, 02:00 to 03:00 · 2 clips");
    }

    #[test]
    fn an_aim_trainer_stands_by_scenario() {
        let mut app = TestApp::<Sessions>::new();
        let run = |later, scenario: &str| Clip {
            session: [("scenario".into(), scenario.into())].into(),
            game: "kovaaks".into(),
            ..at(hours(later))
        };
        let menu = Clip { game: "kovaaks".into(), ..at(hours(3)) };
        for clip in [run(0, "Popcorn"), run(1, "1w4ts"), run(48, "Popcorn"), menu] {
            app.clip(clip);
        }
        let wall = app.wall("kovaaks");
        let headings: Vec<_> = wall.iter().map(|group| &group.heading.title).collect();
        assert_eq!(headings, ["Popcorn", "1w4ts"]);
        assert_eq!(wall[0].heading.line, "2 clips · last on Thursday, 16 November");
    }
}

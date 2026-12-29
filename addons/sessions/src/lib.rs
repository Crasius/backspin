//! Puts the clips of an evening together on the wall, and those of an aim trainer by scenario.

use backspin::prelude::*;

#[derive(Default)]
struct Sessions;

#[derive(Settings)]
struct Prefs {
    /// A new evening starts at
    /// What you play after midnight still belongs to the evening before.
    #[setting(range = 0..=12, default = 5, unit = "h")]
    turns_at: u8,
}

impl Addon for Sessions {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        app.every_wall("By evening", Self::evening_of, Self::evening);
        app.wall("kovaaks", "By scenario", Self::scenario_of, Self::scenario);
        app.wall("aimlab", "By scenario", Self::scenario_of, Self::scenario);
    }
}

impl Sessions {
    fn evening_of(&self, clip: &Clip) -> Option<Day> {
        Some(evening(clip))
    }

    /// `Friday, 27 December`, `20:14 to 23:40 · 9 clips · 31 kills`
    fn evening(&self, clips: &[&Clip]) -> Heading {
        // The newest comes first.
        let (Some(last), Some(first)) = (clips.first(), clips.last()) else {
            return Heading::default();
        };
        let mut line = vec![format!("{} to {}", first.created.clock(), last.ends().clock())];
        line.push(counted(clips.len(), "clip"));
        let kills = clips.iter().map(|clip| clip.moments_of("kill").count()).sum();
        if kills > 0 {
            line.push(counted(kills, "kill"));
        }
        Heading::new(name(first)).line(line.join(" · "))
    }

    fn scenario_of(&self, clip: &Clip) -> Option<String> {
        clip.session("scenario").map(str::to_owned)
    }

    /// `Popcorn`, `4 clips · last on Friday, 27 December`
    fn scenario(&self, clips: &[&Clip]) -> Heading {
        let Some(last) = clips.first() else { return Heading::default() };
        let day = last.created.day().name();
        Heading::new(last.session("scenario").unwrap_or_default())
            .line(format!("{} · last on {day}", counted(clips.len(), "clip")))
    }
}

fn evening(clip: &Clip) -> Day {
    (clip.created - hours(settings::<Prefs>().turns_at.into())).day()
}

/// The evening whose first clip is `first`: `Monday, 28 December`. When all of it was played after
/// midnight, that name over clips from 01:30 reads as a mistake, so it is a night.
fn name(first: &Clip) -> String {
    let (day, evening) = (first.created.day(), evening(first));
    if day == evening { evening.name() } else { format!("Night to {}", day.name()) }
}

fn counted(count: usize, what: &str) -> String {
    format!("{count} {what}{}", if count == 1 { "" } else { "s" })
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
        let first = app.clip(Clip { moments: vec![kill], ..at(mins(14)) });
        let late = app.clip(at(hours(8)));
        let next = app.clip(at(hours(24)));

        let wall = app.wall("cs2");

        assert_eq!(wall.len(), 2);
        assert_eq!((&wall[0].clips, &wall[1].clips), (&vec![next], &vec![late, first]));
        assert_eq!(wall[1].heading.title, "Tuesday, 14 November");
        assert_eq!(wall[1].heading.line, "18:14 to 02:00 · 2 clips · 1 kill");

        app.settings(&Prefs { turns_at: 0 });
        assert_eq!(app.wall("cs2")[0].heading.title, "Wednesday, 15 November");
        let wall = app.wall("cs2");
        assert_eq!((&wall[0].clips, &wall[1].clips), (&vec![next, late], &vec![first]));
    }

    #[test]
    fn what_was_played_only_after_midnight_is_called_a_night() {
        let mut app = TestApp::<Sessions>::new();
        app.clip(at(hours(8)));
        assert_eq!(app.wall("cs2")[0].heading.title, "Night to Wednesday, 15 November");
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

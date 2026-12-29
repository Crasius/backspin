//! Lists what happens in a clip beside the player. A click jumps there.

use backspin::prelude::*;

#[derive(Default)]
struct Moments;

#[derive(Settings)]
struct Prefs {
    #[setting(range = 0..=10, default = 2, unit = "s")]
    ahead: u8,
    #[setting(default = true)]
    deaths: bool,
}

impl Addon for Moments {
    fn setup(app: &mut Setup<Self>) {
        // The list was a part of Backspin's player.
        app.enabled_by_default();
        app.settings::<Prefs>();
        app.player_panel(t!("addon.name"), Self::panel).icon(Icon::MOMENTS);
    }
}

impl Moments {
    /// `None` leaves the player as wide as it is without this add-on.
    fn panel(&self, clip: &Clip) -> Option<View> {
        let mut moments = clip.moments.clone();
        moments.retain(|moment| settings::<Prefs>().deaths || !moment.is("death"));
        moments.sort_by_key(|moment| moment.at);
        let line = |at: usize| moments.get(at).map(|moment| self.line(clip.id, moment));
        (!moments.is_empty()).then(|| list(moments.len(), 32.0, line))
    }

    fn line(&self, clip: ClipId, moment: &Moment) -> View {
        row((
            sign(moment),
            label(name(moment)).one_line().grow(),
            small(moment.at.to_string()).number().muted(),
        ))
        .on_click(Self::jump.with((clip, moment.at)))
    }

    fn jump(&self, (clip, at): (ClipId, Span)) {
        let ahead = secs(settings::<Prefs>().ahead.into());
        app::open_clip_at(clip, (at - ahead).max(Span(0)));
    }
}

/// Its words, or its kind where it has none: `round_win` as `round win`.
fn name(moment: &Moment) -> String {
    match moment.label.is_empty() {
        true => moment.kind.replace('_', " "),
        false => moment.label.clone(),
    }
}

backspin::export!(Moments);

#[cfg(test)]
mod tests {
    use backspin::contract::op::Op;
    use backspin::contract::view::Kind;
    use backspin::test::{TestApp, clip};

    use super::*;

    fn fight() -> Clip {
        let moment = |kind: &str, label: &str, at| Moment {
            kind: kind.into(),
            label: label.into(),
            at: secs(at),
            ..Moment::default()
        };
        let moments = vec![
            moment("round_win", "", 25),
            moment("kill", "Headshot", 1),
            moment("death", "", 9),
        ];
        Clip { moments, ..clip("cs2") }
    }

    #[test]
    fn it_lists_what_happens_in_order() {
        let mut app = TestApp::<Moments>::new();
        let own = app.clip(fight());
        let words = ["Headshot", "0:01", "death", "0:09", "round win", "0:25"];
        assert_eq!(app.player_panel(own).tree().words(), words);

        app.settings(&Prefs { deaths: false, ..Prefs::default() });
        assert!(!app.player_panel(own).sees("death"));
    }

    #[test]
    fn each_line_has_the_sign_its_moment_has_on_the_timeline() {
        let mut app = TestApp::<Moments>::new();
        let mut fight = fight();
        fight.moments[1].icon = Some(Icon::TROPHY);
        let own = app.clip(fight);
        let panel = app.player_panel(own);
        let signs = panel.tree().children.iter().map(|line| line.children[0].kind.clone());
        let expected = [Icon::TROPHY, Icon::CIRCLE, Icon::CIRCLE].map(Kind::Icon);
        assert_eq!(signs.collect::<Vec<_>>(), expected);
    }

    #[test]
    fn a_click_jumps_ahead_of_the_moment_and_never_before_the_clip() {
        let mut app = TestApp::<Moments>::new();
        let own = app.clip(fight());
        app.player_panel(own).click("round win").click("Headshot");
        let jump = |at| Op::Open(Target::Clip { clip: own, at: Some(at) });
        assert_eq!(app.did(), [jump(secs(23)), jump(Span(0))]);
    }

    #[test]
    fn a_clip_without_moments_has_no_panel() {
        let mut app = TestApp::<Moments>::new();
        let own = app.clip(clip("cs2"));
        assert!(app.player_panel(own).is_empty());
    }
}

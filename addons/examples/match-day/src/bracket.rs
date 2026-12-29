//! The cup draw, drawn by hand: paths and clickable areas in a `drawing`.
//! `group` and `anywhere` light up a team's whole run while the pointer is on one of its names.

use backspin::prelude::*;

use crate::{BLUE, MatchDay, page};

const GAMES: [(&str, u8, &str, u8, &str); 3] = [
    ("Tide", 2, "Moss", 1, "Summit"),
    ("Vale", 0, "Kiln", 2, "Reservoir"),
    ("Tide", 2, "Kiln", 0, "Harbour"),
];

impl MatchDay {
    pub fn bracket(&self) -> View {
        let mut headings = Drawing::new(500.0, 278.0);
        for (left, title) in [(12.0, "Semi-finals"), (200.0, "Final"), (386.0, "Winner")] {
            headings = headings.text([left, 8.0], title, 15.0, Color::Muted);
        }
        let selection = self.fixture.get();
        let pinned = |team| selection.is_some_and(|(_, name)| name == team);
        let mut tree = drawing(headings);
        for (key, points, team) in [
            ("upper", [[146., 63.], [173., 63.], [173., 129.], [200., 129.]], "Tide"),
            ("lower", [[146., 233.], [173., 233.], [173., 167.], [200., 167.]], "Kiln"),
            ("champion", [[334., 129.], [360., 129.], [360., 148.], [386., 148.]], "Tide"),
        ] {
            tree = tree.area(key, |v| {
                v.path(path(points[0]).lines(points[1..].iter().copied()))
                    .edge(2.0, Color::Line)
                    .when(pinned(team), |v| v.edge(2.5, BLUE))
                    .when(anywhere(team, Hover), |v| v.edge(3.0, BLUE))
            });
        }
        // Two semi-finals, the final, and the winner's box, which names one team and no score.
        let places = [(12., 44.), (12., 176.), (200., 110.), (386., 129.)];
        for (at, (left, top)) in places.into_iter().enumerate() {
            let game = at.min(2);
            let (home, home_wins, away, away_wins, arena) = GAMES[game];
            let is_winner = at == 3;
            let width = if is_winner { 104.0 } else { 134.0 };
            let sides = [(home, home_wins, top), (away, away_wins, top + 38.0)];
            for (name, score, top) in sides.into_iter().take(if is_winner { 1 } else { 2 }) {
                let mut words =
                    Drawing::default().text([left + 10.0, top + 8.0], name, 18.0, Color::Text);
                if !is_winner {
                    let score = score.to_string();
                    words = words.text([left + 105., top + 8.], score, 18.0, Color::Muted);
                }
                let id = format!("{arena} {name} {at}");
                tree = tree.area(&id, |v| {
                    v.rect([left, top], [width, 38.0])
                        .fill(Color::Surface)
                        .corners(Corners::Control)
                        .draws(words)
                        .named(&id)
                        .group(name)
                        .when(pinned(name), |v| v.fill(BLUE.faded(0.14)))
                        .when(anywhere(name, Hover), |v| v.fill(BLUE.faded(0.18)).edge(1.5, BLUE))
                        .on_click(Self::show_match.with((game, name)))
                });
            }
        }
        let panel = selection.map(|(game, _)| {
            let (home, home_wins, away, away_wins, map) = GAMES[game];
            card((
                row((heading(map), spacer(), button("Close").quiet().on_click(Self::close_match))),
                label(format!("{home}   {home_wins} – {away_wins}   {away}")),
                small("Best of three").muted(),
            ))
        });
        page(
            "Winter Cup",
            "Hover a team to trace its run. Select a match for the result.",
            (tree.ratio(500.0 / 278.0).width(share(1.0)).max_width(850.0), panel),
        )
        .max_width(882.)
    }

    fn show_match(&self, choice: (usize, &'static str)) {
        self.fixture.set(Some(choice));
    }
    fn close_match(&self) {
        self.fixture.set(None);
    }
}

#[cfg(test)]
mod tests {
    use backspin::prelude::*;
    use backspin::test::TestApp;

    use crate::{MatchDay, shots};

    #[test]
    fn follow_the_winner_and_open_the_final() {
        let mut app = TestApp::<MatchDay>::new();
        let mut p = app.page("bracket");
        p.hovers("Harbour Tide 2").shot("cup-hover");
        p.by_hand("Harbour Tide 2", Click);
        assert!(p.sees("Tide   2 – 0   Kiln"));
        shots(&mut p, "cup");
        p.click("Close");
        assert!(!p.sees("Best of three"));
    }
}

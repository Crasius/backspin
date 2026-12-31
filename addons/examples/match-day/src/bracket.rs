//! The cup draw, drawn by hand: paths and clickable areas in a `drawing`.
//! `group` and `anywhere` light up a team's whole run while the pointer is on one of its names.

use backspin::prelude::*;

use crate::{BLUE, page};

struct CupMatch {
    arena: &'static str,
    home: &'static str,
    home_wins: u8,
    away: &'static str,
    away_wins: u8,
    /// The top left corner of its two boxes in the drawing.
    corner: [f32; 2],
}

/// The two semi-finals, then the final.
const CUP_MATCHES: [CupMatch; 3] = [
    CupMatch {
        arena: "Summit",
        home: "Tide",
        home_wins: 2,
        away: "Moss",
        away_wins: 1,
        corner: [12.0, 44.0],
    },
    CupMatch {
        arena: "Reservoir",
        home: "Vale",
        home_wins: 0,
        away: "Kiln",
        away_wins: 2,
        corner: [12.0, 176.0],
    },
    CupMatch {
        arena: "Harbour",
        home: "Tide",
        home_wins: 2,
        away: "Kiln",
        away_wins: 0,
        corner: [200.0, 110.0],
    },
];
const FINAL: usize = 2;

/// The line from a match a team won to where it goes next.
struct RunLine {
    key: &'static str,
    team: &'static str,
    points: [[f32; 2]; 4],
}

const RUN_LINES: [RunLine; 3] = [
    RunLine {
        key: "upper",
        team: "Tide",
        points: [[146.0, 63.0], [173.0, 63.0], [173.0, 129.0], [200.0, 129.0]],
    },
    RunLine {
        key: "lower",
        team: "Kiln",
        points: [[146.0, 233.0], [173.0, 233.0], [173.0, 167.0], [200.0, 167.0]],
    },
    RunLine {
        key: "champion",
        team: "Tide",
        points: [[334.0, 129.0], [360.0, 129.0], [360.0, 148.0], [386.0, 148.0]],
    },
];

/// A team in one of the matches: what a click on its box picks.
#[derive(Clone, Copy)]
pub struct CupTeam {
    match_index: usize,
    name: &'static str,
}

struct TeamBox {
    /// The arena, the team and a number, as Tide has two boxes that name the final's arena.
    id: String,
    team: CupTeam,
    /// The winner's box has none.
    wins: Option<u8>,
    corner: [f32; 2],
}

const BOX_HEIGHT: f32 = 38.0;

/// The draw, and under it the match the user picked.
#[component]
pub struct CupDraw {
    picked_team: State<Option<CupTeam>>,
}

impl Component for CupDraw {
    fn view(&self) -> View {
        let mut cup = drawing(round_names());
        for line in &RUN_LINES {
            cup = cup.area(line.key, |area| self.run_line(area, line));
        }
        for team_box in &team_boxes() {
            cup = cup.area(&team_box.id, |area| self.team_box(area, team_box));
        }
        let cup = cup.ratio(500.0 / 278.0).width(share(1.0)).max_width(850.0);
        let picked = self.picked_team.get();
        let result = picked.map(|team| result_card(&CUP_MATCHES[team.match_index]));
        page(
            "Winter Cup",
            "Hover a team to trace its run. Select a match for the result.",
            (cup, result),
        )
        .max_width(882.0)
    }
}

impl CupDraw {
    fn run_line(&self, area: Area, line: &RunLine) -> Area {
        let [start, corners @ ..] = line.points;
        area.path(path(start).lines(corners))
            .edge(2.0, Color::Line)
            .when(self.is_picked_team(line.team), |look| look.edge(2.5, BLUE))
            .when(anywhere(line.team, Hover), |look| look.edge(3.0, BLUE))
    }

    fn team_box(&self, area: Area, team_box: &TeamBox) -> Area {
        let team = team_box.team;
        let [left, top] = team_box.corner;
        let mut words =
            Drawing::default().text([left + 10.0, top + 8.0], team.name, 18.0, Color::Text);
        if let Some(wins) = team_box.wins {
            words = words.text([left + 105.0, top + 8.0], wins.to_string(), 18.0, Color::Muted);
        }
        let width = if team_box.wins.is_some() { 134.0 } else { 104.0 };
        area.rect(team_box.corner, [width, BOX_HEIGHT])
            .fill(Color::Surface)
            .corners(Corners::Control)
            .draws(words)
            .named(&team_box.id)
            .group(team.name)
            .when(self.is_picked_team(team.name), |look| look.fill(BLUE.faded(0.14)))
            .when(anywhere(team.name, Hover), |look| look.fill(BLUE.faded(0.18)).edge(1.5, BLUE))
            .on_click(Self::show_cup_match.with(team))
    }

    fn is_picked_team(&self, name: &str) -> bool {
        self.picked_team.get().is_some_and(|team| team.name == name)
    }

    fn show_cup_match(&self, team: CupTeam) {
        self.picked_team.set(Some(team));
    }

    fn close_cup_match(&self) {
        self.picked_team.set(None);
    }
}

fn round_names() -> Drawing {
    Drawing::new(500.0, 278.0)
        .text([12.0, 8.0], "Semi-finals", 15.0, Color::Muted)
        .text([200.0, 8.0], "Final", 15.0, Color::Muted)
        .text([386.0, 8.0], "Winner", 15.0, Color::Muted)
}

/// Two boxes for each match, the lower one for the away team, and one for the winner of the cup.
fn team_boxes() -> Vec<TeamBox> {
    let mut boxes = Vec::new();
    for (match_index, cup_match) in CUP_MATCHES.iter().enumerate() {
        let CupMatch { arena, home, home_wins, away, away_wins, corner } = *cup_match;
        let [left, top] = corner;
        boxes.push(TeamBox {
            id: format!("{arena} {home} {match_index}"),
            team: CupTeam { match_index, name: home },
            wins: Some(home_wins),
            corner: [left, top],
        });
        boxes.push(TeamBox {
            id: format!("{arena} {away} {match_index}"),
            team: CupTeam { match_index, name: away },
            wins: Some(away_wins),
            corner: [left, top + BOX_HEIGHT],
        });
    }
    boxes.push(TeamBox {
        id: "Harbour Tide 3".to_owned(),
        team: CupTeam { match_index: FINAL, name: "Tide" },
        wins: None,
        corner: [386.0, 129.0],
    });
    boxes
}

fn result_card(cup_match: &CupMatch) -> View {
    let CupMatch { arena, home, home_wins, away, away_wins, .. } = cup_match;
    let close = button("Close").quiet().on_click(CupDraw::close_cup_match);
    card((
        row((heading(*arena), spacer(), close)),
        label(format!("{home}   {home_wins} – {away_wins}   {away}")),
        small("Best of three").muted(),
    ))
}

#[cfg(test)]
mod tests {
    use backspin::prelude::*;
    use backspin::test::TestApp;

    use crate::{MatchDay, shots};

    #[test]
    fn follow_the_winner_and_open_the_final() {
        let mut app = TestApp::<MatchDay>::new();
        let mut page = app.page("bracket");
        page.hovers("Harbour Tide 2").shot("cup-hover");
        page.by_hand("Harbour Tide 2", Click);
        assert!(page.sees("Tide   2 – 0   Kiln"));
        shots(&mut page, "cup");
        page.click("Close");
        assert!(!page.sees("Best of three"));
    }
}

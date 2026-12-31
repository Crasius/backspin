//! The wall of matches: rows that are picked with Ctrl+click and opened with a click or Enter.
//! A button shows `within` its row. An opened match is two `table`s with a bar per player.
#![expect(clippy::cast_precision_loss, reason = "damage is a few thousand")]

use backspin::prelude::*;

use crate::{BLUE, GOLD, page};

struct PlayedMatch {
    hero: &'static str,
    arena: &'static str,
    rounds_won: u8,
    rounds_lost: u8,
}

const MATCHES: [PlayedMatch; 5] = [
    PlayedMatch { hero: "Kite", arena: "Harbour", rounds_won: 13, rounds_lost: 9 },
    PlayedMatch { hero: "Vale", arena: "Overpass", rounds_won: 8, rounds_lost: 13 },
    PlayedMatch { hero: "Finch", arena: "Reservoir", rounds_won: 13, rounds_lost: 5 },
    PlayedMatch { hero: "Reed", arena: "Summit", rounds_won: 13, rounds_lost: 11 },
    PlayedMatch { hero: "Mica", arena: "Gardens", rounds_won: 10, rounds_lost: 13 },
];

/// The width of a full damage bar.
const MOST_DAMAGE: f32 = 3200.0;

/// The wall of matches, or the one the user opened.
#[component]
pub struct Matches {
    /// The user wants to see a round in this arena.
    on_replay: Output<&'static str>,
    /// A match is known by its place in the data.
    picked: State<Vec<usize>>,
    opened: State<Option<usize>>,
}

impl Component for Matches {
    fn view(&self) -> View {
        match self.opened.get() {
            Some(match_index) => opened_match_page(match_index),
            None => self.match_wall(),
        }
    }
}

impl Matches {
    fn match_wall(&self) -> View {
        let picked_count = self.picked.get().len();
        let rows = (0..MATCHES.len()).map(|match_index| self.match_row(match_index));
        page(
            "Matches",
            format!("{picked_count} selected   ·   Ctrl + click to select several"),
            scroll(rows).gap(10.0),
        )
    }

    fn match_row(&self, match_index: usize) -> View {
        let PlayedMatch { hero, arena, .. } = MATCHES[match_index];
        let hero_and_arena = column((label(hero), small(arena).muted())).gap(2.0);
        let who_and_score =
            row((kit::avatar(hero, None), hero_and_arena.grow(), result(&MATCHES[match_index])));
        let play = button("Play")
            .icon(Icon::PLAY)
            .quiet()
            .on_click(Self::replay.with(arena))
            .hidden()
            .when(within(hero, Hover | FocusWithin), Painted::shown);
        let items_and_play = row((loadout(match_index), spacer(), play));
        row((who_and_score.grow(), items_and_play))
            .gap(24.0)
            .group(hero)
            .named(hero)
            .when(narrow(670.0), |look| look.down().gap(8.0))
            .pad(12.0)
            .corners(Corners::Card)
            .fill(Color::Surface)
            .selected(self.picked.get().contains(&match_index))
            .when(Selected, |look| look.edge(2.0, BLUE))
            .when(Hover, |look| look.fill([Color::Surface, Color::HOVER]))
            .on(Click.ctrl(), Self::toggle_match.with(match_index))
            .on(Click, Self::open_match.with(match_index))
            .on(Key::ENTER, Self::open_match.with(match_index))
    }

    fn toggle_match(&self, match_index: usize) {
        self.picked.update(|picked| {
            if picked.contains(&match_index) {
                picked.retain(|picked_index| *picked_index != match_index);
            } else {
                picked.push(match_index);
            }
        });
    }

    fn open_match(&self, match_index: usize) {
        self.opened.set(Some(match_index));
    }

    fn close_match(&self) {
        self.opened.set(None);
    }

    fn replay(&self, arena: &'static str) {
        self.on_replay.send(arena);
    }
}

fn result(played: &PlayedMatch) -> View {
    let outcome = if played.rounds_won > played.rounds_lost {
        label("Victory").tone(Tone::Good)
    } else {
        label("Defeat").tone(Tone::Bad)
    };
    let score = text(format!("{} – {}", played.rounds_won, played.rounds_lost));
    row((outcome, score.number().strong())).gap(14.0)
}

/// Six items, in another order and other colours for each match.
fn loadout(match_index: usize) -> View {
    let mut items =
        [Icon::LIGHTNING, Icon::TARGET, Icon::FIRE, Icon::FIRST_AID, Icon::STAR, Icon::CROSSHAIR];
    items.rotate_left(match_index);
    let slots = items.into_iter().enumerate().map(|(slot, item_icon)| {
        let color = [BLUE, GOLD, Color::Muted][(match_index + slot) % 3];
        icon(item_icon)
            .size(26.0)
            .ink(color)
            .pad(4.0)
            .fill(color.faded(0.10))
            .corners(Corners::Control)
    });
    row(slots).gap(5.0)
}

fn opened_match_page(match_index: usize) -> View {
    let PlayedMatch { hero, arena, rounds_won, rounds_lost } = MATCHES[match_index];
    let tide = [hero, "Wren", "Sable", "Ash", "Lux"];
    let kiln = ["Nox", "Elm", "Vega", "Fern", "Iris"];
    let teams =
        [team_card("Tide", tide, BLUE, match_index), team_card("Kiln", kiln, GOLD, match_index)];
    let back = button("Matches").icon(Icon::ARROW_LEFT).quiet().on_click(Matches::close_match);
    page(
        arena,
        format!("Tide   {rounds_won} – {rounds_lost}   Kiln"),
        (back, grid(1, teams).cells_from(420.0)),
    )
}

fn team_card(team: &str, players: [&str; 5], color: Color, match_index: usize) -> View {
    let rows = players.iter().enumerate().map(|(position, player)| {
        // Made up, and the same each time.
        let varied = position * 673 + match_index * 431 + team.len() * 201 + player.len() * 257;
        damage_row(player, 1100 + varied % 2100, color)
    });
    let columns = [Column::Points(70.0), Column::Share(1.0), Column::Points(54.0)];
    card((row((heading(team).ink(color), spacer(), small("Damage"))), table(rows).columns(columns)))
}

fn damage_row(player: &str, damage: usize, color: Color) -> View {
    let bar = column(())
        .height(7.0)
        .width(share(damage as f32 / MOST_DAMAGE))
        .fill(color)
        .corners(Corners::Round);
    let bar_on_track = column(bar).fill(Color::Line).corners(Corners::Round);
    row((label(player), bar_on_track, text(damage.to_string()).number())).pad(Pads::of(0.0, 6.0))
}

#[cfg(test)]
mod tests {
    use backspin::prelude::*;
    use backspin::test::TestApp;

    use crate::{MatchDay, shots};

    #[test]
    fn choose_two_then_open_one() {
        let mut app = TestApp::<MatchDay>::new();
        let mut page = app.page("matches");
        assert!(!page.sees("Play"));
        page.hovers("Kite").by_hand("Kite", Click.ctrl()).by_hand("Finch", Click.ctrl());
        assert!(page.sees("Play") && page.sees("2 selected"));
        shots(&mut page, "matches");
        page.hovers("Finch").click_in("Finch", "Play");
        page.focuses("Finch").by_hand("Finch", Key::ENTER);
        assert!(page.sees("Reservoir") && page.sees("Damage") && page.sees("Iris"));
        shots(&mut page, "teams");
        page.click("Matches").click("Kite");
        assert!(page.sees("Harbour") && page.sees("Damage"));
        assert!(app.page("radar").sees("Reservoir"));
    }
}

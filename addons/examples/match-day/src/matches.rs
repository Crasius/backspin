//! The wall of matches: rows that are picked with Ctrl+click and opened with a click or Enter.
//! A button shows `within` its row. An opened match is two `table`s with a bar per player.
#![expect(clippy::cast_precision_loss, reason = "damage is a few thousand")]

use backspin::prelude::*;

use crate::{BLUE, GOLD, MatchDay, page};

const GAMES: [(&str, &str, u8, u8); 5] = [
    ("Kite", "Harbour", 13, 9),
    ("Vale", "Overpass", 8, 13),
    ("Finch", "Reservoir", 13, 5),
    ("Reed", "Summit", 13, 11),
    ("Mica", "Gardens", 10, 13),
];

fn loadout(i: usize) -> View {
    let mut items =
        [Icon::LIGHTNING, Icon::TARGET, Icon::FIRE, Icon::FIRST_AID, Icon::STAR, Icon::CROSSHAIR];
    items.rotate_left(i);
    let slots = items.into_iter().enumerate().map(|(j, item)| {
        let tone = [BLUE, GOLD, Color::Muted][(i + j) % 3];
        icon(item).size(26.0).ink(tone).pad(4.0).fill(tone.faded(0.10)).corners(Corners::Control)
    });
    row(slots.collect::<Vec<_>>()).gap(5.0)
}

impl MatchDay {
    pub fn matches(&self) -> View {
        let chosen = self.picked.get();
        let Some(i) = self.opened.get() else {
            let cards = GAMES.iter().enumerate().map(|(i, &(hero, map, a, b))| {
                let (result, tone) =
                    if a > b { ("Victory", Tone::Good) } else { ("Defeat", Tone::Bad) };
                let play = button("Play")
                    .icon(Icon::PLAY)
                    .quiet()
                    .on_click(Self::play.with(map))
                    .hidden()
                    .when(within(hero, Hover | FocusWithin), Painted::shown);
                let name = column((label(hero), small(map).muted())).gap(2.0).grow();
                let score =
                    row((label(result).tone(tone), text(format!("{a} – {b}")).number().strong()))
                        .gap(14.0);
                let first = row((kit::avatar(hero, None), name, score)).grow();
                let last = row((loadout(i), spacer(), play));
                row((first, last))
                    .gap(24.0)
                    .group(hero)
                    .named(hero)
                    .when(narrow(670.0), |v| v.down().gap(8.0))
                    .pad(12.0)
                    .corners(Corners::Card)
                    .fill(Color::Surface)
                    .selected(chosen.contains(&i))
                    .when(Selected, |v| v.edge(2.0, BLUE))
                    .when(Hover, |v| v.fill([Color::Surface, Color::HOVER]))
                    .on(Click.ctrl(), Self::pick_match.with(i))
                    .on(Click, Self::open_match.with(i))
                    .on(Key::ENTER, Self::open_match.with(i))
            });
            return page(
                "Matches",
                format!("{} selected   ·   Ctrl + click to select several", chosen.len()),
                scroll(cards.collect::<Vec<_>>()).gap(10.0),
            );
        };
        let (hero, map, a, b) = GAMES[i];
        let teams = [
            ("Tide", [hero, "Wren", "Sable", "Ash", "Lux"], BLUE),
            ("Kiln", ["Nox", "Elm", "Vega", "Fern", "Iris"], GOLD),
        ];
        let boards = teams.map(|(team, names, tone)| {
            let rows = names.iter().enumerate().map(|(j, &name)| {
                let damage =
                    1100 + (j * 673 + i * 431 + team.len() * 201 + name.len() * 257) % 2100;
                let bar = column(())
                    .height(7.0)
                    .width(share(damage as f32 / 3200.0))
                    .fill(tone)
                    .corners(Corners::Round);
                row((
                    label(name),
                    column(bar).fill(Color::Line).corners(Corners::Round),
                    text(damage.to_string()).number(),
                ))
                .pad(Pads::of(0.0, 6.0))
            });
            let fields = [Column::Points(70.0), Column::Share(1.0), Column::Points(54.0)];
            card((
                row((heading(team).ink(tone), spacer(), small("Damage"))),
                table(rows.collect::<Vec<_>>()).columns(fields),
            ))
        });
        page(
            map,
            format!("Tide   {a} – {b}   Kiln"),
            (
                button("Matches").icon(Icon::ARROW_LEFT).quiet().on_click(Self::back),
                grid(1, boards).cells_from(420.0),
            ),
        )
    }

    fn pick_match(&self, i: usize) {
        self.picked.update(|set| {
            if set.contains(&i) {
                set.retain(|&other| other != i);
            } else {
                set.push(i);
            }
        });
    }

    fn play(&self, map: &'static str) {
        self.replay.set(Some(map));
        self.playing.set(true);
        app::open_page("radar");
    }
    fn open_match(&self, i: usize) {
        self.opened.set(Some(i));
    }
    fn back(&self) {
        self.opened.set(None);
    }
}

#[cfg(test)]
mod tests {
    use backspin::prelude::*;
    use backspin::test::TestApp;

    use crate::{MatchDay, shots};

    #[test]
    fn choose_two_then_open_one() {
        let mut app = TestApp::<MatchDay>::new();
        let mut p = app.page("matches");
        assert!(!p.sees("Play"));
        p.hovers("Kite").by_hand("Kite", Click.ctrl()).by_hand("Finch", Click.ctrl());
        assert!(p.sees("Play") && p.sees("2 selected"));
        shots(&mut p, "matches");
        p.hovers("Finch").click_in("Finch", "Play");
        p.focuses("Finch").by_hand("Finch", Key::ENTER);
        assert!(p.sees("Reservoir") && p.sees("Damage") && p.sees("Iris"));
        shots(&mut p, "teams");
        p.click("Matches").click("Kite");
        assert!(p.sees("Harbour") && p.sees("Damage"));
        assert!(app.page("radar").sees("Reservoir"));
    }
}

//! Five thousand players in a `list`, which makes only the rows in view.
//! Its `head` sorts by the column that is clicked.

use backspin::prelude::*;

use crate::{BLUE, MatchDay, page};

const HEADERS: [&str; 5] = ["Rank", "Player", "Wins", "Damage", "Rating"];

fn stats(id: u32) -> [u32; 5] {
    [id, id * 8191 % 5000, 15 + id * 173 % 186, 520 + id * 149 % 3200, 1000 + (5000 - id) * 3 / 4]
}

fn name(code: u32) -> String {
    let base = ["Ash", "Cove", "Elm", "Ivy", "Lark", "Nox", "Rush", "Sky", "Vale", "Wren"];
    format!("{} {:03}", base[(code / 500) as usize], code % 500)
}

fn line(cells: [View; 5]) -> View {
    let [rank, player, wins, damage, rating] = cells;
    let extra = |own: View| own.width(116.0).when(narrow(680.0), Roomed::gone);
    row((rank.width(62.0), player.grow(), extra(wins), extra(damage), rating.width(82.0)))
        .gap(8.0)
        .pad(Pads::of(10.0, 6.0))
        .height(40.0)
}

impl MatchDay {
    pub fn players(&self) -> View {
        let (col, desc) = self.sort.get();
        let mut ids: Vec<_> = (1..=5000).collect();
        ids.sort_by_key(|&id| stats(id)[col]);
        if desc {
            ids.reverse();
        }
        let head = line(std::array::from_fn(|i| {
            let title = HEADERS[i];
            let sort = (col == i).then(|| {
                icon(if desc { Icon::ARROW_DOWN } else { Icon::ARROW_UP }).size(13.0).ink(BLUE)
            });
            row((small(title).strong(), sort))
                .named(title)
                .gap(3.0)
                .pad(0.0)
                .when(Hover, |v| v.ink(BLUE))
                .on_click(Self::order.with(i))
                .on(Key::ENTER, Self::order.with(i))
        }));
        let picked = self.player.get();
        let body = list(ids.len(), 40.0, |i| {
            let id = ids[i];
            let [rank, code, wins, dmg, rating] = stats(id);
            let name = name(code);
            let number = |value: u32| text(value.to_string()).number();
            line([
                number(rank).muted(),
                label(&name),
                number(wins),
                number(dmg),
                number(rating).strong(),
            ])
            .named(&name)
            .selected(picked == Some(id))
            .on_click(Self::choose_player.with(id))
            .when(Hover, |v| v.fill(Color::HOVER))
            .when(Selected, |v| v.fill(BLUE.faded(0.13)))
        });
        let info = picked.map_or_else(
            || "Select a player".to_string(),
            |id| {
                let [_, code, w, d, _] = stats(id);
                format!("{}   ·   {w} wins   ·   {d} damage", name(code))
            },
        );
        page("Players", format!("5,000 players   ·   {info}"), body.head(head))
    }

    fn order(&self, i: usize) {
        self.sort.update(|(col, desc)| {
            *desc = if *col == i { !*desc } else { i >= 2 };
            *col = i;
        });
    }
    fn choose_player(&self, id: u32) {
        self.player.set(Some(id));
    }
}

#[cfg(test)]
mod tests {
    use backspin::test::TestApp;

    use crate::{MatchDay, shots};

    #[test]
    fn sort_both_ways_and_retain_the_selection() {
        let mut app = TestApp::<MatchDay>::new();
        let mut p = app.page("players");
        p.click("Player").click("Ash 000");
        assert!(p.sees("Ash 000   ·"));
        p.click("Player");
        assert!(p.sees("Wren 499") && p.sees("Ash 000   ·"));
        p.click("Rating").click("Rush 191");
        assert!(p.sees("188 wins"));
        shots(&mut p, "players");
    }
}

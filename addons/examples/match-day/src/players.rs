//! Five thousand players in a `list`, which makes only the rows in view.
//! Its `head` sorts by the column that is clicked.

use backspin::prelude::*;

use crate::{BLUE, page};

const PLAYER_COUNT: u32 = 5000;
const ROW_HEIGHT: f32 = 40.0;
const HEADERS: [&str; 5] = ["Rank", "Player", "Wins", "Damage", "Rating"];

/// Which column the players are sorted by, and which way.
#[derive(Clone, Copy, Default)]
pub struct PlayerOrder {
    column: usize,
    is_descending: bool,
}

/// All players. The user can sort them and pick one.
#[component]
pub struct Players {
    order: State<PlayerOrder>,
    picked_player: State<Option<u32>>,
}

impl Component for Players {
    fn view(&self) -> View {
        let order = self.order.get();
        let mut ids: Vec<u32> = (1..=PLAYER_COUNT).collect();
        ids.sort_by_key(|id| stats(*id)[order.column]);
        if order.is_descending {
            ids.reverse();
        }
        let players = list(ids.len(), ROW_HEIGHT, |position| self.player_row(ids[position]));
        let header = table_row(std::array::from_fn(|column| self.header_cell(column)));
        let picked = match self.picked_player.get() {
            Some(id) => summary(id),
            None => "Select a player".to_owned(),
        };
        page("Players", format!("5,000 players   ·   {picked}"), players.head(header))
    }
}

impl Players {
    fn header_cell(&self, column: usize) -> View {
        let title = HEADERS[column];
        let order = self.order.get();
        let arrow = if order.is_descending { Icon::ARROW_DOWN } else { Icon::ARROW_UP };
        let sort_mark = (column == order.column).then(|| icon(arrow).size(13.0).ink(BLUE));
        row((small(title).strong(), sort_mark))
            .named(title)
            .gap(3.0)
            .pad(0.0)
            .when(Hover, |look| look.ink(BLUE))
            .on_click(Self::sort_players_by.with(column))
            .on(Key::ENTER, Self::sort_players_by.with(column))
    }

    fn player_row(&self, id: u32) -> View {
        let [rank, name_code, wins, damage, rating] = stats(id);
        let name = player_name(name_code);
        table_row([
            number_cell(rank).muted(),
            label(&name),
            number_cell(wins),
            number_cell(damage),
            number_cell(rating).strong(),
        ])
        .named(&name)
        .selected(self.picked_player.get() == Some(id))
        .on_click(Self::pick_player.with(id))
        .when(Hover, |look| look.fill(Color::HOVER))
        .when(Selected, |look| look.fill(BLUE.faded(0.13)))
    }

    /// A second click on the same column turns the order around.
    fn sort_players_by(&self, column: usize) {
        self.order.update(|order| {
            // Of wins, damage and rating the highest comes first.
            let starts_descending = column >= 2;
            let is_same_column = column == order.column;
            order.is_descending =
                if is_same_column { !order.is_descending } else { starts_descending };
            order.column = column;
        });
    }

    fn pick_player(&self, id: u32) {
        self.picked_player.set(Some(id));
    }
}

/// A row of the table, or its head. The wins and the damage go where there is little room.
fn table_row([rank, player, wins, damage, rating]: [View; 5]) -> View {
    let hide_when_narrow = |cell: View| cell.width(116.0).when(narrow(680.0), Roomed::gone);
    row((
        rank.width(62.0),
        player.grow(),
        hide_when_narrow(wins),
        hide_when_narrow(damage),
        rating.width(82.0),
    ))
    .gap(8.0)
    .pad(Pads::of(10.0, 6.0))
    .height(ROW_HEIGHT)
}

fn number_cell(number: u32) -> View {
    text(number.to_string()).number()
}

fn summary(id: u32) -> String {
    let [_, name_code, wins, damage, _] = stats(id);
    format!("{}   ·   {wins} wins   ·   {damage} damage", player_name(name_code))
}

/// A made-up player, a number for each column. The name is a number too, so that it can be sorted.
fn stats(id: u32) -> [u32; 5] {
    let rank = id;
    let name_code = id * 8191 % PLAYER_COUNT;
    let wins = 15 + id * 173 % 186;
    let damage = 520 + id * 149 % 3200;
    let rating = 1000 + (PLAYER_COUNT - id) * 3 / 4;
    [rank, name_code, wins, damage, rating]
}

/// Ten names with five hundred numbers each, `Ash 000` to `Wren 499`.
fn player_name(name_code: u32) -> String {
    const FIRST_NAMES: [&str; 10] =
        ["Ash", "Cove", "Elm", "Ivy", "Lark", "Nox", "Rush", "Sky", "Vale", "Wren"];
    let first_name = FIRST_NAMES[(name_code / 500) as usize];
    format!("{first_name} {:03}", name_code % 500)
}

#[cfg(test)]
mod tests {
    use backspin::test::TestApp;

    use crate::{MatchDay, shots};

    #[test]
    fn sort_both_ways_and_retain_the_selection() {
        let mut app = TestApp::<MatchDay>::new();
        let mut page = app.page("players");
        page.click("Player").click("Ash 000");
        assert!(page.sees("Ash 000   ·"));
        page.click("Player");
        assert!(page.sees("Wren 499") && page.sees("Ash 000   ·"));
        page.click("Rating").click("Rush 191");
        assert!(page.sees("188 wins"));
        shots(&mut page, "players");
    }
}

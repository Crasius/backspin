//! Cards to fold and drag into another order, on a page and in the panel beside the player.
//! Shows `drags`, `takes_order` and the kit's `shares`, `spark`, `feed` and `stat`.

use backspin::prelude::*;

use crate::{BLUE, GOLD, MatchDay, gold, page};

const CARDS: [&str; 6] =
    ["Record", "Damage", "Team gold", "Recent clips", "Highlights", "Accuracy"];

#[derive(Clone)]
pub struct Layout {
    order: Vec<usize>,
    folded: [bool; 6],
}

impl Default for Layout {
    fn default() -> Self {
        Self { order: (0..6).collect(), folded: [false; 6] }
    }
}

fn contents(i: usize) -> View {
    match i {
        0 => column((
            stat("60%", "Win rate"),
            kit::shares([("Wins", 3., Tone::Good), ("Losses", 2., Tone::Bad)]),
        )),
        1 => column((
            stat("2,148", "Average per match"),
            kit::spark([1530., 2410., 1880., 2270., 2650.]),
        )),
        2 => column((stat("61k", "Tide"), kit::spark(gold::TIDE.map(f32::from)).ink(GOLD))),
        3 => column((
            row((icon(Icon::FILM_STRIP), label("Bridge defence"), spacer(), small("0:42"))),
            row((icon(Icon::FILM_STRIP), label("Final push"), spacer(), small("0:26"))),
        )),
        4 => kit::feed([
            kit::happened("04:15", "First pick"),
            kit::happened("18:52", "Triple kill").tone(Tone::Good),
        ]),
        _ => column((stat("47%", "Shots landed"), progress(0.47))),
    }
}

impl MatchDay {
    pub fn dashboard(&self) -> View {
        page(
            "Match day",
            "Last five matches   ·   Drag cards to reorder",
            scroll(self.cards(false)),
        )
    }
    pub fn panel(&self, _: &Clip) -> View {
        column((heading("Harbour"), small("Tide   13 – 9   Kiln").muted(), self.cards(true)))
            .pad(10.)
            .fill(Color::GROUND)
    }
    fn cards(&self, panel: bool) -> View {
        let layout = self.layout.get();
        let visible = layout.order.iter().copied().filter(|&i| !panel || matches!(i, 2..=4));
        let cards = visible
            .map(|i| {
                let title = CARDS[i];
                let folded = layout.folded[i];
                let caret =
                    icon(if folded { Icon::CARET_RIGHT } else { Icon::CARET_DOWN }).size(14.);
                let head = row((caret, heading(title), spacer(), icon(Icon::DOTS_THREE).muted()));
                let toggle =
                    pressable(format!("Toggle {title}"), head).on_click(Self::fold.with(i));
                card((toggle, (!folded).then(|| contents(i))))
                    .key(title)
                    .named(title)
                    .drags(title)
                    .drags_as(chip(title))
                    .takes_order("Move here", Self::reorder.with(i))
                    .when(folded, |v| v.max_height(60.))
                    .when(DropOver, |v| v.edge(2., BLUE))
                    .gap(14.)
            })
            .collect::<Vec<_>>();
        if panel {
            column(cards)
        } else {
            grid(1, cards).cells_from(310.).gap(14.).max_width(1100.)
        }
    }
    fn fold(&self, i: usize) {
        self.layout.update(|l| l.folded[i] = !l.folded[i]);
    }
    fn reorder(&self, target: usize, drag: Carried) {
        self.layout.update(|l| {
            let Some(from) = l.order.iter().position(|&n| CARDS[n] == drag.item) else { return };
            if l.order[from] == target {
                return;
            }
            let item = l.order.remove(from);
            let at = l.order.iter().position(|&n| n == target).expect("a visible destination");
            l.order.insert(at + usize::from(drag.spot == Spot::After), item);
        });
    }
}

#[cfg(test)]
mod tests {
    use backspin::prelude::*;
    use backspin::test::TestApp;

    use crate::{MatchDay, shots};

    #[test]
    fn rearrange_cards_and_read_the_player_panel() {
        let mut app = TestApp::<MatchDay>::new();
        let mut p = app.page("dashboard");
        p.click("Toggle Damage");
        assert!(!p.sees("Average per match"));
        p.drag("Highlights", Spot::Before, "Record").unwrap();
        let words = p.text();
        assert!(words.find("First pick").unwrap() < words.find("Win rate").unwrap());
        p.sized(760., 760.).shot("dashboard-medium");
        p.click("Toggle Damage");
        shots(&mut p, "dashboard");
        let id = app.clip(backspin::test::clip("harbour"));
        let mut side = app.player_panel(id);
        assert!(side.sees("First pick") && !side.sees("Win rate"));
        side.sized(380., 760.).shot("dashboard-panel");
    }
}

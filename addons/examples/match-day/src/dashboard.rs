//! Cards to fold and drag into another order, on a page and in the panel beside the player.
//! Shows `drags`, `takes_order` and the kit's `shares`, `spark`, `feed` and `stat`.

use backspin::prelude::*;

use crate::{BLUE, GOLD, MatchDay, gold, page};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Topic {
    Record,
    Damage,
    TeamGold,
    RecentClips,
    Highlights,
    Accuracy,
}

impl Topic {
    const fn title(self) -> &'static str {
        match self {
            Self::Record => "Record",
            Self::Damage => "Damage",
            Self::TeamGold => "Team gold",
            Self::RecentClips => "Recent clips",
            Self::Highlights => "Highlights",
            Self::Accuracy => "Accuracy",
        }
    }

    /// Whether it is about the match of a clip, and so stands beside the player too.
    const fn is_about_one_match(self) -> bool {
        matches!(self, Self::TeamGold | Self::RecentClips | Self::Highlights)
    }
}

#[derive(Clone, Copy)]
struct DashboardCard {
    topic: Topic,
    is_folded: bool,
}

/// All cards, in the order the user gave them.
#[derive(Clone)]
pub struct Cards(Vec<DashboardCard>);

impl Default for Cards {
    fn default() -> Self {
        let topics = [
            Topic::Record,
            Topic::Damage,
            Topic::TeamGold,
            Topic::RecentClips,
            Topic::Highlights,
            Topic::Accuracy,
        ];
        Self(topics.map(|topic| DashboardCard { topic, is_folded: false }).into())
    }
}

impl MatchDay {
    pub fn dashboard(&self) -> View {
        let Cards(cards) = self.dashboard_cards.get();
        let cards = cards.into_iter().map(dashboard_card);
        page(
            "Match day",
            "Last five matches   ·   Drag cards to reorder",
            scroll(grid(1, cards).cells_from(310.0).gap(14.0).max_width(1100.0)),
        )
    }

    pub fn panel(&self, _clip: &Clip) -> View {
        let Cards(mut cards) = self.dashboard_cards.get();
        cards.retain(|card| card.topic.is_about_one_match());
        let cards = column(cards.into_iter().map(dashboard_card));
        column((heading("Harbour"), small("Tide   13 – 9   Kiln").muted(), cards))
            .pad(10.0)
            .fill(Color::GROUND)
    }

    fn fold_or_unfold(&self, topic: Topic) {
        self.dashboard_cards.update(|Cards(cards)| {
            if let Some(card) = cards.iter_mut().find(|card| card.topic == topic) {
                card.is_folded = !card.is_folded;
            }
        });
    }

    fn move_card_beside(&self, target: Topic, carried: Carried) {
        self.dashboard_cards.update(|Cards(cards)| {
            let position = cards.iter().position(|card| card.topic.title() == carried.item);
            let Some(old_position) = position else { return };
            if cards[old_position].topic == target {
                return;
            }
            let moved_card = cards.remove(old_position);
            let target_position =
                cards.iter().position(|card| card.topic == target).expect("a visible destination");
            let is_after = carried.spot == Spot::After;
            cards.insert(target_position + usize::from(is_after), moved_card);
        });
    }
}

fn dashboard_card(DashboardCard { topic, is_folded }: DashboardCard) -> View {
    let title = topic.title();
    let caret = icon(if is_folded { Icon::CARET_RIGHT } else { Icon::CARET_DOWN }).size(14.0);
    let grip = icon(Icon::DOTS_THREE).muted();
    let header = pressable(format!("Toggle {title}"), row((caret, heading(title), spacer(), grip)))
        .on_click(MatchDay::fold_or_unfold.with(topic));
    card((header, (!is_folded).then(|| topic_content(topic))))
        .key(title)
        .named(title)
        .drags(title)
        .drags_as(chip(title))
        .takes_order("Move here", MatchDay::move_card_beside.with(topic))
        .when(is_folded, |look| look.max_height(60.0))
        .when(DropOver, |look| look.edge(2.0, BLUE))
        .gap(14.0)
}

fn topic_content(topic: Topic) -> View {
    match topic {
        Topic::Record => column((
            stat("60%", "Win rate"),
            kit::shares([("Wins", 3.0, Tone::Good), ("Losses", 2.0, Tone::Bad)]),
        )),
        Topic::Damage => column((
            stat("2,148", "Average per match"),
            kit::spark([1530.0, 2410.0, 1880.0, 2270.0, 2650.0]),
        )),
        Topic::TeamGold => {
            column((stat("61k", "Tide"), kit::spark(gold::TIDE.map(f32::from)).ink(GOLD)))
        }
        Topic::RecentClips => {
            column((clip_line("Bridge defence", "0:42"), clip_line("Final push", "0:26")))
        }
        Topic::Highlights => kit::feed([
            kit::happened("04:15", "First pick"),
            kit::happened("18:52", "Triple kill").tone(Tone::Good),
        ]),
        Topic::Accuracy => column((stat("47%", "Shots landed"), progress(0.47))),
    }
}

fn clip_line(title: &str, length: &str) -> View {
    row((icon(Icon::FILM_STRIP), label(title), spacer(), small(length)))
}

#[cfg(test)]
mod tests {
    use backspin::prelude::*;
    use backspin::test::TestApp;

    use crate::{MatchDay, shots};

    #[test]
    fn rearrange_cards_and_read_the_player_panel() {
        let mut app = TestApp::<MatchDay>::new();
        let mut page = app.page("dashboard");
        page.click("Toggle Damage");
        assert!(!page.sees("Average per match"));
        page.drag("Highlights", Spot::Before, "Record").unwrap();
        let words = page.text();
        assert!(words.find("First pick").unwrap() < words.find("Win rate").unwrap());
        page.sized(760., 760.).shot("dashboard-medium");
        page.click("Toggle Damage");
        shots(&mut page, "dashboard");
        let id = app.clip(backspin::test::clip("harbour"));
        let mut side = app.player_panel(id);
        assert!(side.sees("First pick") && !side.sees("Win rate"));
        side.sized(380., 760.).shot("dashboard-panel");
    }
}

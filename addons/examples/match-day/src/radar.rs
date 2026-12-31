//! A round played back from above. A `clock` moves the players `along` their ways, `trim`
//! draws the trails behind them, and a `range` over the clock winds it.
#![expect(clippy::cast_precision_loss, reason = "ten players in five lanes")]

use backspin::prelude::*;

use crate::{BLUE, GOLD, heat, page};

const PLAYERS_PER_TEAM: usize = 5;

struct Player {
    team: &'static str,
    color: Color,
    number: usize,
    /// The points the player walks through.
    route: [[f32; 2]; 5],
}

/// The round in one arena. The user can stop it and wind it.
#[component]
pub struct RoundReplay {
    arena: &'static str,
    is_playing: Binding<bool>,
    hides_trails: State<bool>,
}

impl Component for RoundReplay {
    fn view(&self) -> View {
        let is_playing = self.is_playing.get();
        let round = clock("round", secs(30)).runs(is_playing).repeats();

        let (play_word, play_icon) =
            if is_playing { ("Pause", Icon::PAUSE) } else { ("Play", Icon::PLAY) };
        let play_button = button(play_word)
            .icon(play_icon)
            .room_for(["Pause"])
            .on_click(Self::play_or_pause_round);
        let controls =
            row((play_button, small("0:00"), replay_slider(&round).grow(), small("0:30")));

        page(
            "Round replay",
            format!("{}   ·   Opening 30 seconds", self.arena),
            (self.replay_legend(), self.replay_map(&round), controls),
        )
        .max_width(912.0)
    }
}

impl RoundReplay {
    fn replay_legend(&self) -> View {
        let words = if self.hides_trails.get() { "Show trails" } else { "Hide trails" };
        let trails_button = button(words).quiet().on_click(Self::show_or_hide_trails);
        row((label("Tide").ink(BLUE), label("Kiln").ink(GOLD), spacer(), trails_button))
    }

    fn replay_map(&self, round: &Clock) -> View {
        let has_trails = !self.hides_trails.get();
        let mut map = drawing(heat::Camera::default().arena());
        for (index, player) in players().iter().enumerate() {
            if has_trails {
                map = map.area(format!("path{index}"), |area| trail(area, player, round));
            }
            map = map.area(format!("player{index}"), |area| player_dot(area, player, round));
        }
        map.ratio(1.8).width(share(1.0)).max_width(880.0)
    }

    fn play_or_pause_round(&self) {
        self.is_playing.set(!self.is_playing.get());
    }

    fn show_or_hide_trails(&self) {
        self.hides_trails.update(|hides_trails| *hides_trails = !*hides_trails);
    }
}

/// A slider that shows how far the round is and winds it.
fn replay_slider(round: &Clock) -> View<f64> {
    range("Replay position", round, 0.0..=1.0).face(|position| {
        let share_played = position.over(0.0, 1.0);
        let bar = |color: Color| column(()).height(5.0).fill(color);
        let track = bar(Color::Line).width(share(1.0));
        let played = bar(BLUE).width(share(share_played.clone()));
        let thumb = column(()).size(14.0).fill(BLUE).corners(Corners::Round);
        stack((track.at(0.0, 0.5), played.at(0.0, 0.5), thumb.at(share_played, 0.5))).height(32.0)
    })
}

/// Five of Tide, who start on the left, and five of Kiln, who walk the same ways from the right.
fn players() -> Vec<Player> {
    let [map_width, map_height] = heat::MAP_SIZE;
    let mut players = Vec::new();
    for index in 0..PLAYERS_PER_TEAM {
        players.push(Player {
            team: "Tide",
            color: BLUE,
            number: index + 1,
            route: route_from_left(index),
        });
    }
    for index in 0..PLAYERS_PER_TEAM {
        players.push(Player {
            team: "Kiln",
            color: GOLD,
            number: index + 1,
            route: route_from_left(index).map(|[left, top]| [map_width - left, map_height - top]),
        });
    }
    players
}

/// Out of the base, to a lane of their own and along it to the middle.
fn route_from_left(index: usize) -> [[f32; 2]; 5] {
    let lane = [46.0, 104.0, 150.0, 195.0, 254.0][index];
    let apart = index as f32 * 18.0;
    [[44.0, 114.0 + apart], [104.0, 150.0], [104.0, lane], [205.0 + apart, lane], [235.0, 150.0]]
}

/// The last quarter of the way a player has walked so far.
fn trail(area: Area, player: &Player, round: &Clock) -> Area {
    let [start, corners @ ..] = player.route;
    area.path(path(start).lines(corners))
        .trim(round.over(-0.25, 0.75), round.over(0.0, 1.0))
        .edge(3.5, player.color.faded(0.55))
        .round_ends()
}

fn player_dot(area: Area, player: &Player, round: &Clock) -> Area {
    // The trail is trimmed by the length of the way, so the dot goes by it too.
    let shares = shares_walked(&player.route);
    let across = shares.into_iter().zip(player.route.map(|[left, _]| left));
    let down = shares.into_iter().zip(player.route.map(|[_, top]| top));
    area.circle([0.0, 0.0], 7.5)
        .fill(player.color)
        .shift(round.along(across), round.along(down))
        .hint(format!("{} {}", player.team, player.number))
}

/// How much of the whole way is walked at each point of a route, from 0 to 1.
fn shares_walked(route: &[[f32; 2]; 5]) -> [f32; 5] {
    let mut walked = [0.0; 5];
    for (index, [from, to]) in route.array_windows().enumerate() {
        let step_length = (to[0] - from[0]).hypot(to[1] - from[1]);
        walked[index + 1] = walked[index] + step_length;
    }
    let whole_way = walked[4];
    walked.map(|length| length / whole_way)
}

#[cfg(test)]
mod tests {
    use backspin::prelude::*;
    use backspin::test::TestApp;

    use crate::{MatchDay, shots};

    #[test]
    fn pause_scrub_and_remove_trails() {
        let mut app = TestApp::<MatchDay>::new();
        let mut page = app.page("radar");
        page.click("Play").passes(secs(12)).shot("running");
        assert!(page.sees("Pause"));
        page.click("Pause").passes(secs(5)).shot("paused");
        assert!(page.sees("Play"));
        page.turns("Replay position", 0.67);
        shots(&mut page, "radar");
        page.click("Hide trails");
        assert!(page.sees("Show trails"));
        page.shot("no-trails");
        page.click("Play").passes(secs(3)).shot("resumed");
        page.click("Pause").turns("Replay position", 0.67).shot("revisited");
        assert!(page.sees("Play") && page.sees("Show trails"));
    }
}

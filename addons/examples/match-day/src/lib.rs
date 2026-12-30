//! A fictional cup with a playable round, its statistics and tools for making highlights.
//! Ten pages and a panel beside the player, a module each. All pages stand in [`page`].

mod bracket;
mod calendar;
mod dashboard;
mod gold;
mod heat;
mod matches;
mod nodes;
mod players;
mod radar;
mod score;

use backspin::prelude::*;

#[derive(Default)]
pub struct MatchDay {
    /// Matches and players are known by their place in the data.
    picked_matches: State<Vec<usize>>,
    opened_match: State<Option<usize>>,
    replay_minute: State<Option<usize>>,
    heat_camera: State<heat::Camera>,
    picked_cup_team: State<Option<bracket::CupTeam>>,
    is_round_playing: State<bool>,
    replayed_arena: State<Option<&'static str>>,
    hides_trails: State<bool>,
    player_order: State<players::PlayerOrder>,
    picked_player: State<Option<u32>>,
    picked_day: State<Option<u8>>,
    music: State<score::Music>,
    patch: State<nodes::Patch>,
    dashboard_cards: State<dashboard::Cards>,
}

impl Addon for MatchDay {
    fn setup(app: &mut Setup<Self>) {
        app.page("matches", "Matches", Self::matches).icon(Icon::TROPHY);
        app.page("gold", "Team gold", Self::gold).icon(Icon::GAUGE);
        app.page("heat", "Heat map", Self::heat).icon(Icon::FIRE);
        app.page("bracket", "Cup draw", Self::bracket).icon(Icon::STACK);
        app.page("radar", "Round replay", Self::radar).icon(Icon::REPLAY);
        app.page("players", "Players", Self::players).icon(Icon::USERS);
        app.page("calendar", "Clip calendar", Self::calendar).icon(Icon::FILM_STRIP);
        app.page("score", "Sound score", Self::score).icon(Icon::MUSIC_NOTE);
        app.page("nodes", "Audio routing", Self::nodes).icon(Icon::LINK_SIMPLE);
        app.page("dashboard", "Overview", Self::dashboard).icon(Icon::SIDEBAR_SIMPLE);
        app.player_panel("Match day", Self::panel);
    }
}

const BLUE: Color = Color::Tone(Tone::Accent);
const GOLD: Color = Color::Tone(Tone::Warning);

/// A page of this add-on: its name, a line about it and what it shows.
fn page(name: &str, detail: impl Into<String>, content: impl Children) -> View {
    let header = column((title(name), small(detail.into()).muted())).gap(4.0);
    column((header, content)).gap(18.0).pad(16.0).when(narrow(500.0), |look| look.pad(10.0))
}

backspin::export!(MatchDay);

/// A picture of the page in a wide window and in a narrow one.
#[cfg(test)]
fn shots(page: &mut backspin::test::Shown<'_, MatchDay>, name: &str) {
    page.sized(1100.0, 760.0).shot(name);
    page.sized(380.0, 760.0).shot(&format!("{name}-narrow"));
}

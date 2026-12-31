//! A fictional cup with a playable round, its statistics and tools for making highlights.
//! Ten pages and a panel beside the player, a module each. A page is a component that keeps what the
//! user did there; all of them stand in [`page`].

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

use bracket::CupDraw;
use calendar::ClipCalendar;
use gold::TeamGold;
use heat::HeatMap;
use matches::Matches;
use nodes::AudioRouting;
use players::Players;
use radar::RoundReplay;
use score::SoundScore;

/// What more than one page shows. Everything else a page remembers by itself.
#[derive(Default)]
pub struct MatchDay {
    replayed_arena: State<Option<&'static str>>,
    is_round_playing: State<bool>,
    dashboard_cards: State<dashboard::Cards>,
}

impl Addon for MatchDay {
    fn setup(app: &mut Setup<Self>) {
        app.page("matches", "Matches", Self::matches).icon(Icon::TROPHY);
        app.page("gold", "Team gold", TeamGold::new).icon(Icon::GAUGE);
        app.page("heat", "Heat map", HeatMap::new).icon(Icon::FIRE);
        app.page("bracket", "Cup draw", CupDraw::new).icon(Icon::STACK);
        app.page("radar", "Round replay", Self::round_replay).icon(Icon::REPLAY);
        app.page("players", "Players", Players::new).icon(Icon::USERS);
        app.page("calendar", "Clip calendar", ClipCalendar::new).icon(Icon::FILM_STRIP);
        app.page("score", "Sound score", SoundScore::new).icon(Icon::MUSIC_NOTE);
        app.page("nodes", "Audio routing", AudioRouting::new).icon(Icon::LINK_SIMPLE);
        app.page("dashboard", "Overview", Self::dashboard).icon(Icon::SIDEBAR_SIMPLE);
        app.player_panel("Match day", Self::panel);
    }
}

impl MatchDay {
    fn matches(&self) -> Matches {
        Matches::new().on_replay(Self::replay_round)
    }

    fn round_replay(&self) -> RoundReplay {
        let arena = self.replayed_arena.get().unwrap_or("Harbour");
        RoundReplay::new(arena, &self.is_round_playing)
    }

    fn replay_round(&self, arena: &'static str) {
        self.replayed_arena.set(Some(arena));
        self.is_round_playing.set(true);
        app::open_page("radar");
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

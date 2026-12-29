//! A fictional cup with a playable round, its statistics and tools for making highlights.
use backspin::prelude::*;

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

#[derive(Default)]
pub struct MatchDay {
    picked: State<Vec<usize>>,
    opened: State<Option<usize>>,
    jump: State<Option<usize>>,
    cursor: State<usize>,
    map: State<heat::Camera>,
    fixture: State<Option<(usize, &'static str)>>,
    playing: State<bool>,
    replay: State<Option<&'static str>>,
    scrub: State<(f32, bool)>,
    no_trails: State<bool>,
    sort: State<(usize, bool)>,
    player: State<Option<u32>>,
    day: State<u8>,
    music: State<score::Music>,
    patch: State<nodes::Patch>,
    layout: State<dashboard::Layout>,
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

fn page(name: &str, detail: impl Into<String>, content: impl Children) -> View {
    let head = column((title(name), small(detail.into()).muted())).gap(4.0);
    column((head, content)).gap(18.0).pad(16.0).when(narrow(500.0), |v| v.pad(10.0))
}

const BLUE: Color = Color::Tone(Tone::Accent);
const GOLD: Color = Color::Tone(Tone::Warning);

#[cfg(test)]
use backspin::test::TestApp;

#[cfg(test)]
fn shots(view: &mut backspin::test::Shown<'_, MatchDay>, name: &str) {
    view.sized(1100.0, 760.0).shot(name);
    view.sized(380.0, 760.0).shot(&format!("{name}-narrow"));
}

backspin::export!(MatchDay);

//! Every place of the app's window once, each with a method that fills it in a few lines.
//!
//! [`Places`] stands at all of them at the same time, but for the settings Backspin draws itself,
//! which [`Posting`] has. The app draws itself with both (`crates/bsp-app`, `map_walkthrough`) and
//! finds each place in the window by the words in [`ALL`]. What a method says above it is what the
//! user sees there.

use backspin::layer::{self, Layer, LayerWords, Look};
use backspin::prelude::*;

/// A place of the app's window.
pub struct Place {
    /// The method of [`Setup`] that adds to it.
    pub call: &'static str,
    pub title: &'static str,
    /// What the add-on says there and nobody else says in the window; `icon target` is an icon.
    pub words: &'static [&'static str],
}

const fn place(call: &'static str, title: &'static str, words: &'static [&'static str]) -> Place {
    Place { call, title, words }
}

/// All of them, in the order of the window: its frame, the wall, a clip, the player, the settings.
/// The recorder draws the entry of `tray` while no window is open, so it is in none.
pub const ALL: &[Place] = &[
    place("page", "Page", &["Season"]),
    place("command", "Command", &["Make the film of the week"]),
    place("status", "Status", &["3 friends online"]),
    place("first_start", "First start", &["Your clips carry this name when you share them."]),
    place("wall", "Wall", &["Old Mill", "won 13 : 7"]),
    place("wall_head", "Wall head", &["Wins this week", "Clips this week"]),
    place("shown_head", "Head of a line", &["Nova Quill leads 8 : 5"]),
    place("card", "Card", &["MVP"]),
    place("rail", "Rail", &["Rivals", "Nova Quill"]),
    place("wall_tool", "Wall tool", &["Rate all"]),
    place("clip_menu", "Clip menu", &["Send to the team"]),
    place("clip_entries", "Clip entries", &["Put on the team board"]),
    place("clip_details", "Clip details", &["Scoreboard", "14 kills, 2 deaths"]),
    place("group_menu", "Group menu", &["Make a video"]),
    place("player_panel", "Player panel", &["Round by round", "one enemy left"]),
    place("player_details", "Player details", &["Teammates", "NQ", "JP"]),
    place("moments", "Moments", &["icon target"]),
    place("lane", "Lane", &["Setting up", "Fight"]),
    place("overlay", "Overlay", &["Speed on the picture"]),
    place("settings", "Settings", &["Post every ace", "Name of the channel"]),
    place("settings_page", "Settings page", &["Who sees your clips"]),
    place("game_settings", "Game settings", &["Only ranked matches"]),
    place("quick", "Quick settings", &["Team chat"]),
    place("tray", "Tray", &[]),
];

/// The game whose clips the app shows.
pub const GAME: &str = "harborlight";

/// Stands at every place.
#[derive(Default)]
pub struct Places {
    player_name: State<String>,
    is_ranked_only: State<bool>,
    has_team_chat: State<bool>,
    viewer: State<usize>,
}

impl Addon for Places {
    fn setup(app: &mut Setup<Self>) {
        app.page("season", "Season", Self::season).icon(Icon::TROPHY);
        app.command("Make the film of the week", Self::make_film).key("Ctrl+Shift+W");
        app.status(Self::friends_online);
        app.first_start("Your name", Self::ask_name);

        app.wall(GAME, "By map", Self::map_of, Self::heading);
        app.wall_head(Self::this_week).game(GAME);
        app.shown_head(Self::rival);
        app.card(Self::card);
        app.rail("Rivals", Self::rivals).icon(Icon::USERS);
        app.wall_tool("Rate all", Self::rate);

        app.clip_menu("Send to the team", Self::send).group(group::SHARE);
        app.clip_entries("Team board", Self::board_entries);
        app.clip_details("Scoreboard", Self::scoreboard);
        app.group_menu("Make a video", Self::make_video);

        app.player_panel("Round by round", Self::rounds);
        app.player_details("Teammates", Self::teammates);
        app.moments(Self::moments);
        app.lane("Fights", Self::fights);
        app.overlay("speed", "Speed", Self::speed).layer(speed_layer());

        app.settings_page("Sharing", Self::sharing);
        app.game_settings("Ranked", Self::ranked);
        app.quick("Team chat", Self::team_chat);
        app.tray("Post the last clip", Self::post_last_clip);
    }
}

/// Has a page in the settings that Backspin draws. An add-on with a page of its own there, or with a
/// layer, shows its settings itself.
#[derive(Default)]
pub struct Posting;

/// A page of the settings made from a struct.
#[derive(Settings)]
struct Prefs {
    /// Post every ace
    #[setting(default = true)]
    posts_aces: bool,
    /// Name of the channel
    #[setting(placeholder = "highlights")]
    channel: String,
}

impl Addon for Posting {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
    }
}

/// The window.
impl Places {
    /// A page with an entry in the navigation.
    fn season(&self) -> View {
        let wins = kit::chart("Wins a week").line("Wins", [3.0, 5.0, 4.0, 7.0, 6.0, 9.0]);
        column((title("Season 4"), text("34 wins since October"), wins)).gap(16.0).pad(24.0)
    }

    /// An entry in the command search, and a key.
    fn make_film(&self) {
        app::tell("The film of the week is ready");
    }

    /// A word or an icon in the head of the window.
    fn friends_online(&self) -> View {
        small("3 friends online")
    }

    /// A step when Backspin starts for the first time.
    fn ask_name(&self) -> View {
        let name = field(&self.player_name).placeholder("Player name");
        column((text("Your clips carry this name when you share them."), name)).gap(12.0)
    }
}

/// The wall.
impl Places {
    /// The clips of a game in groups, with a heading over each.
    fn heading(&self, clips: &[&Clip]) -> Heading {
        let map = clips.first().and_then(|clip| clip.session("map")).unwrap_or_default();
        Heading::new(map).line("won 13 : 7").chip("Victory", Tone::Good)
    }

    fn map_of(&self, clip: &Clip) -> Option<String> {
        clip.session("map").map(str::to_owned)
    }

    /// A strip above the wall of a game.
    fn this_week(&self, _game: &str) -> View {
        row((stat("9", "Wins this week"), stat("31", "Clips this week"))).gap(32.0)
    }

    /// A head above the clips that a line of the add-on's own list shows.
    fn rival(&self, _line: &str) -> View {
        row((kit::avatar("Nova Quill", None), text("Nova Quill leads 8 : 5"))).gap(8.0)
    }

    /// Badges, a title or a line on a clip's card.
    fn card(&self, clip: &Clip) -> Option<CardFace> {
        let best_player = badge(Icon::TROPHY).text("MVP");
        clip.has_tag("mvp").then(|| CardFace::new().badge(best_player))
    }

    /// A section in the list on the left. A line of it puts its clips on the wall.
    fn rivals(&self) -> View {
        let clips = self.clips_against_nova();
        item("Nova Quill", ()).trailing(clips.len()).shows(
            "nova-quill",
            "Nova Quill",
            Self::clips_against_nova,
        )
    }

    fn clips_against_nova(&self) -> Vec<ClipId> {
        clips::find().tag("nova").all().iter().map(|clip| clip.id).collect()
    }

    /// A button above the wall.
    fn rate(&self, clips: Vec<Clip>) {
        app::tell(format!("{} clips to rate", clips.len()));
    }
}

/// One clip or several.
impl Places {
    /// An entry in a clip's menu.
    fn send(&self, clip: Clip) {
        app::tell(format!("Sent {}", clip.title));
    }

    /// Entries that depend on the clips.
    fn board_entries(&self, clips: &[Clip]) -> Vec<Entry> {
        let is_favourite = clips.iter().all(|clip| clip.favourite);
        vec![entry("Put on the team board", Self::put_on_board).checked(is_favourite)]
    }

    fn put_on_board(&self) {
        app::tell("On the team board");
    }

    /// A part of a clip's details beside the wall.
    fn scoreboard(&self, _clip: &Clip) -> View {
        row((icon(Icon::CROSSHAIR), text("14 kills, 2 deaths"))).gap(8.0)
    }

    /// An entry in the menu of a day or a group.
    fn make_video(&self, clips: Vec<Clip>) {
        app::tell(format!("A video of {} clips", clips.len()));
    }
}

/// The player.
impl Places {
    /// A panel beside the player.
    fn rounds(&self, _clip: &Clip) -> View {
        kit::feed([
            kit::happened("1", "Won").line("in 48 seconds").tone(Tone::Good),
            kit::happened("2", "Lost").line("one enemy left").tone(Tone::Bad),
            kit::happened("3", "Won").line("four in a row").tone(Tone::Good),
        ])
    }

    /// A part of the clip's details beside the player, under a heading of its own.
    fn teammates(&self, _clip: &Clip) -> View {
        let faces = row((kit::avatar("Nova Quill", None), kit::avatar("Juno Pike", None)));
        column((lead("Teammates"), faces.gap(8.0))).gap(8.0)
    }

    /// More on the timeline, or more words about what is there.
    fn moments(&self, _clip: &Clip) -> Vec<Mark> {
        let capture = Mark::new("capture", secs(9)).label("Harbor taken").icon(Icon::TARGET);
        vec![capture.tone(Tone::Good)]
    }

    /// A lane of its own under the timeline.
    fn fights(&self, _clip: &Clip) -> Vec<Mark> {
        let setup = Mark::new("setup", secs(2)).label("Setting up").lasts(secs(8));
        let fight = Mark::new("fight", secs(11)).label("Fight").lasts(secs(9)).tone(Tone::Bad);
        vec![setup, fight]
    }

    /// A layer over the picture, in the player and in an export.
    fn speed(&self, _clip: &Clip, frame: &Frame) -> Drawing {
        let point = frame.drawn.scale;
        Drawing::new(frame.width, frame.height)
            .rect([0.0, 0.0], [frame.width, frame.height], 12.0 * point, Color::SCRIM)
            .text([28.0 * point, 14.0 * point], "24", 44.0 * point, Color::ON_PICTURE)
            .text([28.0 * point, 62.0 * point], "km/h", 22.0 * point, Color::ON_PICTURE)
    }
}

/// Where the layer stands until the user moves it, and what the editor calls it.
fn speed_layer() -> Layer {
    let words = LayerWords {
        on_picture: "Speed on the picture".to_owned(),
        customize: "Speed settings".to_owned(),
        ..LayerWords::default()
    };
    let plain = Look { id: "plain".to_owned(), label: "Plain".to_owned(), ..Look::default() };
    let spot = layer::Spot { x: 1_600, y: 7_600, height: 1_000 };
    Layer { spot, words, looks: vec![plain], ..Layer::default() }
}

/// The settings and the tray.
impl Places {
    /// A page of the settings that you build yourself.
    fn sharing(&self) -> View {
        card(setting("Who sees your clips", segments(["Me", "My team", "All"], &self.viewer)))
    }

    /// A part of a game's page.
    fn ranked(&self, _game: &str) -> View {
        card(setting("Only ranked matches", toggle(&self.is_ranked_only)))
    }

    /// The control in a row of the quick settings.
    fn team_chat(&self) -> View<bool> {
        toggle(&self.has_team_chat)
    }

    /// An entry in the menu of the tray.
    fn post_last_clip(&self) {
        app::tell("Posted");
    }
}

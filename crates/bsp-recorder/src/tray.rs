//! The tray icon as data: which state it shows, its tooltip, its menu and its pixels. The
//! window thread ([`crate::shell`]) puts it on screen; the control thread builds a new
//! [`TrayView`] from every status and sends it only when it changed.
//!
//! The tray is the only feedback while a game runs, next to the clip sound (AC-05: nothing is
//! drawn over the game). Five states, drawn in code (no image assets), told apart by colour and
//! shape, because red is kept for errors (rule `ui`). The three states of normal work show the
//! app's mark, the replay ring of `assets/icon/backspin.svg`: idle a grey ring without
//! the dot, the replay buffer a green ring with its dot, a long recording a rust-orange one. A
//! problem leaves the mark, so it stands out: a warning is an amber disc with a stem, an error a
//! red disc with a white bar. The tooltip names the state, the game by its real name (a detected
//! game's too) and the most important issue. Several games may run at once, each with a
//! replay buffer of its own: the icon, the state line and the menu are about the one
//! that holds the capture (`PipelineStatus::state`), and one last line names the others ("Also
//! running: `<name>`"), so nothing else changes for the user.
//!
//! The menu is the recorder's own, drawn in the app's look ([`menu`](mod@menu)
//! lays it out, `crate::platform` draws it): "Open Backspin" first, then the three recording
//! commands with their hotkeys as key caps and the two modes as switches, then Quit. It holds the one
//! switch of a detected game: while a detected game
//! records, "Don't record `<name>`" turns it off in `games.json` and ends its session at once;
//! while a game the user switched off runs (`PipelineStatus::switched_off`), "Record `<name>`"
//! turns it back on and its session starts with the next scan. The game that records comes
//! first; the item has its own group after the recording commands, since it is no toggle of the
//! session. When "Open Backspin" cannot start the app, a balloon of the icon says why
//! ([`open_app_balloon`]): the recorder has no window, so a log line alone would leave the click
//! unanswered.

use std::fmt::Write as _;
use std::io;

use bsp_model::control::PipelineStatus;
use bsp_model::game::{DetectedGame, GameCatalog, GameId};
use bsp_model::settings::{Hotkey, HotkeyAction, Settings};
use bsp_model::stats::{FullChromaBlock, HealthIssue, RecorderState};

pub mod menu;

/// What the icon shows, from most to least urgent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrayIcon {
    /// The recording does not work: the pipeline did not start, or capture or encode failed.
    Error,
    /// Recording works but something needs the user (a lost microphone, a full disk, a hotkey
    /// another program owns).
    Warning,
    Recording,
    Buffering,
    /// No game, or a game without the replay buffer.
    Idle,
}

impl TrayIcon {
    pub const ALL: [Self; 5] =
        [Self::Error, Self::Warning, Self::Recording, Self::Buffering, Self::Idle];
}

/// Whether an issue stops the recording (an error) or degrades it (a warning).
pub fn is_error(issue: &HealthIssue) -> bool {
    match issue {
        HealthIssue::StuckCapture { .. }
        | HealthIssue::BlackCapture
        | HealthIssue::GameElevated
        | HealthIssue::ExclusiveFullscreen
        | HealthIssue::EncoderFailed { .. } => true,
        HealthIssue::AudioDeviceLost { .. }
        | HealthIssue::DiskLow { .. }
        | HealthIssue::GsiPortInUse { .. }
        | HealthIssue::IntegrationSilent { .. }
        | HealthIssue::HotkeyTaken { .. }
        | HealthIssue::CodecFallback { .. }
        | HealthIssue::SharpRegionsOff { .. }
        | HealthIssue::FullChromaOff { .. }
        | HealthIssue::GameAudioWholeSystem
        | HealthIssue::ClipsFolderUnavailable { .. } => false,
    }
}

/// The icon for a state and its open issues.
pub fn icon_for(state: &RecorderState, health: &[HealthIssue]) -> TrayIcon {
    if health.iter().any(is_error) {
        return TrayIcon::Error;
    }
    if health.iter().any(|issue| !issue.is_note()) {
        return TrayIcon::Warning;
    }
    match state {
        RecorderState::Recording { .. } => TrayIcon::Recording,
        RecorderState::Buffering { .. } => TrayIcon::Buffering,
        RecorderState::WaitingForGame | RecorderState::Idle { .. } => TrayIcon::Idle,
    }
}

/// One plain sentence per issue, for the tooltip and the log; `catalog` names the games.
pub fn issue_text(issue: &HealthIssue, catalog: &GameCatalog) -> String {
    match issue {
        HealthIssue::StuckCapture { for_span } => format!("No new frame for {for_span}"),
        HealthIssue::BlackCapture => "The capture is black".to_owned(),
        HealthIssue::GameElevated => "The game runs as administrator".to_owned(),
        HealthIssue::ExclusiveFullscreen => "Exclusive fullscreen cannot be captured".to_owned(),
        HealthIssue::EncoderFailed { detail } => format!("Encoder failed: {detail}"),
        HealthIssue::AudioDeviceLost { track } => format!("Audio device lost: {track}"),
        HealthIssue::GameAudioWholeSystem => "The Game track has all of your PC's sound".to_owned(),
        HealthIssue::DiskLow { free } => format!("Disk almost full ({free} free)"),
        HealthIssue::GsiPortInUse { port } => format!("Game integration port {port} is in use"),
        HealthIssue::IntegrationSilent { game } => {
            format!("{} sends no events; restart it", catalog.name_of(game))
        }
        HealthIssue::HotkeyTaken { action } => {
            format!("The {action} hotkey is used by another program")
        }
        HealthIssue::CodecFallback { wanted, used } => {
            format!("This GPU has no {} encoder; recording {}", wanted.label(), used.label())
        }
        HealthIssue::SharpRegionsOff { codec } => {
            format!("This GPU sharpens no regions in {}; recording evenly", codec.label())
        }
        HealthIssue::FullChromaOff { why } => {
            let why = match why {
                FullChromaBlock::Codec(codec) => {
                    format!("{} has no 4:4:4 this GPU also plays", codec.label())
                }
                FullChromaBlock::PlaybackUnknown => {
                    "open Backspin once to check its playback".to_owned()
                }
                FullChromaBlock::Conversion => "this GPU cannot convert to it".to_owned(),
            };
            format!("Recording 4:2:0, not 4:4:4: {why}")
        }
        HealthIssue::ClipsFolderUnavailable { fallback, .. } => {
            format!("Clips folder unavailable; clips go to {}", fallback.display())
        }
    }
}

/// A menu command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuCommand {
    SaveClip,
    ToggleReplayBuffer,
    ToggleRecording,
    OpenApp,
    Quit,
    /// Switch the recording of a detected game ([`TrayView::game_switch`]).
    GameSwitch,
}

impl MenuCommand {
    /// The user action behind a recording command; `None` for the app, quit and the switch.
    pub fn action(self) -> Option<HotkeyAction> {
        match self {
            Self::SaveClip => Some(HotkeyAction::SaveClip),
            Self::ToggleReplayBuffer => Some(HotkeyAction::ToggleReplayBuffer),
            Self::ToggleRecording => Some(HotkeyAction::ToggleRecording),
            Self::OpenApp | Self::Quit | Self::GameSwitch => None,
        }
    }
}

/// One line of the context menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    Item(MenuItem),
    Separator,
}

/// A command line of the menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub command: MenuCommand,
    pub label: String,
    pub icon: MenuIcon,
    /// The hotkey from the settings, shown as a key cap; `None` when the command has none.
    pub key: Option<String>,
    /// The switch of a mode and whether it is on; `None` for a plain command.
    pub switch: Option<bool>,
    /// A command that cannot run now stays visible and dimmed (rule `ui`, UL-08).
    pub enabled: bool,
    /// The menu's first line, set in semibold.
    pub primary: bool,
}

/// The app's icon of a menu line (`assets/ui-icons/`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuIcon {
    Open,
    Save,
    Replay,
    Record,
    Prohibit,
    Quit,
}

/// The switch the menu offers for one detected game (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameSwitch {
    pub game: GameId,
    /// What choosing it sets: `false` for "Don't record", `true` for "Record".
    pub record: bool,
}

/// Everything the window thread needs to show the tray.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayView {
    pub icon: TrayIcon,
    pub tooltip: String,
    pub menu: Vec<MenuEntry>,
    /// The detected game the menu switches; `None` when the menu offers no switch.
    pub game_switch: Option<GameSwitch>,
}

/// The longest tooltip `NOTIFYICONDATAW::szTip` holds, without its NUL.
pub const MAX_TOOLTIP_UNITS: usize = 127;
/// The longest balloon title and text `NOTIFYICONDATAW` holds, without their NUL.
pub const MAX_BALLOON_TITLE_UNITS: usize = 63;
pub const MAX_BALLOON_TEXT_UNITS: usize = 255;
/// The longest game name in the menu (our own number: a menu line about as wide as the
/// others); a longer one ends in an ellipsis.
const MENU_NAME_CHARS: usize = 40;

impl TrayView {
    /// The view of `status` with the merged `health` (pipeline, hotkeys, start failure);
    /// `failure` is why the pipeline did not start; `detected` names the detected games.
    pub fn new(
        status: &PipelineStatus,
        health: &[HealthIssue],
        failure: Option<&str>,
        settings: &Settings,
        detected: &[DetectedGame],
    ) -> Self {
        let catalog = bsp_games::catalog().with_detected(detected);
        let icon =
            if failure.is_some() { TrayIcon::Error } else { icon_for(&status.state, health) };
        let mut tooltip = String::from("Backspin");
        if let Some(reason) = failure {
            let _infallible = write!(tooltip, "\nNot recording: {reason}");
        } else {
            let _infallible = write!(tooltip, "\n{}", state_text(&status.state, &catalog));
            let first = health
                .iter()
                .find(|i| is_error(i))
                .or_else(|| health.iter().find(|i| !i.is_note()));
            if let Some(issue) = first {
                let _infallible = write!(tooltip, "\n{}", issue_text(issue, &catalog));
            }
            if let Some(others) = others_text(status, &catalog) {
                let _infallible = write!(tooltip, "\n{others}");
            }
        }
        let tooltip = clip_utf16(&tooltip, MAX_TOOLTIP_UNITS);
        let mut menu = menu(status, failure.is_none(), settings);
        let switch = failure.is_none().then(|| game_switch(status, detected)).flatten();
        if let Some((game, record)) = switch {
            let (verb, icon) = if record {
                ("Record", MenuIcon::Record)
            } else {
                ("Don't record", MenuIcon::Prohibit)
            };
            let item = MenuEntry::Item(MenuItem {
                command: MenuCommand::GameSwitch,
                label: format!("{verb} {}", menu_name(&game.name)),
                icon,
                key: None,
                switch: None,
                enabled: true,
                primary: false,
            });
            // Its own group after the recording commands, before Quit: it starts or ends a
            // session, it is no toggle of one.
            let quit = |entry: &MenuEntry| {
                matches!(entry, MenuEntry::Item(MenuItem { command: MenuCommand::Quit, .. }))
            };
            let at = menu.iter().position(quit).map_or(menu.len(), |quit| quit - 1);
            menu.splice(at..at, [MenuEntry::Separator, item]);
        }
        let game_switch = switch.map(|(game, record)| GameSwitch { game: game.id.clone(), record });
        Self { icon, tooltip, menu, game_switch }
    }
}

/// The detected game the menu switches and what choosing it sets (module doc): the one that
/// records first, else the switched-off one that runs.
fn game_switch<'a>(
    status: &PipelineStatus,
    detected: &'a [DetectedGame],
) -> Option<(&'a DetectedGame, bool)> {
    let find = |id: &GameId| detected.iter().find(|game| &game.id == id);
    let recorded = status.state.game().and_then(find).map(|game| (game, false));
    recorded.or_else(|| status.switched_off.as_ref().and_then(find).map(|game| (game, true)))
}

/// A game name for a menu line: at most [`MENU_NAME_CHARS`] characters.
fn menu_name(name: &str) -> String {
    let mut chars = name.chars();
    let mut shown: String = chars.by_ref().take(MENU_NAME_CHARS).collect();
    if chars.next().is_some() {
        shown.truncate(shown.trim_end().len());
        shown.push('\u{2026}');
    }
    shown
}

/// A balloon notification of the tray icon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Balloon {
    pub title: String,
    pub text: String,
}

/// What the user sees after "Open Backspin": nothing when the app started, else a balloon
/// that says why it did not (module doc).
pub fn open_app_balloon(started: &io::Result<()>) -> Option<Balloon> {
    let error = started.as_ref().err()?;
    let app = bsp_model::exe::APP;
    let text = match error.kind() {
        io::ErrorKind::NotFound => format!(
            "{app} was not found next to the recorder. Install Backspin again to bring the \
             app back."
        ),
        io::ErrorKind::PermissionDenied => {
            format!("Windows did not let the recorder start {app}. Start it from its folder.")
        }
        _ => format!("{app} did not start: {error}"),
    };
    let title = clip_utf16("Backspin did not open", MAX_BALLOON_TITLE_UNITS);
    Some(Balloon { title, text: clip_utf16(&text, MAX_BALLOON_TEXT_UNITS) })
}

fn state_text(state: &RecorderState, catalog: &GameCatalog) -> String {
    match state {
        RecorderState::WaitingForGame => "Waiting for a game".to_owned(),
        RecorderState::Idle { game } => format!("{} · Replay buffer off", catalog.name_of(game)),
        RecorderState::Buffering { game } => {
            format!("{} · Replay buffer on", catalog.name_of(game))
        }
        RecorderState::Recording { game, .. } => format!("{} · Recording", catalog.name_of(game)),
    }
}

/// The tooltip's last line while other games run beside the one the state is about (module doc):
/// "Also running: `<names>`", in the status's order; `None` while only that game runs.
fn others_text(status: &PipelineStatus, catalog: &GameCatalog) -> Option<String> {
    let recorded = status.state.game();
    let others = status.running.iter().filter(|run| Some(&run.game) != recorded);
    let names: Vec<_> = others.map(|run| catalog.name_of(&run.game)).collect();
    (!names.is_empty()).then(|| format!("Also running: {}", names.join(", ")))
}

/// The context menu: the app first, then the three recording commands with their hotkeys and the
/// two modes as switches, then Quit. Commands that cannot run now stay visible and dimmed (rule
/// `ui`, UL-08).
fn menu(status: &PipelineStatus, running: bool, settings: &Settings) -> Vec<MenuEntry> {
    let (buffering, recording) = match &status.state {
        RecorderState::WaitingForGame | RecorderState::Idle { .. } => (false, false),
        RecorderState::Buffering { .. } => (true, false),
        RecorderState::Recording { buffering, .. } => (*buffering, true),
    };
    let game = running && status.state.game().is_some();
    let item = |command: MenuCommand, label: &str, icon: MenuIcon| {
        let key = command.action().and_then(|a| settings.hotkeys.binding(a)).map(Hotkey::label);
        let (label, primary) = (label.to_owned(), command == MenuCommand::OpenApp);
        MenuItem { command, label, icon, key, switch: None, enabled: true, primary }
    };
    let save = MenuItem {
        enabled: game && buffering,
        ..item(MenuCommand::SaveClip, "Save clip", MenuIcon::Save)
    };
    let replay = MenuItem {
        switch: Some(buffering),
        enabled: game,
        ..item(MenuCommand::ToggleReplayBuffer, "Replay buffer", MenuIcon::Replay)
    };
    let record = MenuItem {
        switch: Some(recording),
        enabled: game,
        ..item(MenuCommand::ToggleRecording, "Recording", MenuIcon::Record)
    };
    vec![
        MenuEntry::Item(item(MenuCommand::OpenApp, "Open Backspin", MenuIcon::Open)),
        MenuEntry::Separator,
        MenuEntry::Item(save),
        MenuEntry::Item(replay),
        MenuEntry::Item(record),
        MenuEntry::Separator,
        MenuEntry::Item(item(MenuCommand::Quit, "Quit", MenuIcon::Quit)),
    ]
}

/// `text` cut to at most `max_units` UTF-16 units at a character boundary.
fn clip_utf16(text: &str, max_units: usize) -> String {
    let mut units = 0;
    text.chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= max_units
        })
        .collect()
}

/// The icon's size in pixels for a system DPI: 16, 20, 24 or 32 (the small-icon sizes).
pub fn icon_size(dpi: u32) -> u32 {
    match dpi {
        0..=108 => 16,
        109..=132 => 20,
        133..=168 => 24,
        _ => 32,
    }
}

/// The icon as `size` x `size` BGRA pixels, rows top-down, straight alpha (the layout of the
/// 32-bit top-down DIB that `CreateIconIndirect` gets).
pub fn icon_pixels(icon: TrayIcon, size: u32) -> Vec<u8> {
    let s = f64::from(size);
    let disc =
        Geometry { centre: s / 2.0, radius: s / 2.0 - 1.0, stroke: (s / 8.0).max(1.5), size: s };
    let ring = ReplayRing { scale: s / ReplayRing::MASTER };
    let pixel = |x: f64, y: f64| match icon {
        TrayIcon::Error => disc.pixel(x, y, [0xE5, 0x48, 0x4D], Mark::Bar([0xFF, 0xFF, 0xFF])),
        TrayIcon::Warning => disc.pixel(x, y, [0xE3, 0xA0, 0x08], Mark::Stem([0x1F, 0x24, 0x30])),
        TrayIcon::Recording => ring.pixel(x, y, [0xE2, 0x62, 0x2B], true),
        TrayIcon::Buffering => ring.pixel(x, y, [0x3F, 0xB9, 0x50], true),
        TrayIcon::Idle => ring.pixel(x, y, [0x9A, 0xA4, 0xB5], false),
    };
    let mut out = Vec::with_capacity(usize::try_from(size * size * 4).unwrap_or(0));
    for y in 0..size {
        for x in 0..size {
            let (rgb, alpha) = pixel(f64::from(x), f64::from(y));
            out.extend_from_slice(&[rgb[2], rgb[1], rgb[0], alpha]);
        }
    }
    out
}

#[derive(Clone, Copy)]
enum Mark {
    /// A horizontal bar across the centre (no-entry sign).
    Bar([u8; 3]),
    /// A vertical stem with a dot below (exclamation mark).
    Stem([u8; 3]),
}

/// The app's mark (`assets/icon/backspin.svg`) in one colour, in the master's
/// 256-unit coordinates: a ring that runs from the top clockwise round to the left, an arrowhead
/// at its end, and the record dot inside.
struct ReplayRing {
    /// Pixels per master unit.
    scale: f64,
}

impl ReplayRing {
    const MASTER: f64 = 256.0;
    const CENTRE: f64 = 128.0;
    const RADIUS: f64 = 86.0;
    /// Half the ring's stroke width.
    const HALF_STROKE: f64 = 16.0;
    /// Where the ring starts and ends, in degrees clockwise from the right (screen y down).
    const START: f64 = -80.0;
    const END: f64 = 200.0;
    const ARROW: [(f64, f64); 3] = [(16.0, 126.0), (84.0, 126.0), (50.0, 82.0)];
    /// The arrowhead's rounded corners: half its outline stroke.
    const ARROW_ROUND: f64 = 5.0;
    const DOT: f64 = 40.0;

    /// Colour and alpha of one pixel, by 4 x 4 supersampling; the dot only when `with_dot`.
    fn pixel(&self, x: f64, y: f64, colour: [u8; 3], with_dot: bool) -> ([u8; 3], u8) {
        let mut covered = 0_u32;
        for sy in 0..SUPER {
            for sx in 0..SUPER {
                let mx = (x + (f64::from(sx) + 0.5) / f64::from(SUPER)) / self.scale;
                let my = (y + (f64::from(sy) + 0.5) / f64::from(SUPER)) / self.scale;
                let dot = with_dot && (mx - Self::CENTRE).hypot(my - Self::CENTRE) <= Self::DOT;
                covered += u32::from(dot || Self::in_ring(mx, my) || Self::in_arrow(mx, my));
            }
        }
        let alpha = u8::try_from(covered * 255 / (SUPER * SUPER)).unwrap_or(u8::MAX);
        (colour, alpha)
    }

    fn in_ring(x: f64, y: f64) -> bool {
        let (dx, dy) = (x - Self::CENTRE, y - Self::CENTRE);
        let angle = dy.atan2(dx).to_degrees();
        // The ring covers START..END; past 180 degrees atan2 reads negative.
        let on_arc = angle >= Self::START || angle <= Self::END - 360.0;
        let band = (dx.hypot(dy) - Self::RADIUS).abs() <= Self::HALF_STROKE;
        let cap = |deg: f64| {
            let (cx, cy) = (
                Self::CENTRE + Self::RADIUS * deg.to_radians().cos(),
                Self::CENTRE + Self::RADIUS * deg.to_radians().sin(),
            );
            (x - cx).hypot(y - cy) <= Self::HALF_STROKE
        };
        (on_arc && band) || cap(Self::START) || cap(Self::END)
    }

    fn in_arrow(x: f64, y: f64) -> bool {
        let [left, right, tip] = Self::ARROW;
        let edges = [(left, right), (right, tip), (tip, left)];
        let sides = edges.map(|(p, q)| (q.0 - p.0) * (y - p.1) - (q.1 - p.1) * (x - p.0));
        let inside = sides.iter().all(|&d| d >= 0.0) || sides.iter().all(|&d| d <= 0.0);
        inside || edges.iter().any(|&(p, q)| segment_distance((x, y), p, q) <= Self::ARROW_ROUND)
    }
}

/// The distance from `point` to the segment `p`..`q`.
fn segment_distance(point: (f64, f64), p: (f64, f64), q: (f64, f64)) -> f64 {
    let (vx, vy) = (q.0 - p.0, q.1 - p.1);
    let length = vx.mul_add(vx, vy * vy);
    let t = (((point.0 - p.0) * vx + (point.1 - p.1) * vy) / length).clamp(0.0, 1.0);
    (point.0 - t.mul_add(vx, p.0)).hypot(point.1 - t.mul_add(vy, p.1))
}

struct Geometry {
    centre: f64,
    radius: f64,
    stroke: f64,
    size: f64,
}

/// Samples per pixel axis for the anti-aliased edges.
const SUPER: u32 = 4;

impl Geometry {
    /// Colour and alpha of one pixel, by 4 x 4 supersampling of the shapes.
    fn pixel(&self, x: f64, y: f64, fill: [u8; 3], mark: Mark) -> ([u8; 3], u8) {
        let (mut disc, mut marked) = (0_u32, 0_u32);
        for sy in 0..SUPER {
            for sx in 0..SUPER {
                let px = x + (f64::from(sx) + 0.5) / f64::from(SUPER);
                let py = y + (f64::from(sy) + 0.5) / f64::from(SUPER);
                let r = ((px - self.centre).powi(2) + (py - self.centre).powi(2)).sqrt();
                if r <= self.radius {
                    disc += 1;
                    marked += u32::from(self.in_mark(px, py, mark));
                }
            }
        }
        let samples = SUPER * SUPER;
        let alpha = u8::try_from(disc * 255 / samples).unwrap_or(u8::MAX);
        let rgb = match mark {
            Mark::Bar(colour) | Mark::Stem(colour) if marked * 2 > disc => colour,
            Mark::Bar(_) | Mark::Stem(_) => fill,
        };
        (rgb, alpha)
    }

    fn in_mark(&self, x: f64, y: f64, mark: Mark) -> bool {
        let (c, s, half) = (self.centre, self.size, self.stroke / 2.0);
        match mark {
            Mark::Bar(_) => (y - c).abs() <= half && (x - c).abs() <= s * 0.28,
            Mark::Stem(_) => {
                let stem = (x - c).abs() <= half && y >= s * 0.24 && y <= s * 0.58;
                let dot = (x - c).abs() <= half && y >= s * 0.66 && y <= s * 0.66 + self.stroke;
                stem || dot
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::control::RunningGame;
    use bsp_model::game::{Discovery, GameStore};
    use bsp_model::time::{TimeSpan, WallTime};
    use bsp_model::units::ByteSize;

    use super::*;

    fn status(state: RecorderState) -> PipelineStatus {
        PipelineStatus { state, ..PipelineStatus::default() }
    }

    fn cs2() -> GameId {
        GameId::new("cs2")
    }

    #[test]
    fn the_icon_follows_state_and_health() {
        let recording = RecorderState::Recording {
            game: cs2(),
            buffering: true,
            elapsed: TimeSpan::from_secs(5),
        };
        let disk = HealthIssue::DiskLow { free: ByteSize::from_gib(1) };
        let encoder = HealthIssue::EncoderFailed { detail: "lost device".to_owned() };
        let cases = [
            (RecorderState::WaitingForGame, vec![], TrayIcon::Idle),
            (RecorderState::Idle { game: cs2() }, vec![], TrayIcon::Idle),
            (RecorderState::Buffering { game: cs2() }, vec![], TrayIcon::Buffering),
            (recording.clone(), vec![], TrayIcon::Recording),
            (RecorderState::Buffering { game: cs2() }, vec![disk.clone()], TrayIcon::Warning),
            // A note keeps the state's icon.
            (
                RecorderState::Buffering { game: cs2() },
                vec![HealthIssue::GameAudioWholeSystem],
                TrayIcon::Buffering,
            ),
            (recording, vec![disk, encoder], TrayIcon::Error),
        ];
        for (state, health, icon) in cases {
            assert_eq!(icon_for(&state, &health), icon, "{state:?} {health:?}");
        }
    }

    #[test]
    fn a_full_disk_and_a_silent_integration_read_plainly() {
        let disk = HealthIssue::DiskLow { free: ByteSize::from_bytes(820_000_000) };
        let catalog = bsp_games::catalog();
        assert_eq!(issue_text(&disk, &catalog), "Disk almost full (820\u{a0}MB free)");
        let silent = HealthIssue::IntegrationSilent { game: GameId::new("cs2") };
        assert_eq!(issue_text(&silent, &catalog), "Counter-Strike 2 sends no events; restart it");
        assert!(!is_error(&silent), "the recording works on: a warning");
    }

    #[test]
    fn the_tooltip_names_the_game_the_state_and_the_worst_issue() {
        let health = [
            HealthIssue::AudioDeviceLost { track: "Microphone".to_owned() },
            HealthIssue::BlackCapture,
        ];
        let view = TrayView::new(
            &status(RecorderState::Buffering { game: cs2() }),
            &health,
            None,
            &Settings::default(),
            &[],
        );
        assert_eq!(view.icon, TrayIcon::Error);
        assert_eq!(
            view.tooltip,
            "Backspin\nCounter-Strike 2 · Replay buffer on\nThe capture is black"
        );
    }

    /// Several games at once: the tooltip's state line is the holder's, the last line
    /// names the others; the icon and the menu stay the holder's.
    #[test]
    fn the_tooltip_names_the_holder_as_recorded_and_the_other_running_games_last() {
        let run = |game: &str, buffering: bool, parked: bool| RunningGame {
            game: GameId::new(game),
            pid: 40,
            buffering,
            parked,
        };
        let finals = || run("the-finals", true, true);
        let recording =
            RecorderState::Recording { game: cs2(), buffering: true, elapsed: TimeSpan::ZERO };
        let disk = HealthIssue::DiskLow { free: ByteSize::from_bytes(820_000_000) };
        let cs2_line = "Backspin\nCounter-Strike 2 \u{b7} Replay buffer on";
        let cases: [(RecorderState, Vec<RunningGame>, Vec<HealthIssue>, String); 6] = [
            // One game, as before several could run.
            (
                RecorderState::Buffering { game: cs2() },
                vec![run("cs2", true, false)],
                vec![],
                cs2_line.to_owned(),
            ),
            // Two games: the other one is parked and named last.
            (
                RecorderState::Buffering { game: cs2() },
                vec![run("cs2", true, false), finals()],
                vec![],
                format!("{cs2_line}\nAlso running: THE FINALS"),
            ),
            // The holder records; the parked game behind it is still named.
            (
                recording,
                vec![run("cs2", true, false), finals()],
                vec![],
                "Backspin\nCounter-Strike 2 \u{b7} Recording\nAlso running: THE FINALS".to_owned(),
            ),
            // A parked game without a replay buffer runs all the same.
            (
                RecorderState::Idle { game: GameId::new("the-finals") },
                vec![run("the-finals", false, false), run("cs2", false, true)],
                vec![],
                "Backspin\nTHE FINALS \u{b7} Replay buffer off\nAlso running: Counter-Strike 2"
                    .to_owned(),
            ),
            // The holder's issue comes before the other game.
            (
                RecorderState::Buffering { game: cs2() },
                vec![run("cs2", true, false), finals()],
                vec![disk],
                format!(
                    "{cs2_line}\nDisk almost full (820\u{a0}MB free)\nAlso running: THE FINALS"
                ),
            ),
            // An older recorder lists no running games.
            (RecorderState::Buffering { game: cs2() }, vec![], vec![], cs2_line.to_owned()),
        ];
        let settings = Settings::default();
        for (state, running, health, tooltip) in cases {
            let with_runs = PipelineStatus { running, ..status(state.clone()) };
            let view = TrayView::new(&with_runs, &health, None, &settings, &[]);
            assert_eq!(view.tooltip, tooltip, "{state:?}");
            assert_eq!(view.icon, icon_for(&state, &health), "the holder's icon");
            let alone = TrayView::new(&status(state), &health, None, &settings, &[]);
            assert_eq!(view.menu, alone.menu, "the holder's menu");
            assert!(view.tooltip.encode_utf16().count() <= MAX_TOOLTIP_UNITS);
        }
        // A pipeline that did not start names no game.
        let both = PipelineStatus {
            running: vec![run("cs2", true, false), finals()],
            ..status(RecorderState::WaitingForGame)
        };
        let failed = TrayView::new(&both, &[], Some("no GPU"), &settings, &[]);
        assert_eq!(failed.tooltip, "Backspin\nNot recording: no GPU");
    }

    #[test]
    fn a_pipeline_that_did_not_start_shows_an_error_with_its_reason_and_disabled_commands() {
        let reason = "no GPU with an AV1 encoder ".repeat(10);
        let view = TrayView::new(
            &status(RecorderState::WaitingForGame),
            &[],
            Some(&reason),
            &Settings::default(),
            &[],
        );
        assert_eq!(view.icon, TrayIcon::Error);
        assert!(view.tooltip.starts_with("Backspin\nNot recording: no GPU"));
        assert!(view.tooltip.encode_utf16().count() <= MAX_TOOLTIP_UNITS);
        let enabled: Vec<_> = items(&view)
            .into_iter()
            .filter_map(|item| item.enabled.then_some(item.command))
            .collect();
        assert_eq!(enabled, [MenuCommand::OpenApp, MenuCommand::Quit]);
        // Dimmed, not gone (UL-08): every command is still there.
        assert_eq!(
            texts(&view),
            ["Open Backspin", "-", "Save clip", "Replay buffer", "Recording", "-", "Quit"]
        );
    }

    fn items(view: &TrayView) -> Vec<&MenuItem> {
        let items = view.menu.iter().filter_map(|entry| match entry {
            MenuEntry::Item(item) => Some(item),
            MenuEntry::Separator => None,
        });
        items.collect()
    }

    /// The order: "Open Backspin" first and in semibold, the modes
    /// as switches, the hotkeys from the settings as key caps.
    #[test]
    fn the_menu_opens_with_the_app_and_shows_the_modes_as_switches_with_their_hotkeys() {
        let recording =
            RecorderState::Recording { game: cs2(), buffering: true, elapsed: TimeSpan::ZERO };
        let cases = [
            (RecorderState::Buffering { game: cs2() }, true, (Some(true), Some(false))),
            (recording, true, (Some(true), Some(true))),
            (RecorderState::Idle { game: cs2() }, false, (Some(false), Some(false))),
        ];
        for (state, can_save, switches) in cases {
            let view = TrayView::new(&status(state.clone()), &[], None, &Settings::default(), &[]);
            assert_eq!(
                texts(&view),
                ["Open Backspin", "-", "Save clip", "Replay buffer", "Recording", "-", "Quit"]
            );
            let items = items(&view);
            let open = items[0];
            assert!(open.primary && open.enabled && open.icon == MenuIcon::Open, "{open:?}");
            assert_eq!(items.iter().filter(|item| item.primary).count(), 1, "only the first line");
            let keys: Vec<_> = items.iter().map(|item| item.key.as_deref()).collect();
            assert_eq!(keys, [None, Some("F8"), Some("Ctrl+F9"), Some("F9"), None], "{state:?}");
            assert_eq!(items[1].enabled, can_save, "{state:?}");
            assert_eq!((items[2].switch, items[3].switch), switches, "{state:?}");
            let icons: Vec<_> = items.iter().map(|item| item.icon).collect();
            let expected = [
                MenuIcon::Open,
                MenuIcon::Save,
                MenuIcon::Replay,
                MenuIcon::Record,
                MenuIcon::Quit,
            ];
            assert_eq!(icons, expected);
        }
    }

    fn detected(id: &str, name: &str) -> DetectedGame {
        DetectedGame {
            id: GameId::new(id),
            name: name.to_owned(),
            found: Discovery::Store(GameStore::Steam),
            executables: vec![format!("{id}.exe")],
            first_seen: WallTime::from_unix_millis(1),
            last_seen: WallTime::from_unix_millis(2),
            record: true,
            judged: true,
            misses: 0,
        }
    }

    fn texts(view: &TrayView) -> Vec<&str> {
        let texts = view.menu.iter().map(|entry| match entry {
            MenuEntry::Item(item) => item.label.as_str(),
            MenuEntry::Separator => "-",
        });
        texts.collect()
    }

    #[test]
    fn a_detected_game_that_records_is_named_and_offers_dont_record_in_its_own_group() {
        let games =
            [detected("FPSAimTrainer", "FPSAimTrainer"), detected("Tom-Jerry", "Tom & Jerry")];
        let settings = Settings::default();
        let buffering = |game: &str| status(RecorderState::Buffering { game: GameId::new(game) });
        let view = TrayView::new(&buffering("FPSAimTrainer"), &[], None, &settings, &games);
        assert_eq!(view.tooltip, "Backspin\nFPSAimTrainer \u{b7} Replay buffer on");
        let off = GameSwitch { game: GameId::new("FPSAimTrainer"), record: false };
        assert_eq!(view.game_switch, Some(off));
        assert_eq!(
            texts(&view),
            [
                "Open Backspin",
                "-",
                "Save clip",
                "Replay buffer",
                "Recording",
                "-",
                "Don't record FPSAimTrainer",
                "-",
                "Quit"
            ]
        );
        let switch = items(&view)[4];
        assert_eq!((switch.command, switch.icon), (MenuCommand::GameSwitch, MenuIcon::Prohibit));
        assert!(switch.enabled && switch.key.is_none() && switch.switch.is_none(), "{switch:?}");
        // An ampersand shows as itself (the menu has no mnemonics); a long name ends in an
        // ellipsis.
        let view = TrayView::new(&buffering("Tom-Jerry"), &[], None, &settings, &games);
        assert!(texts(&view).contains(&"Don't record Tom & Jerry"), "{:?}", view.menu);
        let long = "A Game With A Remarkably Long Title: The Definitive Anniversary Edition";
        assert_eq!(menu_name(long), "A Game With A Remarkably Long Title: The\u{2026}");
        // A catalog game, no game and a pipeline that did not start offer nothing.
        for (state, failure) in [
            (RecorderState::Buffering { game: cs2() }, None),
            (RecorderState::WaitingForGame, None),
            (RecorderState::Idle { game: GameId::new("FPSAimTrainer") }, Some("no GPU")),
        ] {
            let view = TrayView::new(&status(state), &[], failure, &settings, &games);
            assert_eq!(view.game_switch, None);
            assert!(!texts(&view).iter().any(|text| text.ends_with("FPSAimTrainer")));
        }
    }

    /// The way back: while a game the user switched off runs, the same place
    /// offers "Record `<name>`"; a game that records wins the one item.
    #[test]
    fn a_switched_off_game_that_runs_offers_record_in_the_same_group() {
        let mut off = detected("Celeste", "Celeste");
        off.record = false;
        let games = [detected("FPSAimTrainer", "FPSAimTrainer"), off];
        let settings = Settings::default();
        let switched_off = |state: RecorderState| PipelineStatus {
            switched_off: Some(GameId::new("Celeste")),
            ..status(state)
        };
        let view = TrayView::new(
            &switched_off(RecorderState::WaitingForGame),
            &[],
            None,
            &settings,
            &games,
        );
        assert_eq!(view.tooltip, "Backspin\nWaiting for a game");
        let on = GameSwitch { game: GameId::new("Celeste"), record: true };
        assert_eq!(view.game_switch, Some(on.clone()));
        let at = texts(&view).iter().position(|text| *text == "Record Celeste");
        assert_eq!(at, Some(6), "{:?}", view.menu);
        assert_eq!((texts(&view)[5], texts(&view)[7]), ("-", "-"), "its own group");
        assert_eq!(items(&view)[4].icon, MenuIcon::Record);
        // Beside a catalog game that records, the switched-off game is still offered.
        let view = TrayView::new(
            &switched_off(RecorderState::Buffering { game: cs2() }),
            &[],
            None,
            &settings,
            &games,
        );
        assert_eq!(view.game_switch, Some(on));
        // Beside a detected game that records, that game's "Don't record" takes the place.
        let aim = RecorderState::Buffering { game: GameId::new("FPSAimTrainer") };
        let view = TrayView::new(&switched_off(aim), &[], None, &settings, &games);
        assert!(texts(&view).contains(&"Don't record FPSAimTrainer"), "{:?}", view.menu);
        assert!(!texts(&view).contains(&"Record Celeste"));
        // A game the list does not name, or a pipeline that did not start, offers nothing.
        let unknown = PipelineStatus {
            switched_off: Some(GameId::new("Hades")),
            ..PipelineStatus::default()
        };
        assert_eq!(TrayView::new(&unknown, &[], None, &settings, &games).game_switch, None);
        let failed = switched_off(RecorderState::WaitingForGame);
        assert_eq!(
            TrayView::new(&failed, &[], Some("no GPU"), &settings, &games).game_switch,
            None
        );
    }

    #[test]
    fn open_backspin_answers_a_failed_start_with_a_balloon_that_names_the_missing_app() {
        assert_eq!(open_app_balloon(&Ok(())), None, "a started app needs no word");
        let missing = io::Error::new(io::ErrorKind::NotFound, "program not found");
        let balloon = open_app_balloon(&Err(missing)).unwrap();
        assert_eq!(balloon.title, "Backspin did not open");
        assert!(balloon.text.contains("not found next to the recorder"), "{}", balloon.text);
        let denied = io::Error::from(io::ErrorKind::PermissionDenied);
        assert!(open_app_balloon(&Err(denied)).unwrap().text.starts_with("Windows did not let"));
        let other = io::Error::other("x".repeat(400));
        let text = open_app_balloon(&Err(other)).unwrap().text;
        assert!(text.encode_utf16().count() <= MAX_BALLOON_TEXT_UNITS);
    }

    #[test]
    fn icons_are_opaque_inside_transparent_at_the_corners_and_marked_in_the_centre() {
        for icon in TrayIcon::ALL {
            for size in [16, 20, 24, 32] {
                let pixels = icon_pixels(icon, size);
                assert_eq!(pixels.len(), usize::try_from(size * size * 4).unwrap());
                assert_eq!(pixels[3], 0, "{icon:?} {size}: corner");
                let at = |x: u32, y: u32| usize::try_from((y * size + x) * 4).unwrap();
                let centre = at(size / 2, size / 2);
                let ring = icon == TrayIcon::Idle;
                assert_eq!(
                    pixels[centre + 3],
                    if ring { 0 } else { 255 },
                    "{icon:?} {size}: centre"
                );
            }
        }
        let error = icon_pixels(TrayIcon::Error, 32);
        let centre = usize::try_from((16 * 32 + 16) * 4).unwrap();
        assert_eq!(&error[centre..centre + 3], &[0xFF, 0xFF, 0xFF], "the white bar");
        // The replay ring: closed at the bottom, open at the upper left where the arrow points.
        let buffering = icon_pixels(TrayIcon::Buffering, 32);
        let alpha = |x: u32, y: u32| buffering[usize::try_from((y * 32 + x) * 4 + 3).unwrap()];
        assert_eq!(alpha(16, 26), 255, "the ring at the bottom");
        assert_eq!(alpha(10, 6), 0, "the gap at the upper left");
        assert_eq!(icon_size(96), 16);
        assert_eq!(icon_size(144), 24);
        assert_eq!(icon_size(192), 32);
    }
}

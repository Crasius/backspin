//! The notice at the top of the library: each open problem of the recorder, or of the link to it,
//! in one plain sentence (UW-03) with the one action that fixes it: a settings section, the app's
//! folder, starting or restarting the recorder. It spans the page's width under its head above the
//! library, on a panel with a bar and an icon in its tone: the error when nothing is recorded, the
//! warning for a problem the recorder works around. The user's "Hide" puts it away until the set of
//! problems changes.
//!
//! Each row lays out its button first and wraps its sentence in what is left (UL-05); the first
//! row's button is the screen's primary action, the others are quiet. The notice's height eases
//! when a row comes or goes (UL-04, `ui_widgets::layout::settle`), and the library below starts
//! right under it (UL-17).

use std::path::{Path, PathBuf};

use bsp_model::game::{GameCatalog, GameIntegration, GameSource};
use bsp_model::stats::HealthIssue;
use egui::accesskit::Role;
use egui::{Galley, Id, Rect, Sense, Ui, WidgetInfo, pos2, vec2};
use ui_settings::Section;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette, icons};
use ui_widgets::controls::buttons::{self, Button};

use super::link::{LinkState, Status};

/// Inside the notice: 16 around its rows, 24 on the side of its bar, 3 for the bar.
const PAD: f32 = tokens::SPACE_L;
const PAD_LEFT: f32 = tokens::SPACE_XL;
const BAR: f32 = 3.0;
const ICON: f32 = tokens::ICON_LARGE;
const ROW_GAP: f32 = tokens::SPACE_S;
const CLOSE: f32 = tokens::CONTROL_HEIGHT_SMALL;

/// What fixes a problem.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fix {
    Settings(Section),
    OpenFolder(PathBuf),
    StartRecorder,
    RestartRecorder,
}

impl Fix {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Settings(Section::Recording) => "Recording settings",
            Self::Settings(Section::Audio) => "Audio settings",
            Self::Settings(Section::Hotkeys) => "Hotkey settings",
            Self::Settings(Section::Games) => "Game settings",
            Self::Settings(Section::Storage) => "Storage settings",
            Self::Settings(Section::General) => "General settings",
            Self::Settings(Section::Activity) => "Activity",
            Self::OpenFolder(_) => "Open folder",
            Self::StartRecorder => "Start recorder",
            Self::RestartRecorder => "Restart recorder",
        }
    }
}

/// How bad a problem is: nothing is recorded (an error), or the recorder works on with a
/// problem (a warning).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Warning,
    Error,
}

/// One problem and its fix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    pub sentence: String,
    pub fix: Fix,
    pub tone: Tone,
}

/// What the user did in the notice this frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Fix(Fix),
    Hide,
}

/// What the problems are told from: the link, the recorder's status, where the recorder should
/// lie (`exe`), the app's own version, and the games the recorder lists with their integrations.
pub struct Facts<'a> {
    pub link: &'a LinkState,
    pub status: Option<&'a Status>,
    pub exe: &'a Path,
    pub version: &'a str,
    pub integrations: Option<&'a [GameIntegration]>,
    pub games: &'a GameCatalog,
}

/// The problems to show.
pub fn alerts(facts: &Facts<'_>) -> Vec<Alert> {
    let alert = |sentence: String, fix, tone| Alert { sentence, fix, tone };
    match facts.link {
        LinkState::Connecting | LinkState::Starting => Vec::new(),
        LinkState::Offline => vec![alert(
            "The recorder is not running, so nothing is recorded.".to_owned(),
            Fix::StartRecorder,
            Tone::Error,
        )],
        LinkState::Missing => {
            let exe = facts.exe;
            let folder = exe.parent().unwrap_or(exe);
            vec![alert(
                format!(
                    "{} is missing from {}, so nothing is recorded. Install Backspin again to bring it back.",
                    file_name(exe),
                    folder.display()
                ),
                Fix::OpenFolder(folder.to_path_buf()),
                Tone::Error,
            )]
        }
        LinkState::Failed(reason) => vec![alert(
            format!("The recorder could not be reached: {reason}."),
            Fix::StartRecorder,
            Tone::Error,
        )],
        LinkState::Connected => {
            let Some(status) = facts.status else { return Vec::new() };
            let pushed = push_games(facts.integrations, facts.games);
            let mut alerts: Vec<Alert> =
                status.health.iter().filter_map(|issue| health_alert(issue, &pushed)).collect();
            if status.version != facts.version {
                alerts.push(alert(
                    format!(
                        "The recorder that runs is version {}, this app is {}. Restart it so both match.",
                        status.version, facts.version
                    ),
                    Fix::RestartRecorder,
                    Tone::Warning,
                ));
            }
            alerts
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

/// The games whose events the recorder's listener takes, by name: the integrations with a push
/// source and their auto clips on, as the recorder listed them; every game with a push
/// integration (`bsp_games::gsi_games`) while it has not listed them, or when none is on.
fn push_games(integrations: Option<&[GameIntegration]>, games: &GameCatalog) -> Vec<String> {
    let pushes = |integration: &GameIntegration| {
        integration.sources.iter().any(|source| source.source == GameSource::LocalApiPush)
    };
    let listed: Vec<String> = integrations
        .unwrap_or_default()
        .iter()
        .filter(|integration| integration.auto_clips && pushes(integration))
        .map(|integration| games.name_of(&integration.game).to_owned())
        .collect();
    if listed.is_empty() {
        bsp_games::gsi_games().map(|game| game.name.to_owned()).collect()
    } else {
        listed
    }
}

/// "A", "A and B", "A, B and C".
fn joined(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The sentence and the fix of one health issue; `pushed` names the games the event port serves.
/// `None` for a note (`HealthIssue::is_note`): the settings row and the activity log say it.
fn health_alert(issue: &HealthIssue, pushed: &[String]) -> Option<Alert> {
    let (sentence, section, tone) = match issue {
        HealthIssue::CodecFallback { .. }
        | HealthIssue::SharpRegionsOff { .. }
        | HealthIssue::FullChromaOff { .. }
        | HealthIssue::GameAudioWholeSystem => return None,
        HealthIssue::StuckCapture { for_span } => (
            format!("No new picture has come from the game for {for_span}. A minimized or covered game window stops it."),
            Section::Recording,
            Tone::Warning,
        ),
        HealthIssue::BlackCapture => (
            "The game's picture is black. Switch the game to borderless or windowed mode.".to_owned(),
            Section::Recording,
            Tone::Warning,
        ),
        HealthIssue::GameElevated => (
            "The game runs as administrator, so the hotkeys and the capture cannot reach it. Start it without administrator rights.".to_owned(),
            Section::Games,
            Tone::Warning,
        ),
        HealthIssue::ExclusiveFullscreen => (
            "The game runs in exclusive fullscreen, which Windows cannot capture. Switch it to borderless fullscreen.".to_owned(),
            Section::Recording,
            Tone::Warning,
        ),
        HealthIssue::EncoderFailed { .. } => (
            "The video encoder stopped, so nothing is recorded. Choose another GPU or restart the recorder.".to_owned(),
            Section::General,
            Tone::Error,
        ),
        HealthIssue::AudioDeviceLost { track } => (
            format!("The audio device of the {track} track is gone. Choose another one."),
            Section::Audio,
            Tone::Warning,
        ),
        HealthIssue::DiskLow { free } => (
            format!("The clips drive has only {free} free, so new clips may not fit."),
            Section::Storage,
            Tone::Warning,
        ),
        HealthIssue::GsiPortInUse { port } => (
            format!(
                "Another program uses port {port}, so {} events do not arrive. Choose another port.",
                joined(pushed)
            ),
            Section::Games,
            Tone::Warning,
        ),
        // The settings row and the activity log say the same words.
        HealthIssue::IntegrationSilent { .. } => {
            (ui_settings::logic::fields::issue_sentence(issue), Section::Games, Tone::Warning)
        }
        HealthIssue::HotkeyTaken { action } => (
            format!("Another program holds the hotkey for {action}. Choose another key."),
            Section::Hotkeys,
            Tone::Warning,
        ),
        HealthIssue::ClipsFolderUnavailable { folder, fallback } => (
            format!(
                "The clips folder {} cannot be reached, so new clips go to {}. Connect its drive or choose another folder, then move those clips over yourself.",
                folder.display(),
                fallback.display()
            ),
            Section::Storage,
            Tone::Warning,
        ),
    };
    Some(Alert { sentence, fix: Fix::Settings(section), tone })
}

/// The notice's tone: the error while any of its problems is one.
fn tone_of(alerts: &[Alert]) -> Tone {
    if alerts.iter().any(|alert| alert.tone == Tone::Error) { Tone::Error } else { Tone::Warning }
}

fn color(tone: Tone, palette: &Palette) -> egui::Color32 {
    match tone {
        Tone::Warning => palette.warning,
        Tone::Error => palette.error,
    }
}

/// Draws the notice of `alerts` at the top of `ui` (the library page under its head, inside its
/// padding); what the user chose. No alerts take no height, so the notice eases out to nothing.
pub fn show(ui: &mut Ui, alerts: &[Alert]) -> Option<Choice> {
    if alerts.is_empty() {
        return None;
    }
    let palette = theme::palette(ui.ctx());
    let top = ui.cursor().top();
    let width = ui.available_width();
    // The rows paint after their height is known; the plate goes under them.
    let plate = ui.painter().add(egui::Shape::Noop);
    let mut choice = None;
    ui.add_space(PAD);
    for (index, alert) in alerts.iter().enumerate() {
        if index > 0 {
            ui.add_space(ROW_GAP);
        }
        if let Some(chosen) = row(ui, alert, index == 0) {
            choice = Some(chosen);
        }
    }
    ui.add_space(PAD);
    let rect =
        Rect::from_min_size(pos2(ui.max_rect().left(), top), vec2(width, ui.cursor().top() - top));
    let tone = color(tone_of(alerts), &palette);
    ui.painter().set(plate, egui::Shape::rect_filled(rect, tokens::RADIUS_MEDIUM, palette.panel));
    let bar = Rect::from_min_size(rect.min, vec2(BAR, rect.height()));
    let bar_radius =
        egui::CornerRadius { nw: tokens::RADIUS_MEDIUM, sw: tokens::RADIUS_MEDIUM, ne: 0, se: 0 };
    ui.painter().rect_filled(bar, bar_radius, tone);
    choice
}

/// One row: the tone's icon, the sentence wrapped beside the fix's button, and on the first row
/// the button that hides the notice.
fn row(ui: &mut Ui, alert: &Alert, is_first: bool) -> Option<Choice> {
    let palette = theme::palette(ui.ctx());
    let left = ui.max_rect().left() + PAD_LEFT;
    let right = ui.max_rect().right() - PAD;
    let label = alert.fix.label();
    let hide_left = right - CLOSE;
    let button_right = if is_first { hide_left - tokens::SPACE_S } else { right };
    let button_left = button_right - buttons::width_of(ui, label, false);
    let text_left = left + ICON + tokens::SPACE_L;
    let text_width = (button_left - tokens::SPACE_L - text_left).max(0.0);
    let galley = wrapped(ui, &alert.sentence, text_width);
    let height = galley.size().y.max(tokens::ROW_CONTROL);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Alert, true, &alert.sentence));
    let middle = rect.center().y;
    let first_line = rect.top() + (height - galley.size().y) / 2.0;
    // On the first line's middle: centred on a one-line row, at the top of a wrapped one.
    let line = ui_theme::text::rows_height(ui.ctx(), &TypeRole::Body.font(), 1);
    let icon_at = pos2(left + ICON / 2.0, first_line + line / 2.0);
    let glyph = match alert.tone {
        Tone::Warning => icons::WARNING,
        Tone::Error => icons::WARNING_CIRCLE,
    };
    ui_widgets::glyph::paint(ui, glyph, icon_at, ICON, color(alert.tone, &palette));
    ui.painter().galley(pos2(text_left, first_line), galley, palette.text_primary);
    let slot = |from: f32, to: f32, size: f32| {
        Rect::from_min_max(pos2(from, middle - size / 2.0), pos2(to, middle + size / 2.0))
    };
    let mut choice = None;
    let button = slot(button_left, button_right, tokens::ROW_CONTROL);
    let clicked = ui_widgets::within(ui, button, |ui| {
        let button = if is_first { Button::primary(label) } else { Button::secondary(label) };
        button.show(ui).clicked()
    });
    if clicked {
        choice = Some(Choice::Fix(alert.fix.clone()));
    }
    if is_first {
        let hide = slot(hide_left, right, CLOSE);
        let hidden = ui_widgets::within(ui, hide, |ui| {
            Button::icon(icons::X, "Hide until something changes").show(ui).clicked()
        });
        if hidden {
            choice = Some(Choice::Hide);
        }
    }
    choice
}

/// `text` wrapped at `width` in the body font (laid out through egui's galley cache, as the
/// toasts are).
fn wrapped(ui: &Ui, text: &str, width: f32) -> std::sync::Arc<Galley> {
    let palette = theme::palette(ui.ctx());
    ui.ctx().fonts_mut(|fonts| {
        fonts.layout(text.to_owned(), TypeRole::Body.font(), palette.text_primary, width)
    })
}

/// The notice's id for its eased height.
pub fn id() -> Id {
    Id::unique("bsp-app notice")
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use bsp_model::game::{GameId, GameIntegration, GameSource, SourceState, SourceStatus};
    use bsp_model::stats::{HealthIssue, RecorderState};
    use bsp_model::time::TimeSpan;
    use bsp_model::units::ByteSize;
    use ui_settings::Section;

    use super::{Alert, Facts, Fix, Tone, alerts};
    use crate::app::link::{LinkState, Status};

    const EXE: &str = r"C:\Apps\Backspin\Backspin Recorder.exe";

    fn status(health: Vec<HealthIssue>, version: &str) -> Status {
        Status {
            state: RecorderState::Buffering { game: GameId::new("cs2") },
            buffer: TimeSpan::from_secs(30),
            health,
            version: version.to_owned(),
            running: Vec::new(),
            switched_off: None,
        }
    }

    fn told(
        link: &LinkState,
        status: Option<&Status>,
        integrations: Option<&[GameIntegration]>,
    ) -> Vec<Alert> {
        let games = bsp_games::catalog();
        let facts = Facts {
            link,
            status,
            exe: Path::new(EXE),
            version: "0.1.0",
            integrations,
            games: &games,
        };
        alerts(&facts)
    }

    fn fixes(link: &LinkState, status: Option<&Status>) -> Vec<(Fix, Tone)> {
        told(link, status, None).into_iter().map(|alert| (alert.fix, alert.tone)).collect()
    }

    #[test]
    fn every_health_issue_leads_to_the_section_that_fixes_it() {
        let cases = [
            (HealthIssue::StuckCapture { for_span: TimeSpan::from_secs(5) }, Section::Recording),
            (HealthIssue::BlackCapture, Section::Recording),
            (HealthIssue::GameElevated, Section::Games),
            (HealthIssue::ExclusiveFullscreen, Section::Recording),
            (HealthIssue::EncoderFailed { detail: "0x887A0005".to_owned() }, Section::General),
            (HealthIssue::AudioDeviceLost { track: "Microphone".to_owned() }, Section::Audio),
            (HealthIssue::DiskLow { free: ByteSize::from_gib(2) }, Section::Storage),
            (HealthIssue::GsiPortInUse { port: 3001 }, Section::Games),
            (HealthIssue::IntegrationSilent { game: GameId::new("cs2") }, Section::Games),
            (HealthIssue::HotkeyTaken { action: "Save clip".to_owned() }, Section::Hotkeys),
            (
                HealthIssue::ClipsFolderUnavailable {
                    folder: PathBuf::from(r"E:\Clips"),
                    fallback: PathBuf::from(r"C:\Users\Me\AppData\Local\Backspin\fallback-clips"),
                },
                Section::Storage,
            ),
        ];
        for (issue, section) in cases {
            let status = status(vec![issue.clone()], "0.1.0");
            let found = told(&LinkState::Connected, Some(&status), None);
            assert_eq!(found.len(), 1, "{issue:?}");
            assert_eq!(found[0].fix, Fix::Settings(section), "{issue:?}");
            assert!(!found[0].sentence.contains("0x"), "no internal code reaches the user");
        }
    }

    /// The whole PC sound on the Game track is a note: the Audio page's row and the activity log
    /// say it, the problem bar does not.
    #[test]
    fn the_whole_pc_sound_on_the_game_track_raises_no_alert() {
        let status = status(vec![HealthIssue::GameAudioWholeSystem], "0.1.0");
        assert_eq!(told(&LinkState::Connected, Some(&status), None), []);
    }

    #[test]
    fn a_silent_integration_names_its_game_and_the_restart() {
        let dota = GameId::new("dota-2");
        let silent = status(vec![HealthIssue::IntegrationSilent { game: dota }], "0.1.0");
        let found = told(&LinkState::Connected, Some(&silent), None);
        assert_eq!(
            found,
            [Alert {
                sentence: "Dota 2 sends no game events, so it makes no auto clips. It reads the integration only when it starts: restart Dota 2. It also needs the launch option -gamestateintegration: set it in Steam under Dota 2, Properties, General, Launch options.".to_owned(),
                fix: Fix::Settings(Section::Games),
                tone: Tone::Warning,
            }],
            "a warning: recording works, only the game's events are missing"
        );
    }

    #[test]
    fn the_link_says_what_is_wrong_with_the_recorder_and_how_to_get_it_back() {
        assert_eq!(fixes(&LinkState::Connecting, None), []);
        assert_eq!(fixes(&LinkState::Starting, None), []);
        assert_eq!(fixes(&LinkState::Connected, None), [], "no status yet, nothing to say");
        assert_eq!(fixes(&LinkState::Offline, None), [(Fix::StartRecorder, Tone::Error)]);
        let failed = LinkState::Failed("denied".to_owned());
        assert_eq!(fixes(&failed, None), [(Fix::StartRecorder, Tone::Error)]);
        let folder = Path::new(EXE).parent().unwrap().to_path_buf();
        assert_eq!(fixes(&LinkState::Missing, None), [(Fix::OpenFolder(folder), Tone::Error)]);
        let missing = told(&LinkState::Missing, None, None);
        assert!(
            missing[0]
                .sentence
                .starts_with(r"Backspin Recorder.exe is missing from C:\Apps\Backspin,")
        );
        let older = status(vec![HealthIssue::BlackCapture], "0.0.9");
        assert_eq!(
            fixes(&LinkState::Connected, Some(&older)),
            [
                (Fix::Settings(Section::Recording), Tone::Warning),
                (Fix::RestartRecorder, Tone::Warning)
            ],
            "a recorder of another version is restarted only by the user"
        );
    }

    fn pushing(game: &str, auto_clips: bool) -> GameIntegration {
        let source = SourceStatus {
            source: GameSource::LocalApiPush,
            state: SourceState::Waiting,
            last_event: None,
        };
        GameIntegration { game: GameId::new(game), auto_clips, sources: vec![source] }
    }

    #[test]
    fn a_taken_port_names_every_game_whose_events_it_carries() {
        let taken = status(vec![HealthIssue::GsiPortInUse { port: 3001 }], "0.1.0");
        let sentence = |integrations: Option<&[GameIntegration]>| {
            told(&LinkState::Connected, Some(&taken), integrations).remove(0).sentence
        };
        let unlisted = sentence(None);
        assert!(unlisted.contains("so Counter-Strike 2 and Dota 2 events"), "{unlisted}");
        let list = [pushing("cs2", true), pushing("dota-2", false)];
        let listed = sentence(Some(&list));
        assert!(listed.contains("so Counter-Strike 2 events do not arrive"), "{listed}");
    }
}

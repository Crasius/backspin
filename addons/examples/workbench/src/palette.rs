//! Commands to find by typing, in groups, with the letters that matched lit up.
//! Shows `finder`, `piece` for marked letters and the kit's `keycaps`.

use backspin::prelude::*;

use crate::page_intro;

struct Command {
    id: &'static str,
    group: &'static str,
    label: &'static str,
    shortcut: &'static str,
    icon: Icon,
}

const COMMANDS: &[Command] = &[
    Command {
        id: "save-clip",
        group: "Recording",
        label: "Save last 30 seconds",
        shortcut: "Ctrl+Shift+S",
        icon: Icon::RECORD,
    },
    Command {
        id: "bookmark",
        group: "Recording",
        label: "Drop timeline bookmark",
        shortcut: "F9",
        icon: Icon::BOOKMARK_SIMPLE,
    },
    Command {
        id: "trim-clip",
        group: "Clips",
        label: "Open trim editor",
        shortcut: "T",
        icon: Icon::SCISSORS,
    },
    Command {
        id: "export-phone",
        group: "Clips",
        label: "Export portable copy for phone",
        shortcut: "Ctrl+E",
        icon: Icon::EXPORT,
    },
    Command {
        id: "mute-mic",
        group: "Audio",
        label: "Toggle microphone track",
        shortcut: "Ctrl+M",
        icon: Icon::MICROPHONE_SLASH,
    },
    Command {
        id: "audio-mix",
        group: "Audio",
        label: "Adjust game and voice mix",
        shortcut: "Ctrl+Shift+A",
        icon: Icon::SLIDERS_HORIZONTAL,
    },
];

const PALETTE_WIDTH: f32 = 640.0;

/// All commands, found by typing a few letters.
#[component]
pub struct CommandPalette {
    query: State<String>,
    last_command: State<Option<&'static str>>,
}

impl Component for CommandPalette {
    fn view(&self) -> View {
        let intro = page_intro(
            "Command Palette",
            "Filter commands by name, walk results with arrows while typing, press Enter to run.",
        );
        // The arrows walk the lines while the user types, and Enter runs the marked one.
        let palette = finder(&self.query, self.palette_lines())
            .placeholder("Type a command...")
            .named("Command search")
            .focused();
        scroll(
            column((
                intro.max_width(PALETTE_WIDTH).stands(Align::Center),
                card(palette).max_width(PALETTE_WIDTH).width(share(1.0)).stands(Align::Center),
                self.last_command.get().map(ran_banner),
            ))
            .gap(Space::Medium)
            .pad(Space::Large)
            .align(Align::Center),
        )
    }
}

impl CommandPalette {
    fn palette_lines(&self) -> Vec<View> {
        let query = self.query.get();
        let found: Vec<&Command> =
            COMMANDS.iter().filter(|command| matches_query(command.label, &query)).collect();
        if found.is_empty() {
            return vec![empty(
                Icon::MAGNIFYING_GLASS,
                "No commands found",
                "Try another word such as clip, bookmark, export or mic.",
            )];
        }
        let mut lines = Vec::new();
        for group in found.chunk_by(|command, next| command.group == next.group) {
            lines.push(group_title(group[0].group));
            lines.extend(group.iter().map(|command| command_line(command, &query)));
        }
        lines
    }

    fn run_command(&self, id: &'static str) {
        let command = COMMANDS.iter().find(|command| command.id == id);
        self.last_command.set(command.map(|command| command.label));
    }
}

fn ran_banner(command_label: &str) -> View {
    row((
        icon(Icon::CHECK_CIRCLE).size(16.0).ink(Tone::Good),
        small(format!("Ran command: {command_label}")),
    ))
    .gap(Space::Small)
    .pad(Pads::of(12.0, 6.0))
    .corners(Corners::Control)
    .fill(Color::Tone(Tone::Good).faded(0.12))
    .max_width(PALETTE_WIDTH)
    .stands(Align::Center)
}

fn group_title(group: &str) -> View {
    small(group.to_uppercase()).muted().strong().pad(Pads::each([8.0, 10.0, 2.0, 10.0]))
}

fn command_line(command: &Command, query: &str) -> View {
    let face = row((
        icon(command.icon.clone()).size(16.0).ink(Color::Muted),
        text(highlighted(command.label, query)).grow(),
        kit::keycaps(command.shortcut),
    ))
    .gap(Space::Medium)
    .align(Align::Center)
    .pad(Pads::of(10.0, 8.0));
    pressable(command.label, face)
        .on_click(CommandPalette::run_command.with(command.id))
        .key(command.id)
}

/// Whether the letters of the query stand in the label in this order, others between them or not.
fn matches_query(label: &str, query: &str) -> bool {
    let label = label.to_lowercase();
    let mut label_letters = label.chars();
    let query = query.trim().to_lowercase();
    query.chars().all(|wanted| label_letters.any(|letter| letter == wanted))
}

/// The label in pieces, those that matched the query lit up.
fn highlighted(label: &str, query: &str) -> Vec<Piece> {
    let query = query.trim().to_lowercase();
    let mut wanted_letters = query.chars().peekable();
    let mut pieces = Vec::new();
    let mut letters = String::new();
    let mut are_matched = false;
    for letter in label.chars() {
        let lowercase = letter.to_lowercase().next().unwrap_or(letter);
        let is_match = wanted_letters.next_if_eq(&lowercase).is_some();
        if is_match != are_matched && !letters.is_empty() {
            pieces.push(label_piece(std::mem::take(&mut letters), are_matched));
        }
        letters.push(letter);
        are_matched = is_match;
    }
    pieces.push(label_piece(letters, are_matched));
    pieces
}

fn label_piece(letters: String, are_matched: bool) -> Piece {
    if !are_matched {
        return piece(letters);
    }
    piece(letters).strong().ink(Tone::Accent).fill(Color::Tone(Tone::Accent).faded(0.18))
}

#[cfg(test)]
mod tests {
    use backspin::test::TestApp;

    use crate::Workbench;

    #[test]
    fn palette_groups_highlights_keyboard_walk_and_empty() {
        let mut app = TestApp::<Workbench>::new();
        let mut page = app.page("palette");
        assert!(page.sees("RECORDING"));
        assert!(page.sees("CLIPS"));
        assert!(page.sees("Ctrl"));
        assert!(page.sees("F9"));
        page.shot("palette");
        page.sized(380.0, 760.0).shot("palette-narrow");

        page.sized(1100.0, 760.0);
        page.types("tr");
        page.shot("palette-filtered");
        page.click("Open trim editor");
        assert!(page.sees("Ran command: Open trim editor"));

        page.types("zzzz");
        assert!(page.sees("No commands found"));
        page.shot("palette-empty");
    }
}

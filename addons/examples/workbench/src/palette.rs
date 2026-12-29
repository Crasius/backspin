use backspin::prelude::*;

use crate::Workbench;

struct CommandItem {
    id: &'static str,
    group: &'static str,
    label: &'static str,
    shortcut: &'static str,
    icon: Icon,
}

const COMMANDS: &[CommandItem] = &[
    CommandItem {
        id: "save-clip",
        group: "Recording",
        label: "Save last 30 seconds",
        shortcut: "Ctrl+Shift+S",
        icon: Icon::RECORD,
    },
    CommandItem {
        id: "bookmark",
        group: "Recording",
        label: "Drop timeline bookmark",
        shortcut: "F9",
        icon: Icon::BOOKMARK_SIMPLE,
    },
    CommandItem {
        id: "trim-clip",
        group: "Clips",
        label: "Open trim editor",
        shortcut: "T",
        icon: Icon::SCISSORS,
    },
    CommandItem {
        id: "export-phone",
        group: "Clips",
        label: "Export portable copy for phone",
        shortcut: "Ctrl+E",
        icon: Icon::EXPORT,
    },
    CommandItem {
        id: "mute-mic",
        group: "Audio",
        label: "Toggle microphone track",
        shortcut: "Ctrl+M",
        icon: Icon::MICROPHONE_SLASH,
    },
    CommandItem {
        id: "audio-mix",
        group: "Audio",
        label: "Adjust game and voice mix",
        shortcut: "Ctrl+Shift+A",
        icon: Icon::SLIDERS_HORIZONTAL,
    },
];

fn matches_query(label: &str, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let lower = label.to_lowercase();
    if lower.contains(&q) {
        return true;
    }
    let mut chars = q.chars();
    let mut want = chars.next();
    for ch in lower.chars() {
        if Some(ch) == want {
            want = chars.next();
            if want.is_none() {
                return true;
            }
        }
    }
    false
}

fn highlighted_pieces(label: &str, query: &str) -> Vec<Piece> {
    let q: Vec<char> = query.trim().to_lowercase().chars().collect();
    if q.is_empty() {
        return vec![piece(label)];
    }
    let mut out = Vec::new();
    let mut qi = 0;
    let mut plain = String::new();
    let mut marked = String::new();
    let flush_plain = |buf: &mut String, out: &mut Vec<Piece>| {
        if !buf.is_empty() {
            out.push(piece(std::mem::take(buf)));
        }
    };
    let flush_marked = |buf: &mut String, out: &mut Vec<Piece>| {
        if !buf.is_empty() {
            out.push(
                piece(std::mem::take(buf))
                    .strong()
                    .ink(Tone::Accent)
                    .fill(Color::Tone(Tone::Accent).faded(0.18)),
            );
        }
    };
    for ch in label.chars() {
        let lower = ch.to_lowercase().next().unwrap_or(ch);
        if qi < q.len() && lower == q[qi] {
            flush_plain(&mut plain, &mut out);
            marked.push(ch);
            qi += 1;
        } else {
            flush_marked(&mut marked, &mut out);
            plain.push(ch);
        }
    }
    flush_plain(&mut plain, &mut out);
    flush_marked(&mut marked, &mut out);
    out
}

impl Workbench {
    pub fn palette_page(&self) -> View {
        let query = self.palette_query.get();
        let filtered: Vec<&CommandItem> =
            COMMANDS.iter().filter(|own| matches_query(own.label, &query)).collect();
        let active = self.palette_active.get().min(filtered.len().saturating_sub(1));
        let last_run = self.palette_ran.get();

        let body = if filtered.is_empty() {
            vec![empty(
                Icon::MAGNIFYING_GLASS,
                "No commands found",
                "Try another word such as clip, bookmark, export or mic.",
            )]
        } else {
            let mut rows = Vec::new();
            let mut current_group = "";
            for (idx, cmd) in filtered.iter().enumerate() {
                if cmd.group != current_group {
                    current_group = cmd.group;
                    rows.push(
                        small(cmd.group.to_uppercase())
                            .muted()
                            .strong()
                            .pad(Pads { top: 8.0.into(), bottom: 2.0.into(), ..Pads::of(10.0, 0.0) }),
                    );
                }
                let is_active = idx == active;
                let line = pressable(
                    cmd.label,
                    row((
                        icon(cmd.icon.clone()).size(16.0).ink(if is_active {
                            Color::Tone(Tone::Accent)
                        } else {
                            Color::Muted
                        }),
                        text(highlighted_pieces(cmd.label, &query)).grow(),
                        kit::keycaps(cmd.shortcut),
                    ))
                    .gap(Space::Medium)
                    .align(Align::Center)
                    .pad(Pads::of(10.0, 8.0))
                    .corners(Corners::Control)
                    .when(is_active, |own| {
                        own.fill(Color::Tone(Tone::Accent).faded(0.14))
                            .edge(1.0, Color::Tone(Tone::Accent).faded(0.45))
                    })
                    .when(Hover & !Selected, |own| own.fill(Color::HOVER)),
                )
                .selected(is_active)
                .on_click(Self::palette_run_id.with(cmd.id))
                .key(cmd.id);
                rows.push(line);
            }
            rows
        };

        let search_input = field(&self.palette_query)
            .icon(Icon::MAGNIFYING_GLASS)
            .placeholder("Type a command...")
            .named("Command search")
            .focused()
            .on_submit(Self::palette_submit)
            .on(Key::DOWN, Self::palette_next)
            .on(Key::UP, Self::palette_prev);

        let palette_box = card(
            column((search_input, divider(), column(body).gap(2.0))).gap(Space::Small),
        )
        .max_width(640.0)
        .width(share(1.0))
        .stands(Align::Center);

        let ran_banner = last_run.map(|name| {
            row((
                icon(Icon::CHECK_CIRCLE).size(16.0).ink(Tone::Good),
                small(format!("Ran command: {name}")),
            ))
            .gap(Space::Small)
            .pad(Pads::of(12.0, 6.0))
            .corners(Corners::Control)
            .fill(Color::Tone(Tone::Good).faded(0.12))
            .max_width(640.0)
            .stands(Align::Center)
        });

        scroll(
            column((
                column((
                    title("Command Palette"),
                    small("Filter commands by name, walk results with arrows while typing, press Enter to run.")
                        .muted(),
                ))
                .gap(2.0)
                .max_width(640.0)
                .stands(Align::Center),
                palette_box,
                ran_banner,
            ))
            .gap(Space::Medium)
            .pad(Space::Large)
            .align(Align::Center),
        )
    }

    fn palette_next(&self) {
        let query = self.palette_query.get();
        let count = COMMANDS.iter().filter(|own| matches_query(own.label, &query)).count();
        if count > 0 {
            self.palette_active.update(|i| *i = (*i + 1) % count);
        }
    }

    fn palette_prev(&self) {
        let query = self.palette_query.get();
        let count = COMMANDS.iter().filter(|own| matches_query(own.label, &query)).count();
        if count > 0 {
            self.palette_active.update(|i| *i = if *i == 0 { count - 1 } else { *i - 1 });
        }
    }

    fn palette_submit(&self, _text: String) {
        let query = self.palette_query.get();
        let filtered: Vec<&CommandItem> =
            COMMANDS.iter().filter(|own| matches_query(own.label, &query)).collect();
        let active = self.palette_active.get().min(filtered.len().saturating_sub(1));
        if let Some(cmd) = filtered.get(active) {
            self.palette_ran.set(Some(cmd.label.to_owned()));
        }
    }

    fn palette_run_id(&self, id: &'static str) {
        if let Some(cmd) = COMMANDS.iter().find(|own| own.id == id) {
            self.palette_ran.set(Some(cmd.label.to_owned()));
        }
    }
}

#[cfg(test)]
mod tests {
    use backspin::contract::view::{On, Value};
    use backspin::prelude::Key;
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
        page.by_hand("Command search", Key::DOWN);
        page.change(On::Submit, Value::Text("tr".into()));
        assert!(page.sees("Ran command:"));

        page.types("zzzz");
        assert!(page.sees("No commands found"));
        page.shot("palette-empty");
    }
}

use backspin::prelude::*;

use crate::Workbench;

const MAX_SECS: u32 = 60;

#[derive(Clone, Debug)]
pub struct MomentItem {
    pub id: &'static str,
    pub title: &'static str,
    pub secs: u32,
    pub tone: Tone,
    pub icon: Icon,
}

const SHELF: &[MomentItem] = &[
    MomentItem {
        id: "m1",
        title: "Triple on A",
        secs: 14,
        tone: Tone::Accent,
        icon: Icon::CROSSHAIR,
    },
    MomentItem { id: "m2", title: "Clutch 1v3", secs: 22, tone: Tone::Good, icon: Icon::TROPHY },
    MomentItem {
        id: "m3",
        title: "Flick headshot",
        secs: 8,
        tone: Tone::Warning,
        icon: Icon::LIGHTNING,
    },
    MomentItem {
        id: "m4",
        title: "Final round hold",
        secs: 19,
        tone: Tone::Accent,
        icon: Icon::FIRE,
    },
    MomentItem { id: "m5", title: "Overtime ace", secs: 26, tone: Tone::Good, icon: Icon::STAR },
];

pub fn initial_strip() -> Vec<&'static str> {
    vec!["m1", "m2", "m3"]
}

fn find_moment(id: &str) -> Option<&'static MomentItem> {
    SHELF.iter().find(|m| m.id == id)
}

impl Workbench {
    pub fn montage_page(&self) -> View {
        let strip_ids = self.montage_strip.get();
        let qr_open = self.montage_qr_open.get();

        let strip_items: Vec<&MomentItem> =
            strip_ids.iter().filter_map(|id| find_moment(id)).collect();
        let total_secs: u32 = strip_items.iter().map(|m| m.secs).sum();
        let is_over = total_secs > MAX_SECS;

        let shelf_cards: Vec<View> = SHELF
            .iter()
            .map(|m| {
                let in_strip = strip_ids.contains(&m.id);
                row((
                    icon(m.icon.clone()).size(16.0).ink(m.tone),
                    column((
                        label(m.title),
                        small(format!("{}s highlight", m.secs)).muted().number(),
                    ))
                    .gap(2.0)
                    .grow(),
                    button(if in_strip { "Added" } else { "Add" })
                        .quiet()
                        .disabled(if in_strip { "Already in montage" } else { "" })
                        .on_click(Self::montage_add.with(m.id)),
                ))
                .gap(Space::Small)
                .align(Align::Center)
                .pad(Space::Small)
                .corners(Corners::Card)
                .fill(Color::Surface)
                .edge(1.0, Color::Line)
                .when(Hover, |s| s.fill([Color::Surface, Color::HOVER]))
                .named(m.title)
                .drags(m.id)
                .key(m.id)
            })
            .collect();

        let shelf_panel = card((
            heading("Moment Shelf"),
            small("Drag moments to the montage strip or click Add.").muted(),
            column(shelf_cards).gap(Space::Small),
        ))
        .gap(Space::Small)
        .width(280.0)
        .when(narrow(720.0), |s| s.width(share(1.0)));

        let strip_blocks: Vec<View> = strip_items
            .iter()
            .map(|m| {
                let color = Color::Tone(m.tone);
                column((
                    row((
                        label(m.title).one_line().grow(),
                        button("")
                            .icon(Icon::X)
                            .quiet()
                            .named(format!("Remove {}", m.title))
                            .on_click(Self::montage_remove.with(m.id)),
                    ))
                    .align(Align::Center),
                    spacer(),
                    small(format!("{}s", m.secs)).number().strong(),
                ))
                .pad(Space::Small)
                .height(92.0)
                .min_width(64.0)
                .grow_by(m.secs as f32)
                .corners(Corners::Control)
                .fill([Color::Surface, color.faded(0.22)])
                .edge(1.5, color.faded(0.75))
                .named(format!("Strip {}", m.title))
                .drags(m.id)
                .takes_order("Move here", Self::montage_reorder.with(m.id))
                .key(m.id)
            })
            .collect();

        let strip_area = if strip_blocks.is_empty() {
            column(empty(
                Icon::FILM_STRIP,
                "Drop moments here",
                "Drag any moment from the shelf on the left.",
            ))
            .min_height(132.0)
        } else {
            row(strip_blocks).gap(6.0).min_height(110.0)
        }
        .pad(Space::Medium)
        .corners(Corners::Card)
        .fill(Color::GROUND)
        .edge(1.5, Color::Line)
        .named("Montage strip")
        .takes_items("Add to montage strip", Self::montage_drop_strip)
        .when(DropOver, |s| s.edge(2.0, Tone::Accent).fill(Color::Tone(Tone::Accent).faded(0.10)));

        let foot_summary = card((
            row((
                column((
                    label(format!("Total length: {total_secs}s / {MAX_SECS}s"))
                        .number()
                        .tone(if is_over { Tone::Bad } else { Tone::Neutral }),
                    small("Block widths scale to each moment's duration.").muted(),
                ))
                .gap(2.0)
                .grow(),
                button(if qr_open { "Hide phone QR" } else { "Send to phone" })
                    .primary()
                    .icon(Icon::EXPORT)
                    .on_click(Self::montage_toggle_qr),
            ))
            .gap(Space::Small)
            .when(narrow(460.0), Roomed::down),
            progress((total_secs as f32 / MAX_SECS as f32).min(1.0)),
            is_over.then(|| {
                message(format!(
                    "Montage is {}s over the 60s phone sharing limit. Remove or shorten a moment.",
                    total_secs - MAX_SECS
                ))
                .tone(Tone::Warning)
            }),
        ))
        .gap(Space::Small);

        let qr_panel = qr_open.then(|| {
            card((
                row((
                    heading("Send montage to your phone").grow(),
                    button("Close").quiet().on_click(Self::montage_toggle_qr),
                ))
                .align(Align::Center),
                row((
                    qr("http://192.168.1.42:7841/montage/friday-reel.mp4").size(136.0),
                    column((
                        label("Scan with your phone camera"),
                        small("Stays on your local home Wi-Fi. No upload or account required.")
                            .muted(),
                        small(format!(
                            "{} moments · {}s · H.264 1080p",
                            strip_items.len(),
                            total_secs
                        ))
                        .number()
                        .muted(),
                    ))
                    .gap(6.0)
                    .grow(),
                ))
                .gap(Space::Medium)
                .when(narrow(420.0), Roomed::down),
            ))
            .gap(Space::Small)
        });

        let right_side = column((
            card((
                row((
                    heading("Montage Strip").grow(),
                    chip(format!("{} clips", strip_items.len())).number(),
                ))
                .align(Align::Center),
                strip_area,
            ))
            .gap(Space::Small),
            foot_summary,
            qr_panel,
        ))
        .gap(Space::Medium)
        .grow();

        scroll(
            column((
                column((
                    title("Montage Builder"),
                    small("Drag highlights from the shelf into the strip, watch the total length, and beam to your phone.")
                        .muted(),
                ))
                .gap(2.0),
                column((shelf_panel, right_side))
                    .gap(Space::Large)
                    .when(wide(760.0), Roomed::across),
            ))
            .gap(Space::Medium)
            .pad(Space::Large),
        )
    }

    fn montage_add(&self, id: &'static str) {
        self.montage_strip.update(|all| {
            if !all.contains(&id) {
                all.push(id);
            }
        });
    }

    fn montage_remove(&self, id: &'static str) {
        self.montage_strip.update(|all| all.retain(|&x| x != id));
    }

    fn montage_toggle_qr(&self) {
        self.montage_qr_open.update(|o| *o = !*o);
    }

    fn montage_drop_strip(&self, carried: Carried) {
        for raw in carried.all() {
            if let Some(m) = find_moment(raw) {
                self.montage_add(m.id);
            }
        }
    }

    fn montage_reorder(&self, target_id: &'static str, carried: Carried) {
        let Some(moved) = find_moment(&carried.item) else { return };
        if moved.id == target_id {
            return;
        }
        self.montage_strip.update(|all| {
            all.retain(|&x| x != moved.id);
            if let Some(pos) = all.iter().position(|&x| x == target_id) {
                let at = if carried.spot == Spot::After { pos + 1 } else { pos };
                all.insert(at, moved.id);
            } else {
                all.push(moved.id);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use backspin::contract::view::Spot;
    use backspin::test::TestApp;

    use crate::Workbench;

    #[test]
    fn montage_drag_from_shelf_warn_over_limit_and_qr_panel() {
        let mut app = TestApp::<Workbench>::new();
        let mut page = app.page("montage");
        assert!(page.sees("Total length: 44s / 60s"));
        page.shot("montage");
        page.sized(380.0, 760.0).shot("montage-narrow");

        page.sized(1100.0, 760.0);
        // Drag a 26s moment from the shelf onto the strip -> 70s > 60s triggers warning.
        assert!(page.drag("Overtime ace", Spot::On, "Montage strip").is_ok());
        assert!(page.sees("Total length: 70s / 60s"));
        assert!(page.sees("10s over the 60s phone sharing limit"));

        // Open phone QR panel and capture it.
        page.click("Send to phone");
        assert!(page.sees("Send montage to your phone"));
        page.shot("montage-over-qr");
    }
}

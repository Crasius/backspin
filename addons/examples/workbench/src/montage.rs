//! A montage put together from a shelf of moments, with its length and a code for the phone.
//! Shows `drags` and `takes_items`, `grow_by` for widths, `empty`, `message` and `qr`.

use backspin::prelude::*;

use crate::Workbench;

const MAX_SECS: u16 = 60;

#[derive(Clone, Debug)]
pub struct MomentItem {
    pub id: &'static str,
    pub title: &'static str,
    pub secs: u16,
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

        let items: Vec<&MomentItem> = strip_ids.iter().filter_map(|id| find_moment(id)).collect();
        let total_secs: u16 = items.iter().map(|m| m.secs).sum();

        let strip = card((
            row((heading("Montage Strip").grow(), chip(format!("{} clips", items.len())).number()))
                .align(Align::Center),
            Self::strip_area(&items),
        ))
        .gap(Space::Small);
        let right_side = column((
            strip,
            Self::length_summary(total_secs, qr_open),
            qr_open.then(|| Self::qr_panel(items.len(), total_secs)),
        ))
        .gap(Space::Medium)
        .grow();

        let intro = column((
            title("Montage Builder"),
            small("Drag highlights from the shelf into the strip, watch the total length, and beam to your phone.")
                .muted(),
        ))
        .gap(2.0);
        scroll(
            column((
                intro,
                column((Self::shelf(&strip_ids), right_side))
                    .gap(Space::Large)
                    .when(wide(760.0), Roomed::across),
            ))
            .gap(Space::Medium)
            .pad(Space::Large),
        )
    }

    /// The moments that can go into the strip.
    fn shelf(in_strip: &[&str]) -> View {
        let cards: Vec<View> = SHELF
            .iter()
            .map(|moment| Self::shelf_card(moment, in_strip.contains(&moment.id)))
            .collect();
        card((
            heading("Moment Shelf"),
            small("Drag moments to the montage strip or click Add.").muted(),
            column(cards).gap(Space::Small),
        ))
        .gap(Space::Small)
        .width(280.0)
        .when(narrow(720.0), |s| s.width(share(1.0)))
    }

    fn shelf_card(moment: &'static MomentItem, is_in_strip: bool) -> View {
        let words = column((
            label(moment.title),
            small(format!("{}s highlight", moment.secs)).muted().number(),
        ))
        .gap(2.0)
        .grow();
        let add = button(if is_in_strip { "Added" } else { "Add" })
            .quiet()
            .disabled(if is_in_strip { "Already in montage" } else { "" })
            .on_click(Self::montage_add.with(moment.id));
        row((icon(moment.icon.clone()).size(16.0).ink(moment.tone), words, add))
            .gap(Space::Small)
            .align(Align::Center)
            .pad(Space::Small)
            .corners(Corners::Card)
            .fill(Color::Surface)
            .edge(1.0, Color::Line)
            .when(Hover, |s| s.fill([Color::Surface, Color::HOVER]))
            .named(moment.title)
            .drags(moment.id)
            .key(moment.id)
    }

    /// The strip itself, which takes moments and keeps their order.
    fn strip_area(items: &[&'static MomentItem]) -> View {
        let blocks: Vec<View> = items.iter().map(|moment| Self::strip_block(moment)).collect();
        if blocks.is_empty() {
            column(empty(
                Icon::FILM_STRIP,
                "Drop moments here",
                "Drag any moment from the shelf on the left.",
            ))
            .min_height(132.0)
        } else {
            row(blocks).gap(6.0).min_height(110.0)
        }
        .pad(Space::Medium)
        .corners(Corners::Card)
        .fill(Color::GROUND)
        .edge(1.5, Color::Line)
        .named("Montage strip")
        .takes_items("Add to montage strip", Self::montage_drop_strip)
        .when(DropOver, |s| s.edge(2.0, Tone::Accent).fill(Color::Tone(Tone::Accent).faded(0.10)))
    }

    fn strip_block(moment: &'static MomentItem) -> View {
        let color = Color::Tone(moment.tone);
        let remove = button("")
            .icon(Icon::X)
            .quiet()
            .named(format!("Remove {}", moment.title))
            .on_click(Self::montage_remove.with(moment.id));
        column((
            row((label(moment.title).one_line().grow(), remove)).align(Align::Center),
            spacer(),
            small(format!("{}s", moment.secs)).number().strong(),
        ))
        .pad(Space::Small)
        .height(92.0)
        .min_width(64.0)
        .grow_by(f32::from(moment.secs))
        .corners(Corners::Control)
        .fill([Color::Surface, color.faded(0.22)])
        .edge(1.5, color.faded(0.75))
        .named(format!("Strip {}", moment.title))
        .drags(moment.id)
        .takes_order("Move here", Self::montage_reorder.with(moment.id))
        .key(moment.id)
    }

    /// How long the montage is, against what a phone takes, and the way there.
    fn length_summary(total_secs: u16, qr_open: bool) -> View {
        let is_over = total_secs > MAX_SECS;
        let words =
            column((
                label(format!("Total length: {total_secs}s / {MAX_SECS}s"))
                    .number()
                    .tone(if is_over { Tone::Bad } else { Tone::Neutral }),
                small("Block widths scale to each moment's duration.").muted(),
            ))
            .gap(2.0)
            .grow();
        let send = button(if qr_open { "Hide phone QR" } else { "Send to phone" })
            .primary()
            .icon(Icon::EXPORT)
            .on_click(Self::montage_toggle_qr);
        card((
            row((words, send)).gap(Space::Small).when(narrow(460.0), Roomed::down),
            progress((f32::from(total_secs) / f32::from(MAX_SECS)).min(1.0)),
            is_over.then(|| {
                message(format!(
                    "Montage is {}s over the 60s phone sharing limit. Remove or shorten a moment.",
                    total_secs - MAX_SECS
                ))
                .tone(Tone::Warning)
            }),
        ))
        .gap(Space::Small)
    }

    fn qr_panel(moments: usize, total_secs: u16) -> View {
        let head = row((
            heading("Send montage to your phone").grow(),
            button("Close").quiet().on_click(Self::montage_toggle_qr),
        ))
        .align(Align::Center);
        let words = column((
            label("Scan with your phone camera"),
            small("Stays on your local home Wi-Fi. No upload or account required.").muted(),
            small(format!("{moments} moments · {total_secs}s · H.264 1080p")).number().muted(),
        ))
        .gap(6.0)
        .grow();
        let code = qr("http://192.168.1.42:7841/montage/friday-reel.mp4").size(136.0);
        card((head, row((code, words)).gap(Space::Medium).when(narrow(420.0), Roomed::down)))
            .gap(Space::Small)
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

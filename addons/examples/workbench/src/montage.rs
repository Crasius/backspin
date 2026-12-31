//! A montage put together from a shelf of moments, with its length and a code for the phone.
//! Shows `drags` and `takes_items`, `grow_by` for widths, `empty`, `message` and `qr`.

use backspin::prelude::*;

use crate::lists::insert_beside;
use crate::page_intro;

/// The longest montage that can be sent to a phone, in seconds.
const PHONE_LIMIT: u16 = 60;

struct Highlight {
    id: &'static str,
    title: &'static str,
    seconds: u16,
    tone: Tone,
    icon: Icon,
}

/// All highlights there are to choose from.
static SHELF: [Highlight; 5] = [
    Highlight {
        id: "m1",
        title: "Triple on A",
        seconds: 14,
        tone: Tone::Accent,
        icon: Icon::CROSSHAIR,
    },
    Highlight { id: "m2", title: "Clutch 1v3", seconds: 22, tone: Tone::Good, icon: Icon::TROPHY },
    Highlight {
        id: "m3",
        title: "Flick headshot",
        seconds: 8,
        tone: Tone::Warning,
        icon: Icon::LIGHTNING,
    },
    Highlight {
        id: "m4",
        title: "Final round hold",
        seconds: 19,
        tone: Tone::Accent,
        icon: Icon::FIRE,
    },
    Highlight { id: "m5", title: "Overtime ace", seconds: 26, tone: Tone::Good, icon: Icon::STAR },
];

fn first_strip() -> Vec<&'static str> {
    vec!["m1", "m2", "m3"]
}

/// The moments to choose from, and the montage made of them.
#[component]
pub struct MontageBuilder {
    /// The ids of the moments in the montage, in their order.
    #[default(first_strip())]
    strip: State<Vec<&'static str>>,
    shows_phone_code: State<bool>,
}

impl Component for MontageBuilder {
    fn view(&self) -> View {
        let intro = page_intro(
            "Montage Builder",
            "Drag highlights from the shelf into the strip, watch the total length, and beam to your phone.",
        );
        let strip: Vec<&Highlight> =
            self.strip.get().into_iter().filter_map(find_highlight).collect();
        let total_seconds: u16 = strip.iter().map(|highlight| highlight.seconds).sum();
        let shows_phone_code = self.shows_phone_code.get();

        let montage = column((
            strip_card(&strip),
            length_card(total_seconds, shows_phone_code),
            shows_phone_code.then(|| phone_card(strip.len(), total_seconds)),
        ))
        .gap(Space::Medium)
        .grow();
        let shelf_and_montage = column((self.shelf_card(), montage))
            .gap(Space::Large)
            .when(wide(760.0), Roomed::across);
        scroll(column((intro, shelf_and_montage)).gap(Space::Medium).pad(Space::Large))
    }
}

impl MontageBuilder {
    /// The highlights that can go into the strip.
    fn shelf_card(&self) -> View {
        let strip_ids = self.strip.get();
        let lines = SHELF.iter().map(|highlight| {
            let is_in_strip = strip_ids.contains(&highlight.id);
            shelf_line(highlight, is_in_strip)
        });
        card((
            heading("Moment Shelf"),
            small("Drag moments to the montage strip or click Add.").muted(),
            column(lines).gap(Space::Small),
        ))
        .gap(Space::Small)
        .width(280.0)
        .when(narrow(720.0), |look| look.width(share(1.0)))
    }

    fn add_to_strip(&self, id: &'static str) {
        self.strip.update(|strip_ids| {
            if !strip_ids.contains(&id) {
                strip_ids.push(id);
            }
        });
    }

    fn remove_from_strip(&self, id: &'static str) {
        self.strip.update(|strip_ids| strip_ids.retain(|strip_id| *strip_id != id));
    }

    fn drop_on_strip(&self, carried: Carried) {
        for highlight in carried.all().filter_map(find_highlight) {
            self.add_to_strip(highlight.id);
        }
    }

    fn drop_beside(&self, target_id: &'static str, carried: Carried) {
        let Some(moved) = find_highlight(&carried.item) else { return };
        if moved.id == target_id {
            return;
        }
        self.strip.update(|strip_ids| {
            strip_ids.retain(|id| *id != moved.id);
            insert_beside(strip_ids, vec![moved.id], carried.spot, |id| *id == target_id);
        });
    }

    fn show_or_hide_phone_code(&self) {
        self.shows_phone_code.update(|is_shown| *is_shown = !*is_shown);
    }
}

fn shelf_line(highlight: &'static Highlight, is_in_strip: bool) -> View {
    let words = column((
        label(highlight.title),
        small(format!("{}s highlight", highlight.seconds)).muted().number(),
    ))
    .gap(2.0);
    let add = button(if is_in_strip { "Added" } else { "Add" })
        .quiet()
        .disabled(if is_in_strip { "Already in montage" } else { "" })
        .on_click(MontageBuilder::add_to_strip.with(highlight.id));
    row((icon(highlight.icon.clone()).size(16.0).ink(highlight.tone), words.grow(), add))
        .gap(Space::Small)
        .align(Align::Center)
        .pad(Space::Small)
        .corners(Corners::Card)
        .fill(Color::Surface)
        .edge(1.0, Color::Line)
        .when(Hover, |look| look.fill([Color::Surface, Color::HOVER]))
        .named(highlight.title)
        .drags(highlight.id)
        .key(highlight.id)
}

fn strip_card(strip: &[&'static Highlight]) -> View {
    let clip_count = chip(format!("{} clips", strip.len())).number();
    let header = row((heading("Montage Strip").grow(), clip_count)).align(Align::Center);
    card((header, strip_area(strip))).gap(Space::Small)
}

/// The strip itself, which takes highlights and keeps their order.
fn strip_area(strip: &[&'static Highlight]) -> View {
    let content = if strip.is_empty() {
        let hint = "Drag any moment from the shelf on the left.";
        column(empty(Icon::FILM_STRIP, "Drop moments here", hint)).min_height(132.0)
    } else {
        row(strip.iter().map(|highlight| strip_block(highlight))).gap(6.0).min_height(110.0)
    };
    content
        .pad(Space::Medium)
        .corners(Corners::Card)
        .fill(Color::GROUND)
        .edge(1.5, Color::Line)
        .named("Montage strip")
        .takes_items("Add to montage strip", MontageBuilder::drop_on_strip)
        .when(DropOver, |look| {
            look.edge(2.0, Tone::Accent).fill(Color::Tone(Tone::Accent).faded(0.10))
        })
}

/// A highlight in the strip, as wide as it is long.
fn strip_block(highlight: &'static Highlight) -> View {
    let remove = button("")
        .icon(Icon::X)
        .quiet()
        .named(format!("Remove {}", highlight.title))
        .on_click(MontageBuilder::remove_from_strip.with(highlight.id));
    let header = row((label(highlight.title).one_line().grow(), remove)).align(Align::Center);
    let length = small(format!("{}s", highlight.seconds)).number().strong();
    let color = Color::Tone(highlight.tone);
    column((header, spacer(), length))
        .pad(Space::Small)
        .height(92.0)
        .min_width(64.0)
        .grow_by(f32::from(highlight.seconds))
        .corners(Corners::Control)
        .fill([Color::Surface, color.faded(0.22)])
        .edge(1.5, color.faded(0.75))
        .named(format!("Strip {}", highlight.title))
        .drags(highlight.id)
        .takes_order("Move here", MontageBuilder::drop_beside.with(highlight.id))
        .key(highlight.id)
}

/// How long the montage is, against what a phone takes, and the way there.
fn length_card(total_seconds: u16, shows_phone_code: bool) -> View {
    let is_too_long = total_seconds > PHONE_LIMIT;
    let total = label(format!("Total length: {total_seconds}s / {PHONE_LIMIT}s"))
        .number()
        .tone(if is_too_long { Tone::Bad } else { Tone::Neutral });
    let hint = small("Block widths scale to each moment's duration.").muted();
    let words = column((total, hint)).gap(2.0);
    let send = button(if shows_phone_code { "Hide phone QR" } else { "Send to phone" })
        .primary()
        .icon(Icon::EXPORT)
        .on_click(MontageBuilder::show_or_hide_phone_code);
    let share_of_limit = (f32::from(total_seconds) / f32::from(PHONE_LIMIT)).min(1.0);
    card((
        row((words.grow(), send)).gap(Space::Small).when(narrow(460.0), Roomed::down),
        progress(share_of_limit),
        is_too_long.then(|| too_long_warning(total_seconds - PHONE_LIMIT)),
    ))
    .gap(Space::Small)
}

fn too_long_warning(seconds_over: u16) -> View {
    message(format!(
        "Montage is {seconds_over}s over the {PHONE_LIMIT}s phone sharing limit. Remove or shorten a moment."
    ))
    .tone(Tone::Warning)
}

/// The code a phone scans to fetch the montage.
fn phone_card(highlight_count: usize, total_seconds: u16) -> View {
    let close = button("Close").quiet().on_click(MontageBuilder::show_or_hide_phone_code);
    let header = row((heading("Send montage to your phone").grow(), close)).align(Align::Center);
    let facts = format!("{highlight_count} moments · {total_seconds}s · H.264 1080p");
    let words = column((
        label("Scan with your phone camera"),
        small("Stays on your local home Wi-Fi. No upload or account required.").muted(),
        small(facts).number().muted(),
    ))
    .gap(6.0);
    let code = qr("http://192.168.1.42:7841/montage/friday-reel.mp4").size(136.0);
    let code_and_words =
        row((code, words.grow())).gap(Space::Medium).when(narrow(420.0), Roomed::down);
    card((header, code_and_words)).gap(Space::Small)
}

fn find_highlight(id: &str) -> Option<&'static Highlight> {
    SHELF.iter().find(|highlight| highlight.id == id)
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

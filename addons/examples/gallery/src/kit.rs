//! Ready made components.

use backspin::prelude::*;

use crate::Gallery;
use crate::specimen::{Specimen, specimen};

pub(crate) const ALL: &[Specimen] = &[
    specimen!(chart, "Chart"),
    specimen!(chart_lines, "Chart with two lines").of("chart"),
    specimen!(bars, "Bars"),
    specimen!(spark, "Spark"),
    specimen!(ring, "Ring"),
    specimen!(shares, "Shares"),
    specimen!(track, "Track"),
    specimen!(tiles, "Tiles").room(560.0, 300.0),
    specimen!(swatches, "Swatches"),
    specimen!(rating, "Rating"),
    specimen!(knob, "Knob"),
    specimen!(steps, "Steps"),
    specimen!(avatar, "Avatar"),
    specimen!(presence, "Presence"),
    specimen!(feed, "Feed"),
    specimen!(counted, "Counted"),
    specimen!(banner, "Banner").room(520.0, 300.0),
    specimen!(foldout, "Foldout"),
    specimen!(carousel, "Carousel"),
    specimen!(compare, "Compare"),
    specimen!(breadcrumb, "Breadcrumb"),
    specimen!(keycaps, "Keycaps"),
];

const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

impl Gallery {
    fn chart(&self) -> impl IntoView {
        kit::chart("Clips a day").names(DAYS).line("Clips", [3.0, 8.0, 5.0, 9.0, 12.0, 7.0, 14.0])
    }

    fn chart_lines(&self) -> impl IntoView {
        kit::chart("Kills and deaths")
            .names(DAYS)
            .line("Kills", [14.0, 9.0, 21.0, 16.0, 11.0, 27.0, 19.0])
            .line_in(Tone::Bad, "Deaths", [8.0, 11.0, 6.0, 12.0, 10.0, 9.0, 13.0])
    }

    fn bars(&self) -> View {
        kit::bars([("Mon", 3.0), ("Tue", 8.0), ("Wed", 5.0), ("Thu", 0.0), ("Fri", 12.0)])
    }

    fn spark(&self) -> View {
        kit::spark([3.0, 8.0, 5.0, 9.0, 12.0, 7.0, 14.0])
    }

    fn ring(&self) -> View {
        kit::ring("Uploaded", 0.72)
    }

    fn shares(&self) -> View {
        kit::shares([("Won", 14.0, Tone::Good), ("Lost", 6.0, Tone::Bad)])
    }

    fn track(&self) -> View {
        let kill = |words: &str| icon(Icon::CROSSHAIR).size(18.0).ink(Tone::Accent).hint(words);
        kit::track([(0.12, kill("First blood")), (0.48, kill("Double kill")), (0.9, kill("Ace"))])
    }

    fn tiles(&self) -> View {
        let small = kit::tile("Small").line("Half the size, to send").icon(Icon::GLOBE);
        let original = kit::tile("Original").line("As it was recorded").icon(Icon::FILM_STRIP);
        kit::tiles(&self.quality, [small, original])
    }

    fn swatches(&self) -> View {
        let red = Color::Rgba(229, 72, 77, 255);
        let green = Color::Rgba(48, 164, 108, 255);
        let blue = Color::Rgba(0, 144, 255, 255);
        kit::swatches(&self.color, [("Red", red), ("Green", green), ("Blue", blue)])
    }

    fn rating(&self) -> View<f64> {
        kit::rating("How good was it?", &self.stars, 5)
    }

    fn knob(&self) -> View<f64> {
        kit::knob("Volume", &self.volume, 0.0..=100.0)
    }

    fn steps(&self) -> View {
        kit::steps(["Folder", "Quality", "Done"], 1)
    }

    fn avatar(&self) -> View {
        kit::avatar("Nova Quill", None)
    }

    fn presence(&self) -> View {
        kit::presence("Juno Pike", None, Tone::Good)
    }

    fn feed(&self) -> View {
        kit::feed([
            kit::happened("0:12", "First blood").line("across the river").tone(Tone::Accent),
            kit::happened("0:48", "Double kill"),
            kit::happened("1:05", "Ace").line("five in eleven seconds").tone(Tone::Good),
        ])
    }

    fn counted(&self) -> View {
        kit::counted(button("Friends").icon(Icon::USERS).on_click(Self::save), 3)
    }

    fn banner(&self) -> View {
        let free = button("Free some").on_click(Self::save);
        kit::banner(Tone::Warning, "The disk is nearly full", "12 GB are left.", free)
    }

    fn foldout(&self) -> View {
        kit::foldout("Details", (text("Kills 14, assists 6"), small("Round 21 was the best.")))
    }

    fn carousel(&self) -> View {
        let page = |title: &str, words: &str| {
            column((heading(title), text(words))).pad(Space::Large).fill(Color::Surface)
        };
        kit::carousel(
            "What is new",
            (
                page("Clips by themselves", "Every kill of a match is saved while you play."),
                page("A film in two clicks", "Pick clips and make one video of them."),
            ),
        )
    }

    fn compare(&self) -> View {
        let before = picture(asset("pictures/dusk.png")).ratio(16.0 / 9.0);
        let after = picture(asset("pictures/dawn.png")).ratio(16.0 / 9.0);
        kit::compare("Before and after", before, after)
    }

    fn breadcrumb(&self) -> View {
        kit::breadcrumb((kit::crumb("Games").on_click(Self::save), label("Ember Arena")))
    }

    fn keycaps(&self) -> View {
        kit::keycaps("Ctrl+Shift+R")
    }
}

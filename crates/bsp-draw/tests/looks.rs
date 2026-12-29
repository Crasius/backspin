//! A page of an add-on that says how each thing in it looks, every word for it once, as a picture
//! without a window. It is also written as a PNG into the test's folder
//! (`target/tmp/draw-looks.png`), for a look at it.

#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

use backspin::contract::view::Fit;
use backspin::prelude::*;
use backspin::test::TestApp;
use bsp_draw::{HIGH, Image, Pictures, draw};

/// As high as every picture is in points, and as wide as the page needs.
const SIZE: [u32; 2] = [3_840, 1_600];

const SKY: [(f32, Color); 3] = [
    (0.0, Color::Rgba(0x1B, 0x2A, 0x6B, 255)),
    (0.55, Color::Rgba(0xC4, 0x4E, 0x7D, 255)),
    (1.0, Color::Rgba(0xF6, 0xB2, 0x5C, 255)),
];
const RED: Color = Color::Rgba(0xE5, 0x48, 0x4D, 255);
const BLUE: Color = Color::Rgba(0x3E, 0x7B, 0xFA, 255);

/// A low sun over a dark sea, far at the right of a wide picture.
struct Sea;

impl Pictures for Sea {
    #[expect(clippy::cast_precision_loss, reason = "a small picture")]
    fn picture(&self, picture: &Picture) -> Option<Image> {
        if !matches!(picture, Picture::Asset(name) if name == "sea.png") {
            return None;
        }
        let (width, height) = (640_u32, 240_u32);
        let place = |at: u32| [(at % width) as f32, (at / width) as f32];
        let pixels = (0..width * height).flat_map(|at| {
            let [x, y] = place(at);
            let far = (x - 520.0).hypot(y - 110.0);
            match (y < 150.0, far < 44.0) {
                (true, true) => [255, 226, 150, 255],
                (true, false) if (y - far / 4.0) % 24.0 < 12.0 => [214, 104, 92, 255],
                (true, false) => [196, 88, 96, 255],
                _ if (x + y * 3.0) % 40.0 < 20.0 => [30, 52, 84, 255],
                _ => [24, 40, 66, 255],
            }
        });
        Some(Image { width, height, pixels: pixels.collect() })
    }
}

fn sea() -> Picture {
    asset("sea.png")
}

#[derive(Default)]
struct Looks;

impl Addon for Looks {
    fn setup(app: &mut Setup<Self>) {
        app.page("looks", "Looks", Self::page);
        app.page("groups", "Groups", Self::boxes);
    }
}

/// Something with its name under it.
fn shown(name: &str, own: impl IntoView) -> View {
    column((own, small(name).letters(Letters::default().size(7.0)))).gap(3.0)
}

/// A box as large as all of them.
fn tile() -> View {
    column(()).width(88.0).height(46.0).corners(Corners::Card)
}

/// A card on something light enough to see its shade on.
fn shaded(own: View) -> View {
    let ground = column(own).pad(12.0).fill(Color::Rgba(0x4A, 0x4E, 0x5C, 255));
    ground.corners(Corners::Control)
}

impl Looks {
    #[expect(clippy::unused_self, reason = "a page is a method of its add-on")]
    fn page(&self) -> View {
        let rows = (grounds(), edges(), groups(), letters_of_all_kinds(), outlines());
        column(rows).gap(9.0).pad(10.0)
    }

    #[expect(clippy::unused_self, reason = "a page is a method of its add-on")]
    fn boxes(&self) -> View {
        let white = || column(()).width(40.0).height(20.0).fill(Color::Rgba(255, 255, 255, 255));
        let place = |own: View| row(own).width(100.0).height(20.0).pad(Pads::of(30.0, 0.0));
        let half = || Amount::from(0.5);
        let inner = column(()).width(200.0).height(20.0).fill(Color::Rgba(255, 255, 255, 255));
        row((
            place(white().turn(90.0)),
            place(white().scale(0.5).shift(0.0, 30.0)),
            place(row(white().opacity(half())).opacity(half())),
            place(row(inner).width(40.0).height(20.0).cuts().turn(90.0)),
        ))
        .gap(0.0)
    }
}

fn grounds() -> View {
    let star = |step: u8| {
        let radius = if step.is_multiple_of(2) { 22.0 } else { 9.0 };
        let turn = (f32::from(step) * 36.0).to_radians();
        [23.0 + radius * turn.sin(), 24.0 - radius * turn.cos()]
    };
    let wheel = [RED, SKY[2].1, Color::Tone(Tone::Good), BLUE, SKY[1].1, RED];
    let wheel = (0_u8..).map(|at| f32::from(at) / 5.0).zip(wheel);
    let glow = [(0.0, Color::Rgba(255, 220, 120, 255)), (1.0, RED)];
    let scrim = [(0.35, Color::SCRIM.faded(0.0)), (1.0, Color::Rgba(0, 0, 0, 230))];
    let both = [(0.0, RED), (1.0, BLUE.faded(0.0))];
    row((
        shown("along, 3 stops", tile().fill(Fill::along(0.0, SKY))),
        shown("along 60 degrees, one end clear", tile().fill(Fill::along(60.0, both))),
        shown("around a point", tile().fill(Fill::around([0.3, 0.35], 0.7, SKY))),
        shown(
            "turning",
            tile().width(46.0).fill(Fill::turning([0.5; 2], wheel.clone())).corners(Corners::Round),
        ),
        shown(
            "a picture, its focus, a shade over it",
            stack(chip("Ace").at(0.06, 0.85))
                .width(120.0)
                .height(46.0)
                .corners(Corners::Card)
                .fill([Fill::picture(sea(), [0.8, 0.5]), Fill::along(90.0, scrim)]),
        ),
        shown("focus left", tile().width(46.0).fill(Fill::picture(sea(), [0.0, 0.5]))),
        shown("focus right", tile().width(46.0).fill(Fill::picture(sea(), [0.82, 0.5]))),
        shown(
            "all of one",
            tile().fill([
                Fill::from(Color::FIELD),
                Fill::Picture { picture: sea(), fit: Fit::Whole, focus: None },
            ]),
        ),
        shown("a missing one", tile().width(46.0).fill(Fill::picture(asset("none.png"), [0.5; 2]))),
        shown(
            "forms bent inwards",
            drawing(Drawing::new(110.0, 46.0))
                .area("star", |own| {
                    own.polygon((0..10).map(star).collect::<Vec<_>>())
                        .fill(Fill::around([0.5; 2], 0.5, glow))
                        .raised()
                })
                .area("ring", |own| {
                    own.ring([78.0, 23.0], (13.0, 22.0), (0.0, 360.0))
                        .fill(Fill::turning([0.5; 2], wheel.clone()))
                }),
        ),
    ))
    .gap(10.0)
}

fn edges() -> View {
    let card = || tile().fill(Color::Surface);
    let small_card = || card().width(64.0).height(22.0).corners(Corners::Control);
    row((
        shown("an edge", card().edge(1.0, Color::EDGE)),
        shown("a thick one", card().edge(4.0, Tone::Accent)),
        shown("left alone", card().corners(Corners::Control).edge(Sides::left(4.0), Tone::Good)),
        shown("below alone", card().corners([0.0; 4].into_corners()).edge(Sides::bottom(2.0), RED)),
        shown(
            "each side its own",
            card().edge(Sides { top: 1.0, right: 3.0, bottom: 6.0, left: 10.0 }, BLUE),
        ),
        shown(
            "each corner its own",
            card().corners([0.0, 8.0, 16.0, 23.0].into_corners()).edge(1.0, Color::ON_PICTURE),
        ),
        shown("raised", shaded(small_card().raised())),
        shown("floating", shaded(small_card().floating())),
    ))
    .gap(10.0)
}

trait IntoCorners {
    fn into_corners(self) -> Corners;
}

impl IntoCorners for [f32; 4] {
    fn into_corners(self) -> Corners {
        Corners::Points(self)
    }
}

fn groups() -> View {
    let hud = || {
        row((icon(Icon::TROPHY).size(12.0), text("Ace"), chip("13 : 9")))
            .gap(4.0)
            .pad(6.0)
            .fill(Fill::along(0.0, [(0.0, Color::Surface), (1.0, Color::Tone(Tone::Accent))]))
            .edge(1.0, Color::EDGE)
            .corners(Corners::Control)
            .raised()
    };
    let spin = column(()).size(16.0).fill(RED).corners(Corners::Tile).turn(45.0);
    row((
        shown("as it is", hud()),
        shown("turned", hud().turn(-12.0)),
        shown("smaller", hud().scale(0.7)),
        shown("moved", hud().shift(6.0, -4.0)),
        shown("faded", hud().opacity(0.35)),
        shown(
            "turned in a turned one, and cut",
            stack(spin.at(1.0, 0.0))
                .width(70.0)
                .height(34.0)
                .fill(Fill::picture(sea(), [0.8, 0.5]))
                .corners(Corners::Control)
                .turn(10.0)
                .cuts(),
        ),
    ))
    .gap(14.0)
}

fn letters_of_all_kinds() -> View {
    let set = Letters::default;
    let marked = piece("Triple").icon(Icon::FIRE).fill(Color::Tone(Tone::Warning).faded(0.25));
    let mixed = (
        "Won ",
        piece("14").letters(set().size(20.0).weight(800)).ink(Tone::Good),
        " of 20, ",
        marked.ink(Tone::Warning),
        " with ",
        piece("one more to win").underlined(),
        " ",
        piece("lost").struck().ink(Color::Muted),
    );
    let long = "Three lines at most, whatever is said here: the rest of these words is left out \
                and three dots stand where they would have gone on for a while longer";
    row((
        shown(
            "large, heavy, close",
            title("1 : 0").letters(set().size(34.0).weight(900).spacing(-0.04)),
        ),
        shown("light and wide", text("OVERTIME").letters(set().weight(300).spacing(0.25))),
        shown("slanted", text("last bullet").letters(set().slanted().size(16.0))),
        shown("narrow", text("144 fps").letters(set().face(Face::Narrow).size(18.0).weight(700))),
        shown("pieces", text(mixed).width(150.0)),
        shown(
            "no more than three lines",
            text(long).width(120.0).letters(set().size(9.0).most_lines(3)),
        ),
        shown(
            "at the end",
            text("to the\nright side").width(56.0).letters(set().stands(Align::End)).ink(BLUE),
        ),
    ))
    .gap(14.0)
}

fn outlines() -> View {
    let wave = || path([4.0, 36.0]).curve([30.0, -20.0], [50.0, 70.0], [84.0, 8.0]);
    let on = |make: fn(Area) -> Area| {
        drawing(Drawing::new(88.0, 46.0)).area("a", move |own| make(own).edge(3.0, Tone::Accent))
    };
    let kills = [30.0, 12.0, 24.0, 6.0, 20.0, 10.0, 32.0, 4.0];
    let place = |(at, own): (u8, f32)| [f32::from(at) * 20.0, own];
    let line: Vec<[f32; 2]> = (0..).zip(kills).map(place).collect();
    let mut under = line.clone();
    under.extend([[140.0, 40.0], [0.0, 40.0]]);
    let fade = [(0.0, BLUE.faded(0.5)), (1.0, BLUE.faded(0.0))];
    let dial = |step: u8| {
        let turn = (f32::from(step) * 4.0 - 120.0).to_radians();
        [23.0 + 18.0 * turn.sin(), 25.0 - 18.0 * turn.cos()]
    };
    let gauge = move |own: Area| own.path(path(dial(0)).lines((1..=60).map(dial))).round_ends();
    row((
        shown(
            "a curve",
            drawing(Drawing::new(88.0, 46.0))
                .area("a", |own| own.path(wave()).edge(3.0, Tone::Accent)),
        ),
        shown(
            "dashes",
            drawing(Drawing::new(88.0, 46.0))
                .area("a", |own| own.path(wave()).dashes(6.0, 4.0).edge(2.0, Tone::Good)),
        ),
        shown(
            "dots",
            drawing(Drawing::new(88.0, 46.0))
                .area("a", |own| own.path(wave()).dashes(0.1, 7.0).round_ends().edge(4.0, RED)),
        ),
        shown(
            "a part of a line",
            drawing(Drawing::new(88.0, 46.0))
                .area("all", |own| own.path(wave()).round_ends().edge(4.0, Color::Line))
                .area("part", |own| {
                    own.path(wave()).round_ends().trim(0.0, 0.6).edge(4.0, Tone::Accent)
                }),
        ),
        shown(
            "corners",
            on(|own| {
                own.path(path([6.0, 40.0]).lines([
                    [24.0, 6.0],
                    [40.0, 40.0],
                    [58.0, 8.0],
                    [80.0, 8.0],
                ]))
            }),
        ),
        shown(
            "a gauge",
            drawing(Drawing::new(46.0, 46.0))
                .area("all", |own| gauge(own).edge(4.0, Color::Line))
                .area("own", |own| gauge(own).trim(0.0, 0.65).edge(4.0, Tone::Warning)),
        ),
        shown(
            "spread over its room",
            drawing(Drawing::new(140.0, 46.0).rect([0.0, 40.0], [140.0, 1.0], 0.0, Color::Line))
                .spread_out()
                .width(230.0)
                .height(46.0)
                .area("under", |own| own.polygon(under).fill(Fill::along(90.0, fade)))
                .area("line", |own| {
                    own.path(path(line[0]).lines(line[1..].to_vec())).round_ends().edge(2.0, BLUE)
                }),
        ),
    ))
    .gap(10.0)
}

fn drawn(page: &'static str) -> Image {
    let mut app = TestApp::<Looks>::new();
    draw(app.page(page).tree(), SIZE, &Sea).unwrap()
}

/// The colour at a place in points.
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a place on the page")]
#[expect(clippy::cast_precision_loss, reason = "the height of a picture")]
fn at(image: &Image, x: f32, y: f32) -> [u8; 3] {
    let [x, y] = [x, y].map(|own| (own * image.height as f32 / HIGH) as usize);
    let start = (y * image.width as usize + x) * 4;
    image.pixels[start..start + 3].try_into().unwrap()
}

fn is_near(own: [u8; 3], wanted: [u8; 3]) -> bool {
    own.iter().zip(wanted).all(|(own, wanted)| own.abs_diff(wanted) <= 3)
}

#[test]
fn a_page_shows_every_word_for_a_look() {
    let image = drawn("looks");
    let file = format!("{}/draw-looks.png", env!("CARGO_TARGET_TMPDIR"));
    let pixels = image.pixels.clone();
    image::RgbaImage::from_raw(image.width, image.height, pixels).unwrap().save(file).unwrap();
    // The first tile runs from 10 to 98 points across, and its middle has the colour in the middle.
    let sky = |at: usize| {
        let (_, Color::Rgba(red, green, blue, _)) = SKY[at] else { panic!("a colour of its own") };
        [red, green, blue]
    };
    for (x, wanted) in [(10.3, sky(0)), (10.0 + 88.0 * 0.55, sky(1)), (97.6, sky(2))] {
        assert!(is_near(at(&image, x, 33.0), wanted), "{:?} at {x}", at(&image, x, 33.0));
    }
}

/// White boxes of 40 by 20 points, 100 apart and halfway down the page, that a group does something
/// to.
#[test]
fn a_group_turns_moves_sizes_fades_and_cuts_all_that_is_in_it() {
    let image = drawn("groups");
    let (white, ground) = ([255; 3], [0x0E, 0x0E, 0x10]);
    // Around its middle at 50, 180 it is 20 wide and 40 high.
    for (x, y, wanted) in [(50.0, 165.0, white), (50.0, 195.0, white), (35.0, 180.0, ground)] {
        assert_eq!(at(&image, x, y), wanted, "turned, at {x}, {y}");
    }
    // Half as large, and 30 points further down.
    for (x, y, wanted) in [(150.0, 210.0, white), (161.0, 210.0, ground), (150.0, 180.0, ground)] {
        assert_eq!(at(&image, x, y), wanted, "smaller and moved, at {x}, {y}");
    }
    // Half there in one that is half there.
    let quarter = [74, 74, 76];
    assert!(is_near(at(&image, 250.0, 180.0), quarter), "{:?}", at(&image, 250.0, 180.0));
    // Turned with what it stands in, and cut where that ends.
    for (x, y, wanted) in [(350.0, 195.0, white), (350.0, 163.0, white), (350.0, 205.0, ground)] {
        assert_eq!(at(&image, x, y), wanted, "cut, at {x}, {y}");
    }
}

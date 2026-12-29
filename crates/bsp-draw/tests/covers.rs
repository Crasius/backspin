//! Views as pictures: each is also written as a PNG into the test's folder
//! (`target/tmp/draw-*.png`), for a look at it.

#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

use backspin_contract::clip::ClipId;
use backspin_contract::drawing::{Anchor, Color, Drawing, Shape};
use backspin_contract::view::{Align, Icon, Kind, Look, Node, Picture, Space, TextStyle, Tone};
use bsp_draw::{Image, Pictures, draw};

const PAGE: [u32; 2] = [1_280, 720];

/// Every clip has a picture that runs from blue at the left to red at the right; nothing else has.
struct Clips;

impl Pictures for Clips {
    fn picture(&self, picture: &Picture) -> Option<Image> {
        let (Picture::Clip(_) | Picture::ClipAt { .. }) = picture else { return None };
        let row: Vec<u8> = (0..=255).flat_map(|x| [x, 60, 255 - x, 255]).collect();
        Some(Image { width: 256, height: 144, pixels: row.repeat(144) })
    }
}

fn text(text: &str, style: TextStyle) -> Node {
    Kind::Text { text: text.to_owned(), style }.into()
}

fn with(kind: Kind, children: Vec<Node>, look: Look) -> Node {
    Node { kind, look, children, ..Node::default() }
}

fn chip(text: &str, icon: &'static str, tone: Tone) -> Node {
    let icon = Some(Icon(icon.into()));
    with(Kind::Chip { text: text.to_owned(), icon }, Vec::new(), Look { tone, ..Look::default() })
}

fn clip() -> Picture {
    Picture::Clip(ClipId(1))
}

fn drawn(name: &str, view: &Node, size: [u32; 2]) -> Image {
    let image = draw(view, size, &Clips).unwrap();
    let file = format!("{}/draw-{name}.png", env!("CARGO_TARGET_TMPDIR"));
    let pixels = image.pixels.clone();
    image::RgbaImage::from_raw(image.width, image.height, pixels).unwrap().save(file).unwrap();
    image
}

/// The colour at a place given in shares of the picture.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a place inside a small picture"
)]
fn at(image: &Image, [x, y]: [f32; 2]) -> [u8; 3] {
    let x = (x * image.width as f32) as usize;
    let y = (y * image.height as f32) as usize;
    let start = (y * image.width as usize + x) * 4;
    image.pixels[start..start + 3].try_into().unwrap()
}

/// A cover as an add-on makes one: a clip's picture, darker towards its foot, and words over it.
fn cover() -> Node {
    let shade = Drawing::new(640.0, 360.0).shade([0.0, 140.0], [640.0, 220.0], 0.85);
    let words = vec![
        Kind::Spacer.into(),
        with(
            Kind::Wrap,
            vec![
                chip("Ace", "trophy", Tone::Warning),
                chip("Ascent", "star", Tone::Neutral),
                chip("13 : 9", "check", Tone::Good),
            ],
            Look::default(),
        ),
        text("Five kills with the last magazine", TextStyle::Display),
        text("VALORANT · 29 December 2026", TextStyle::Body),
    ];
    let pad = Some(Space::Large);
    with(
        Kind::Stack,
        vec![
            Kind::Picture(clip()).into(),
            Kind::Drawing(shade).into(),
            with(Kind::Column, words, Look { pad, gap: Some(Space::Small), ..Look::default() }),
        ],
        Look::default(),
    )
}

#[test]
fn a_cover_is_the_same_picture_at_every_size() {
    let small = drawn("cover-720", &cover(), PAGE);
    let large = drawn("cover-1440", &cover(), [2_560, 1_440]);
    // The clip's picture reaches both edges, under the words it is darker.
    assert!(at(&small, [0.01, 0.1])[2] > 230 && at(&small, [0.99, 0.1])[0] > 230);
    assert!(at(&small, [0.99, 0.98])[0] < 80);
    let words = |image: &Image| {
        let white = image.pixels.as_chunks::<4>().0.iter();
        let white = white.filter(|pixel| pixel[..3].iter().all(|value| *value > 220)).count();
        white * 100_000 / (image.pixels.len() / 4)
    };
    let (few, many) = (words(&small), words(&large));
    assert!(few > 500, "words stand on it: {few}");
    assert!(few.abs_diff(many) * 5 < few, "as many at both sizes: {few} and {many}");
}

#[test]
fn a_card_stands_in_the_middle_of_the_picture_behind_it() {
    let words = vec![
        text("Highlights", TextStyle::Display),
        text("Counter-Strike 2", TextStyle::Heading),
        text("Tuesday, 14 November · 7 moments", TextStyle::Body),
    ];
    let words = with(Kind::Column, words, Look::default());
    let card = with(Kind::Card, vec![words], Look::default());
    let align = Align::Center;
    let look = Look { align, ..Look::default() };
    let image = drawn("title", &with(Kind::Stack, vec![clip_node(), card], look), PAGE);
    assert_eq!(at(&image, [0.35, 0.36]), [24, 24, 27], "the card's surface");
    for beside in [[0.02, 0.5], [0.5, 0.05], [0.98, 0.5], [0.5, 0.95]] {
        assert_eq!(at(&image, beside)[1], 60, "the clip's picture at {beside:?}");
    }
}

#[test]
fn a_summary_stands_in_rows_and_columns_and_its_controls_are_left_out() {
    let stat = |value: &str, label: &str| -> Node {
        let stat = Kind::Stat { value: value.to_owned(), label: label.to_owned() };
        with(Kind::Card, vec![stat.into()], Look::default())
    };
    let player = |name: &str, score: &str| {
        let hint = name.to_owned();
        let face = Look { is_round: true, hint, width: Some(24.0), ..Look::default() };
        with(
            Kind::Row,
            vec![
                with(Kind::Picture(Picture::Asset("none.png".to_owned())), Vec::new(), face),
                text(name, TextStyle::Label),
                Kind::Spacer.into(),
                with(
                    Kind::Text { text: score.to_owned(), style: TextStyle::Body },
                    Vec::new(),
                    Look { is_number: true, ..Look::default() },
                ),
            ],
            Look::default(),
        )
    };
    let button = Kind::Button {
        label: "Save".to_owned(),
        icon: None,
        weight: backspin_contract::view::Weight::Primary,
        is_busy: false,
    };
    let page = |button: Option<Kind>| {
        let mut parts = vec![
            text("Match summary", TextStyle::Title),
            with(
                Kind::Grid { columns: 3 },
                vec![
                    stat("24 / 11 / 6", "K / D / A"),
                    stat("31 %", "Headshots"),
                    stat("4", "Clips"),
                ],
                Look::default(),
            ),
            with(
                Kind::Card,
                vec![player("Faker 이상혁", "24 111"), player("Zoë Müller", "9 408")],
                Look::default(),
            ),
            Kind::Progress(Some(0.6)).into(),
            text(
                "A long sentence that says what happened in this match goes on in the next line \
                 when the picture is not wide enough for all of it, and it is still easy to read.",
                TextStyle::Small,
            ),
        ];
        parts.extend(button.map(Node::from));
        with(Kind::Column, parts, Look { pad: Some(Space::Large), ..Look::default() })
    };
    let image = drawn("summary", &page(None), PAGE);
    assert_eq!(image, draw(&page(Some(button)), PAGE, &Clips).unwrap());
    // The ground beside the title, a card's surface below it, the bar's done part and its rest.
    assert_eq!(at(&image, [0.9, 0.08]), [14, 14, 16]);
    assert_eq!(at(&image, [0.32, 0.2]), [24, 24, 27]);
}

#[test]
fn a_drawing_keeps_its_shape_in_the_middle_and_a_view_of_nonsense_harms_nothing() {
    let square = Drawing::new(100.0, 100.0)
        .rect([0.0, 0.0], [100.0, 100.0], 0.0, Tone::Accent)
        .circle([50.0, 50.0], 20.0, Color::Rgba(255, 255, 255, 255))
        .line(vec![[10.0, 90.0], [50.0, 75.0], [90.0, 90.0]], 4.0, Color::Text)
        .shape(Shape::Text {
            at: [50.0, 50.0],
            text: "42".to_owned(),
            size: 20.0,
            color: Color::Rgba(0, 0, 0, 255),
            align: Anchor::Center,
        });
    let image = drawn("drawing", &Kind::Drawing(square).into(), PAGE);
    assert_eq!(at(&image, [0.1, 0.5]), [14, 14, 16], "beside the square");
    assert_eq!(at(&image, [0.25, 0.1]), [79, 140, 255], "its left edge");
    assert_eq!(at(&image, [0.5, 0.38]), [255, 255, 255], "the circle in its middle");

    let odd = [f32::NAN, f32::INFINITY, -5.0, 1e30];
    let shapes = odd.map(|odd| {
        let drawing = Drawing::new(100.0, odd.abs())
            .rect([odd, 0.0], [odd, 10.0], odd, Color::Text)
            .circle([odd, odd], odd, Color::Text)
            .line(vec![[odd, 0.0], [5.0, odd]], odd, Color::Text)
            .text([odd, 0.0], "text", odd, Color::Text);
        let look = Look { width: Some(odd), height: Some(odd), grow: odd, ..Look::default() };
        with(Kind::Column, vec![with(Kind::Drawing(drawing), Vec::new(), look)], Look::default())
    });
    let deep = (0..5_000).fold(text("deep", TextStyle::Body), |inner, _| {
        with(Kind::Row, vec![inner], Look { align: Align::End, ..Look::default() })
    });
    let mut parts = shapes.to_vec();
    parts.push(with(Kind::Grid { columns: 0 }, vec![clip_node()], Look::default()));
    assert!(draw(&with(Kind::Column, parts, Look::default()), PAGE, &Clips).is_some());
    assert!(draw(&deep, PAGE, &Clips).is_some());
    // Taken apart by hand: the tree is deeper than its own drop may recurse.
    let mut rest = vec![deep];
    while let Some(mut node) = rest.pop() {
        rest.append(&mut node.children);
    }
    assert!(draw(&Node::default(), [0, 720], &Clips).is_none());
    assert!(draw(&Node::default(), [1_280, 100_000], &Clips).is_none());
}

fn clip_node() -> Node {
    Kind::Picture(clip()).into()
}

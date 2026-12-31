//! A view of every kind drawn by the smallest painter there can be (`painter`).

mod painter;

use backspin_contract::Blob;
use backspin_contract::clip::ClipId;
use backspin_contract::drawing::Drawing;
use backspin_contract::view::{
    Arranged, BoardPart, Figure, Icon, Kind, MenuEntry, On, Phrase, PickRow, Picture, PlayerPart,
    TextStyle, Value, Weight,
};
use painter::{PAGE, Tiny, frame, on, text, with};

/// The kind after `own`, and nothing after the last: no kind can be left out here and compile.
#[expect(clippy::too_many_lines, reason = "one arm per kind")]
fn after(own: &Kind) -> Option<Kind> {
    let icon = || Icon("star".into());
    let choices = || vec!["one".into(), "two".into()];
    let (value, min, max, step, unit) = (3.0, 0.0, 9.0, 1.0, String::new());
    let next = match own {
        Kind::Nothing => Kind::Row,
        Kind::Row => Kind::Column,
        Kind::Column => Kind::Wrap,
        Kind::Wrap => Kind::Grid { columns: 2 },
        Kind::Grid { .. } => Kind::Table,
        Kind::Table => Kind::Stack,
        Kind::Stack => Kind::Split { share: 0.4, is_down: false, least: [0.0; 2] },
        Kind::Split { .. } => Kind::Columns { least: 200.0 },
        Kind::Columns { .. } => Kind::Scroll,
        Kind::Scroll => Kind::Card,
        Kind::Card => Kind::Surface,
        Kind::Surface => Kind::Section { title: "section".into() },
        Kind::Section { .. } => Kind::Setting { label: "setting".into() },
        Kind::Setting { .. } => Kind::Message { text: "message".into() },
        Kind::Message { .. } => {
            Kind::Figures(vec![Figure { value: Some("9".into()), label: "waiting".into() }])
        }
        Kind::Figures(_) => {
            Kind::Meter { text: "meter".into(), detail: "3 of 12".into(), part: 0.25 }
        }
        Kind::Meter { .. } => Kind::Level(0.9),
        Kind::Level(_) => Kind::Spacer,
        Kind::Spacer => Kind::Divider,
        Kind::Divider => Kind::text("a text", TextStyle::Small),
        Kind::Text { .. } => Kind::ShownCount,
        Kind::ShownCount => Kind::Icon(icon()),
        Kind::Icon(_) => Kind::Picture(Picture::Clip(ClipId(1))),
        Kind::Picture(_) => Kind::Chip { text: "chip".into(), icon: None },
        Kind::Chip { .. } => Kind::Stat { value: "24".into(), label: "kills".into() },
        Kind::Stat { .. } => Kind::Progress(Some(0.5)),
        Kind::Progress(_) => Kind::Flash { text: "saved".into(), times: 1 },
        Kind::Flash { .. } => Kind::Skeleton,
        Kind::Skeleton => {
            Kind::Empty { icon: icon(), title: "empty".into(), text: "nothing here".into() }
        }
        Kind::Empty { .. } => Kind::Qr("code".into()),
        Kind::Qr(_) => Kind::Drawing(Drawing::new(20.0, 10.0)),
        Kind::Drawing(_) => Kind::Button {
            label: "button".into(),
            icon: None,
            weight: Weight::Primary,
            is_busy: false,
        },
        Kind::Button { .. } => Kind::Link { label: "link".into() },
        Kind::Link { .. } => Kind::Toggle { label: "toggle".into(), is_on: false },
        Kind::Toggle { .. } => Kind::Check { label: "check".into(), is_on: true },
        Kind::Check { .. } => Kind::Field {
            text: "field".into(),
            placeholder: String::new(),
            is_secret: false,
            lines: 0,
            suggestions: Vec::new(),
            takes_focus: false,
            icon: None,
        },
        Kind::Field { .. } => {
            Kind::Secret { name: "key".into(), placeholder: String::new(), is_shown: false }
        }
        Kind::Secret { .. } => Kind::Opener { label: "opener".into(), key: String::new() },
        Kind::Opener { .. } => Kind::Tokens {
            tokens: vec!["token".into()],
            placeholder: String::new(),
            takes_focus: false,
        },
        Kind::Tokens { .. } => Kind::Finder { text: "finder".into(), placeholder: String::new() },
        Kind::Finder { .. } => Kind::Number { value, min, max, step, unit },
        Kind::Number { .. } => Kind::Rate { value, min, max },
        Kind::Rate { .. } => Kind::Hour(90),
        Kind::Hour(_) => Kind::Slider { value, min, max, step, unit },
        Kind::Slider { .. } => Kind::Select { choices: choices(), chosen: None },
        Kind::Select { .. } => Kind::Segments { choices: choices(), chosen: Some(1) },
        Kind::Segments { .. } => Kind::Tabs { choices: choices(), chosen: 0 },
        Kind::Tabs { .. } => {
            let entries = vec![MenuEntry { label: "entry".into(), ..MenuEntry::default() }];
            Kind::Menu { label: "menu".into(), icon: None, entries }
        }
        Kind::Menu { .. } => Kind::Item {
            label: "item".into(),
            icon: None,
            trailing: "7".into(),
            starts_closed: false,
        },
        Kind::Item { .. } => Kind::Shelf {
            one: "tag".into(),
            all: "tags".into(),
            show: String::new(),
            hide: String::new(),
            naming: String::new(),
        },
        Kind::Shelf { .. } => Kind::Tick {
            label: "tick".into(),
            icon: None,
            is_on: true,
            hue: None,
            by_itself: String::new(),
        },
        Kind::Tick { .. } => {
            let own = Phrase { lead: "from".into(), value: "today".into(), ..Phrase::default() };
            Kind::Sentence { icon: None, start: "Clips".into(), phrases: vec![own] }
        }
        Kind::Sentence { .. } => Kind::Picker {
            rows: vec![PickRow { label: "picked".into(), ..PickRow::default() }],
            placeholder: String::new(),
            create: None,
            most: 0,
            is_one: false,
        },
        Kind::Picker { .. } => Kind::list(5, 24.0, 0),
        Kind::List { .. } => Kind::Clips { clips: vec![ClipId(1)], in_one_line: true },
        Kind::Clips { .. } => {
            Kind::Player { clip: ClipId(1), key: String::new(), part: PlayerPart::Whole }
        }
        Kind::Player { .. } => Kind::Region { name: "region".into(), subject: Blob::default() },
        Kind::Region { .. } => Kind::Original,
        Kind::Original => Kind::Added,
        Kind::Added => Kind::Arranged(Arranged::default()),
        Kind::Arranged(_) => Kind::Guest("notes/own".into()),
        Kind::Guest(_) => Kind::Sheet(Box::default()),
        Kind::Sheet(_) => Kind::Titled { title: "titled".into() },
        Kind::Titled { .. } => Kind::Board {
            size: [16.0, 9.0],
            step: 0.0,
            parts: vec![BoardPart { label: "part".into(), size: [4.0; 2], ..BoardPart::default() }],
            picked: String::new(),
            may_overlap: false,
        },
        Kind::Board { .. } => Kind::Newer,
        Kind::Newer => return None,
    };
    Some(next)
}

/// Whether a kind is there for what stands in it.
const fn holds(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Row
            | Kind::Column
            | Kind::Wrap
            | Kind::Grid { .. }
            | Kind::Table
            | Kind::Stack
            | Kind::Split { .. }
            | Kind::Columns { .. }
            | Kind::Scroll
            | Kind::Card
            | Kind::Surface
            | Kind::Section { .. }
            | Kind::Setting { .. }
            | Kind::Empty { .. }
            | Kind::Item { .. }
            | Kind::List { .. }
    )
}

#[test]
fn a_view_of_every_kind_stands_on_the_page_and_says_all_its_words() {
    let mut kinds: Vec<Kind> = std::iter::successors(Some(Kind::Nothing), after).collect();
    // A setting that stands among others is one of the painter's rows, and says its name there. A
    // title is said by whoever puts the part it is for among others.
    kinds.retain(|kind| !matches!(kind, Kind::Setting { .. } | Kind::Titled { .. }));
    let parts = kinds.into_iter().map(|kind| {
        let inside = if holds(&kind) { vec![text("inside"), text("beside")] } else { Vec::new() };
        with(kind.into(), inside)
    });
    let setting = with(Kind::Setting { label: "setting".into() }.into(), vec![text("its value")]);
    for own in parts.chain([setting]) {
        let name = format!("{:?}", own.kind);
        let view = with(Kind::Column.into(), vec![own, text("below")]);
        let drawn = frame(Tiny::default(), &view, None).drawn;
        let said: Vec<&str> = drawn.iter().map(|(words, _)| words.as_str()).collect();
        for word in view.words() {
            assert!(said.iter().any(|own| own.contains(word)), "{name}: {word:?} of {said:?}");
        }
        for (words, rect) in &drawn {
            let is_on_page = rect.min.x >= 0.0 && rect.min.y >= 0.0 && rect.max.x <= PAGE.max.x;
            assert!(is_on_page && rect.width() > 0.0, "{name}: {words:?} at {rect:?}");
        }
        let below = drawn.iter().find(|(words, _)| words == "below").map(|(_, rect)| rect.min.y);
        let above = drawn.iter().filter(|(words, _)| words != "below");
        let lowest = above.map(|(_, rect)| rect.max.y).fold(0.0, f32::max);
        assert!(below.is_some_and(|below| below >= lowest), "{name}: {below:?} under {lowest}");
    }
}

#[test]
fn a_click_reaches_what_lies_on_top_and_a_change_shows_before_the_answer() {
    let toggle = on(Kind::Toggle { label: "sound".into(), is_on: false }, On::Change, 2);
    let card = with(on(Kind::Card, On::Click, 1), vec![text("a card"), toggle]);
    let view = with(Kind::Column.into(), vec![card]);
    let at = |stage: &Tiny, words: &str| stage.at(words).map(|own| own.center());
    let stage = frame(Tiny::default(), &view, None);
    assert!(at(&stage, "off").is_some() && stage.sent.is_empty());
    let (card, sound) = (at(&stage, "a card"), at(&stage, "sound"));
    let stage = frame(stage, &view, card);
    assert_eq!(stage.sent, [(1, Value::None)]);
    let stage = frame(stage, &view, sound);
    assert_eq!(stage.sent, [(1, Value::None), (2, Value::Bool(true))]);
    let stage = frame(stage, &view, None);
    assert!(at(&stage, "on").is_some(), "the add-on has not answered yet");
}

#[test]
fn a_long_list_draws_what_shows_and_asks_once_for_the_rows_it_misses() {
    let list = on(Kind::list(1_000, 24.0, 0), On::Change, 5);
    let list = with(list, vec![text("the first")]);
    let stage = frame(Tiny::default(), &list, None);
    let rows = stage.drawn.len() + stage.quiet;
    assert!((20..=22).contains(&rows), "{rows} rows of 24 in a page of 480");
    let asked = stage.sent.clone();
    assert!(matches!(asked.as_slice(), [(5, Value::Range { .. })]), "{asked:?}");
    assert_eq!(frame(stage, &list, None).sent, asked, "it is on its way");
}

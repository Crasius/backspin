use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::clip::{Clip, ClipId, Moment, Origin, Span, Time};
use crate::drawing::{Anchor, Color, Drawing, Shape};
use crate::group::{Group, Step};
use crate::message::{Changed, FromAddon, Ticket, ToAddon, ViewId};
use crate::op::{Fault, FaultKind, Track};
use crate::package::{Package, Permission, Setting, SettingKind, Setup, Wish};
use crate::place::{Content, Contribution, Does, Place, SelectionButton, Stands, Subject};
use crate::view::{Above, Choice, Icon, Kind, Look, Node, On, Reaction, Tone, Value};
use crate::{Blob, decode, encode};

fn text(text: &str) -> Node {
    Kind::text(text, crate::view::TextStyle::Heading).into()
}

fn clip() -> Clip {
    Clip {
        id: ClipId(0x0123_4567_89ab_cdef_0000_0000_0000_0042),
        game: "cs2".into(),
        title: "Ass mit Ü".into(),
        created: Time(1_700_000_000_123),
        length: Span(-30_000),
        origin: Origin::Auto,
        favourite: true,
        bytes: 5_000_000_000,
        moments: vec![Moment {
            kind: "kill".into(),
            weight: 200,
            tone: Tone::Bad,
            ..Moment::default()
        }],
        facts: BTreeMap::from([("discord/sent".into(), Blob(vec![0; 300]))]),
        ..Clip::default()
    }
}

fn tree() -> Node {
    let drawing = Drawing::new(20.5, 10.0).line(
        vec![[0.0, 0.1], [1e9, -3.5]],
        2.0,
        Color::Rgba(1, 2, 3, 255),
    );
    let drawing = drawing.shape(Shape::Text {
        at: [0.0, 0.0],
        text: String::new(),
        size: 12.0,
        color: Color::Muted,
        align: Anchor::Center,
    });
    let button = Kind::Button {
        label: "x".repeat(40),
        icon: Some(Icon::TROPHY),
        weight: crate::view::Weight::Primary,
        is_busy: false,
    };
    let look = Look { grow: 1.0, takes: Some(crate::view::Takes::default()), ..Look::default() };
    let on = [(On::Click, 70_000), (On::Drop, 1)];
    let on = on.map(|(on, action)| Reaction { on, action }).to_vec();
    let choices = vec![Choice::from("a"); 20];
    let rows = (0..70_000).map(|_| Node::default()).collect();
    Node {
        kind: Kind::Column,
        children: vec![
            text("Matches"),
            Node { look: Box::new(look), on, ..button.into() },
            Kind::Drawing(drawing).into(),
            Kind::Progress(None).into(),
            Kind::Progress(Some(0.25)).into(),
            Kind::Select { choices, chosen: Some(3) }.into(),
            Node { kind: Kind::Stack, children: rows, ..Node::default() },
        ],
        ..Node::default()
    }
}

fn package() -> Package {
    let contribution = Contribution {
        id: "send".into(),
        place: Place::Region("league/match".into()),
        stands: Stands::Around,
        title: "Send".into(),
        icon: None,
        game: None,
        title_of_many: "Send {count}".into(),
        group: Some(Group(vec![Step { key: "matches".into(), ..Step::default() }])),
        alone: String::new(),
        action: None,
        key: None,
        order: -40_000,
        needs_video: true,
        needs_track: None,
        needs_input: true,
        needs_filter: false,
        one_clip: false,
        changes_clip: true,
        in_selection_bar: Some(SelectionButton {
            label: "Send".into(),
            ..SelectionButton::default()
        }),
        does: Does::Shows,
        layer: Some(Box::default()),
    };
    let kind = SettingKind::Number { min: -0.5, max: 1e300, step: 0.1, unit: "s".into() };
    let setup = Setup {
        contributions: vec![contribution],
        permissions: vec![Wish { permission: Permission::SendClips, reason: "to send".into() }],
        settings: vec![Setting { key: "longest".into(), kind, ..Setting::default() }],
        ..Setup::default()
    };
    Package { id: "discord".into(), contract: 3, has_code: true, setup, ..Package::default() }
}

/// Another library reads what we write, writes the same, and we read it back.
fn agrees<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(name: &str, value: &T) {
    let ours = encode(value);
    let read: T = rmp_serde::from_slice(&ours).unwrap();
    assert!(read == *value, "{name}: the other library reads something else");
    assert!(decode::<T>(&ours).unwrap() == *value, "{name}: we read something else");
    let theirs = rmp_serde::to_vec_named(value).unwrap();
    assert!(decode::<T>(&theirs).unwrap() == *value, "{name}: we read theirs as something else");
}

#[test]
fn every_kind_of_value_is_plain_messagepack() {
    agrees("a clip", &clip());
    agrees("a view", &Content::View(tree()));
    agrees("a package, whose setup lies flat in it", &package());
    let show = ToAddon::Show {
        view: ViewId(1),
        contribution: "card".into(),
        subject: Subject::Clips(vec![clip(); 20]),
    };
    agrees("a message", &show);
    let fault = Fault { kind: FaultKind::Busy, text: "no".into() };
    let done = [Ok(Blob::default()), Ok(Blob(vec![7; 70_000])), Err(fault)];
    for result in done {
        agrees("a result", &ToAddon::Done { ticket: Ticket(u64::MAX), result });
    }
    agrees("an act", &ToAddon::Act { view: ViewId(3), revision: 9, action: 0, value: Value::None });
    agrees("answers", &vec![FromAddon::Cancel(Ticket(300))]);
    let json = serde_json::json!({ "a": [1, -2, 2.5, null, true, "x"], "b": { "c": {} } });
    agrees("whatever comes", &json);
    agrees("Nothing", &Option::<u8>::None);
    agrees("a letter", &'ß');
    agrees("numbers as keys", &BTreeMap::from([(-1_i32, 1.5_f32), (400, f32::MIN)]));
}

#[test]
fn numbers_take_the_shortest_form_and_come_back() {
    let edges = [0, 1, 31, 32, 33, 127, 128, 129, 255, 256, 32_767, 32_768, 32_769, 65_535, 65_536];
    let far = [i64::from(i32::MAX), i64::from(i32::MAX) + 2, i64::from(u32::MAX), i64::MAX];
    for value in edges.into_iter().chain(far).flat_map(|value| [value, -value]).chain([i64::MIN]) {
        let bytes = encode(&value);
        assert_eq!(bytes, rmp_serde::to_vec(&value).unwrap(), "{value}");
        assert_eq!(decode::<i64>(&bytes).unwrap(), value);
        assert_eq!(
            decode::<u8>(&bytes).ok(),
            u8::try_from(value).ok(),
            "{value} as a small number"
        );
    }
    assert_eq!(decode::<u64>(&encode(&u64::MAX)).unwrap(), u64::MAX);
    assert!(decode::<i64>(&encode(&u64::MAX)).is_err());
    assert_eq!(decode::<u128>(&encode(&u128::MAX)).unwrap(), u128::MAX);
    // A whole number where a float is wanted, as a hand-written file has it.
    assert_eq!(decode::<f32>(&encode(&-3)).unwrap().to_bits(), (-3.0_f32).to_bits());
}

#[test]
fn a_variant_is_named_without_looking_at_what_it_holds() {
    assert_eq!(crate::name_of(&Kind::Row), "Row");
    assert_eq!(crate::name_of(&Kind::Grid { columns: 2 }), "Grid");
    assert_eq!(crate::name_of(&FromAddon::Cancel(Ticket(1))), "Cancel");
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Newer {
    before: Vec<Option<Clip>>,
    kept: u8,
    behind: Kind,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Older {
    kept: u8,
    #[serde(default)]
    missing: String,
}

/// What a later Backspin may say that this version has no word for.
#[derive(Serialize)]
enum Tomorrow {
    Rang,
    Moved { from: u32, to: Vec<Kind> },
    Changed(Box<Tomorrow>),
    Show { view: ViewId, contribution: &'static str, subject: Box<Tomorrow> },
    Done { ticket: Ticket, result: Result<Blob, Refused> },
}

#[derive(Serialize)]
struct Refused {
    kind: Box<Tomorrow>,
    text: &'static str,
}

#[test]
fn a_message_of_tomorrow_is_read_as_something_newer() {
    let moved = || Box::new(Tomorrow::Moved { from: 3, to: vec![Kind::Row, Kind::Skeleton] });
    let read = |said: &Tomorrow| decode::<ToAddon>(&encode(said)).unwrap();
    assert_eq!(read(&Tomorrow::Rang), ToAddon::Newer);
    assert_eq!(read(&moved()), ToAddon::Newer);
    assert_eq!(read(&Tomorrow::Changed(moved())), ToAddon::Changed(Changed::Newer));

    let (view, contribution) = (ViewId(1), "page");
    let show = read(&Tomorrow::Show { view, contribution, subject: moved() });
    let contribution = contribution.to_owned();
    assert_eq!(show, ToAddon::Show { view, contribution, subject: Subject::Newer });

    let (ticket, text) = (Ticket(4), "Not on a Tuesday");
    let done = read(&Tomorrow::Done { ticket, result: Err(Refused { kind: moved(), text }) });
    let fault = Fault { kind: FaultKind::Failed, text: text.to_owned() };
    assert_eq!(done, ToAddon::Done { ticket, result: Err(fault) });

    let word = encode(&Tomorrow::Rang);
    assert_eq!(decode::<Origin>(&word).unwrap(), Origin::Newer);
    assert_eq!(decode::<Track>(&word).unwrap(), Track::Newer);
    assert_eq!(decode::<Tone>(&word).unwrap(), Tone::Neutral);
    assert_eq!(decode::<Stands>(&word).unwrap(), Stands::Newer);
}

#[test]
fn a_kind_of_node_of_tomorrow_leaves_the_rest_of_the_view() {
    #[derive(Serialize)]
    struct Tomorrow {
        kind: Kinds,
        children: Vec<Node>,
    }
    #[derive(Serialize)]
    enum Kinds {
        Hologram { depth: f32 },
    }
    let kind = Kinds::Hologram { depth: 2.0 };
    let view = (Tomorrow { kind, children: vec![text("Depth")] }, text("Matches"));
    let (unknown, known): (Node, Node) = decode(&encode(&view)).unwrap();
    assert_eq!(unknown.kind, Kind::Newer);
    assert_eq!(known, text("Matches"));
}

#[test]
fn a_field_of_a_newer_version_is_passed_over() {
    let newer = Newer {
        before: vec![Some(clip()), None],
        kept: 7,
        behind: Kind::Drawing(Drawing::new(1.0, 2.0)),
    };
    let older: Older = decode(&encode(&newer)).unwrap();
    assert_eq!(older, Older { kept: 7, missing: String::new() });
}

#[test]
fn broken_bytes_are_an_error_with_a_reason() {
    let whole = encode(&ToAddon::Show {
        view: ViewId(1),
        contribution: "card".into(),
        subject: Subject::Clip(Box::new(clip())),
    });
    for len in 0..whole.len() {
        assert!(decode::<ToAddon>(&whole[..len]).is_err(), "cut off at {len}");
    }
    // Any other byte in any place: an error or another value, never a panic.
    for at in 0..whole.len() {
        for byte in [0x00, 0x81, 0x9f, 0xc1, 0xc6, 0xd9, 0xdb, 0xdd, 0xdf, 0xff] {
            let mut broken = whole.clone();
            broken[at] = byte;
            drop(decode::<ToAddon>(&broken));
        }
    }
    let cases: [(&[u8], &str); 6] = [
        (&[0xc0, 0xc0], "more behind the end"),
        // A list of four billion parts, of which none is there.
        (&[0xdd, 0xff, 0xff, 0xff, 0xff], "too many parts"),
        (&[0xc6, 0xff, 0xff, 0xff, 0xff], "the end came too early"),
        (&[0xa1, 0xff], "words that are no UTF-8"),
        (&[0xc1], "a mark the contract does not use"),
        (&[], "the end came too early"),
    ];
    for (bytes, reason) in cases {
        let error = decode::<serde_json::Value>(bytes).unwrap_err().to_string();
        assert!(error.ends_with(reason), "{bytes:x?}: {error}");
    }
    let error = decode::<Older>(&encode(&BTreeMap::from([("missing", "x")]))).unwrap_err();
    assert!(error.to_string().ends_with("missing field `kept`"), "{error}");
}

#[test]
fn a_view_as_deep_as_people_build_them_is_read_and_a_bottomless_one_refused() {
    fn nested(depth: u32) -> Node {
        (0..depth).fold(text("in the middle"), |inner, _| Node {
            kind: Kind::Column,
            children: vec![inner],
            ..Node::default()
        })
    }
    fn over(depth: u32) -> Node {
        (0..depth).fold(text("on top"), |node, _| {
            let above = Some(Box::new(Above { node, ..Above::default() }));
            Node { look: Box::new(Look { above, ..Look::default() }), ..Node::default() }
        })
    }
    // An unoptimized build takes four times the stack of the one that ships.
    let read = std::thread::Builder::new().stack_size(4 << 20);
    let read = read.spawn(|| {
        for (fits, deep) in [(nested(145), nested(160)), (over(95), over(110))] {
            assert_eq!(decode::<Node>(&encode(&fits)).unwrap(), fits);
            let error = decode::<Node>(&encode(&deep)).unwrap_err();
            assert!(error.to_string().ends_with("too much in itself"), "{error}");
        }
    });
    read.unwrap().join().unwrap();
    // Passing over something deep needs no stack at all.
    let mut bytes = vec![0x82, 0xa1, b'x'];
    bytes.extend(vec![0x91; 1_000_000]);
    bytes.extend([0xc0, 0xa4, b'k', b'e', b'p', b't', 5]);
    assert_eq!(decode::<Older>(&bytes).unwrap().kept, 5);
}

/// Regression: a message of 64 MB could become many gigabytes of small values, which ended the
/// program that read it.
#[test]
fn a_message_has_an_end_to_its_parts_however_they_lie_in_each_other() {
    let list = |count: u32| {
        let zeros = vec![0; count as usize];
        [&[0xdd][..], &count.to_be_bytes(), &zeros].concat()
    };
    let half = 1 << 21;
    let two = |last: u32| [vec![0x92], list(half - 2), list(last)].concat();
    assert_eq!(decode::<Vec<Vec<u8>>>(&two(half)).unwrap().len(), 2);
    let error = decode::<Vec<Vec<u8>>>(&two(half + 1)).unwrap_err();
    assert!(error.to_string().ends_with("too many parts"), "{error}");
}

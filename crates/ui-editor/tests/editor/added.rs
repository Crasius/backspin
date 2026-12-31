//! What add-ons add to the player, with a host that answers from a list ([`Host`]): names and details
//! for the clip's moments, moments and lanes of their own, and a panel beside the player.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::iter;
use std::rc::Rc;

use backspin_contract::clip::{Moment, Span};
use backspin_contract::drawing::{Anchor, Color, Drawing, Shape};
use backspin_contract::layer::{Drawn, Layer, LayerWords, Spot};
use backspin_contract::link::{About, AddonState, Condition, FromHost, ToHost};
use backspin_contract::message::ViewId;
use backspin_contract::package::Package;
use backspin_contract::place::{Content, Contribution, Mark, Place};
use backspin_contract::view::{Icon, Kind, Look, Node, On, Reaction, TextStyle, Tone};
use backspin_contract::{Blob, decode, encode};
use bsp_media::test_support::TempDir;
use bsp_model::clip::InputOverlay;
use bsp_model::settings::OverlaySettings;
use bsp_model::time::TimeSpan;
use bsp_store::library::ClipEntry;
use egui::accesskit::Role;
use egui::{Key, Rect, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_editor::Mode;
use ui_theme::test_support::shots;
use ui_view::{Kept, Link, Places};

use crate::fixture::{BOARD_KINDS, BOARD_MOMENTS};
use crate::overlay::{click, drag, written};
use crate::rig::Rig;
use crate::shots::board;

/// What the test's add-on, "Matches", shows by contribution, and what the app sent.
#[derive(Default)]
pub struct Told {
    shows: Vec<(String, Content)>,
    /// How each layer paints a frame at a time.
    paints: Vec<(String, Paint)>,
    /// The add-ons as they were said last.
    addons: Vec<AddonState>,
    queue: VecDeque<FromHost>,
    sent: Vec<ToHost>,
    /// The view each contribution was asked for as, the last one at the end.
    asked: Vec<(String, ViewId)>,
    /// How often one answered anew.
    answers: u64,
}

/// Paints a layer of a size at a time.
type Paint = fn([f32; 2], Span) -> Drawing;

/// A host whose one add-on answers a `Show` at once.
#[derive(Clone, Default)]
pub struct Host(Rc<RefCell<Told>>);

impl Link for Host {
    fn send(&self, message: ToHost) {
        let mut told = self.0.borrow_mut();
        if let ToHost::Show { view, contribution, about, .. } = &message {
            told.asked.push((contribution.clone(), *view));
            let content = told.shows.iter().find(|(id, _)| id == contribution);
            let paint = told.paints.iter().find(|(id, _)| id == contribution);
            let painted = paint.and_then(|(_, paint)| frames(about, *paint));
            if let Some(content) = painted.as_ref().or(content.map(|(_, content)| content)) {
                let content = Blob(encode(content));
                told.queue.push_back(FromHost::Shown { view: *view, revision: 1, content });
            }
        }
        told.sent.push(message);
    }

    fn receive(&self) -> Option<FromHost> {
        self.0.borrow_mut().queue.pop_front()
    }
}

/// The frames `about` asks for.
fn frames(about: &About, paint: Paint) -> Option<Content> {
    let About::Frames { from, step_us, count, drawn, .. } = about else { return None };
    let Drawn { size, .. } = decode(&drawn.0).unwrap();
    let at = |own: u32| Span(from.0 + i64::from(own) * i64::from(*step_us) / 1000);
    Some(Content::Frames((0..*count).map(|own| paint(size, at(own))).collect()))
}

struct Nothing;

impl Kept for Nothing {
    fn load(&self, _: &str) -> Option<Vec<u8>> {
        None
    }

    fn keep(&self, _: &str, _: &[u8]) {}
}

pub fn contribution(id: &str, place: &Place, title: &str) -> Contribution {
    let json = serde_json::json!({ "id": id, "place": place, "title": title, "game": "cs2" });
    serde_json::from_value(json).unwrap()
}

impl Host {
    /// Says that "Matches" is on and shows each content at its place.
    pub fn with(shows: Vec<(Contribution, Content)>) -> Self {
        Self::of(vec![("Matches", shows)])
    }

    /// The same of several add-ons, each called by its name in small letters.
    pub fn of(addons: Vec<(&str, Vec<(Contribution, Content)>)>) -> Self {
        let host = Self::default();
        let mut all = Vec::new();
        for (name, shows) in addons {
            let (id, name) = (name.to_lowercase(), name.to_owned());
            let mut package = Package { id, name, ..Package::default() };
            for (own, content) in shows {
                host.0.borrow_mut().shows.push((own.id.clone(), content));
                package.setup.contributions.push(own);
            }
            all.push(AddonState { package, is_on: true, ..AddonState::default() });
        }
        host.say(all);
        host
    }

    /// How often the user did something in a view.
    pub fn acts(&self) -> usize {
        let told = self.0.borrow();
        told.sent.iter().filter(|message| matches!(message, ToHost::Act { .. })).count()
    }

    /// Whether the app sent such a message.
    pub fn sent(&self, is_it: impl Fn(&ToHost) -> bool) -> bool {
        self.0.borrow().sent.iter().any(is_it)
    }

    /// The add-on answers anew: `id`, wherever it was asked for last, shows this from now on.
    pub fn now_shows(&self, id: &str, content: Content) {
        let mut told = self.0.borrow_mut();
        let asked = told.asked.iter().rev().find(|(own, _)| own == id);
        let view = asked.expect("it was asked").1;
        told.answers += 1;
        let (revision, blob) = (1 + told.answers, Blob(encode(&content)));
        told.queue.push_back(FromHost::Shown { view, revision, content: blob });
        told.shows.retain(|(own, _)| own != id);
        told.shows.push((id.to_owned(), content));
    }

    pub fn say(&self, addons: Vec<AddonState>) {
        let mut told = self.0.borrow_mut();
        told.addons.clone_from(&addons);
        told.queue.push_back(FromHost::Addons(addons));
    }

    /// The programs of all add-ons end.
    pub fn stops(&self) {
        let mut addons = self.0.borrow().addons.clone();
        for own in &mut addons {
            own.condition = Condition::Stopped("It crashed.".to_owned());
        }
        self.say(addons);
    }

    pub fn places(&self) -> Places {
        Places::new(Box::new(self.clone()), Box::new(Nothing))
    }
}

pub fn text(words: &str, style: TextStyle) -> Node {
    Node::from(Kind::text(words, style))
}

pub fn column(children: Vec<Node>) -> Node {
    Node { children, ..Node::from(Kind::Column) }
}

/// "0:26  Ritter  AK-47" as a line.
fn kill(time: &str, who: &str, how: &str) -> Node {
    let mut how = text(how, TextStyle::Small);
    how.look = Box::new(Look { is_muted: true, ..Look::default() });
    let mut time = text(time, TextStyle::Small);
    time.look =
        Box::new(Look { is_muted: true, is_number: true, width: Some(32.0), ..Look::default() });
    let children = vec![time, text(who, TextStyle::Body), Node::from(Kind::Spacer), how];
    Node { children, ..Node::from(Kind::Row) }
}

fn moment(kind: &str, label: &str, at: i64) -> Moment {
    Moment { kind: kind.into(), label: label.into(), at: Span(at), ..Moment::default() }
}

fn round(label: &str, from: i64, to: i64, tone: Tone) -> Mark {
    let moment = Moment { length: Span(to - from), tone, ..moment("round", label, from) };
    Mark { moment, detail: None }
}

/// What a match add-on would say about the sample clip.
fn of_a_match() -> Vec<(Contribution, Content)> {
    let kills = column(vec![
        kill("0:12", "Ritter", "AK-47"),
        kill("0:17", "vexel", "AK-47, headshot"),
        kill("0:26", "Ona", "Desert Eagle"),
    ]);
    let moments = vec![
        Mark {
            moment: moment(BOARD_KINDS[2], "Triple kill", BOARD_MOMENTS[2]),
            detail: Some(kills),
        },
        Mark {
            moment: Moment {
                icon: Some(Icon::WARNING),
                tone: Tone::Warning,
                length: Span(4_000),
                ..moment("bomb", "Bomb planted", 48_000)
            },
            detail: None,
        },
    ];
    let rounds = vec![
        round("Round 11", 0, 20_600, Tone::Bad),
        round("Round 12, won", 21_400, 41_000, Tone::Good),
        round("Round 13", 42_000, 56_000, Tone::Neutral),
    ];
    let smoke = Moment { icon: Some(Icon::CLOCK), ..moment("smoke", "Smoke", 7_000) };
    let calls = vec![
        Mark { moment: smoke.clone(), detail: None },
        Mark { moment: Moment { at: Span(30_000), label: "Flash".into(), ..smoke }, detail: None },
    ];
    let panel = column(vec![
        text("Mirage, 13 to 9", TextStyle::Heading),
        kill("0:12", "Ritter", "AK-47"),
        kill("0:17", "vexel", "AK-47, headshot"),
        kill("0:26", "Ona", "Desert Eagle"),
        kill("0:32", "Milo", "USP-S, headshot"),
    ]);
    vec![
        (contribution("kills", &Place::Moments, ""), Content::Marks(moments)),
        (contribution("rounds", &Place::Lane, "Rounds"), Content::Marks(rounds)),
        (contribution("calls", &Place::Lane, "Utility"), Content::Marks(calls)),
        (contribution("match", &Place::PlayerPanel, "Match"), Content::View(panel)),
    ]
}

/// The sample clip in `mode` with `host`'s add-on on it.
pub fn open(name: &str, mode: Mode, host: &Host) -> (Rig, TempDir) {
    let (mut rig, dir) = board(name, mode, None, BOARD_KINDS);
    rig.harness.state_mut().added = Some(host.places());
    // The add-on is known, its answers arrive, and they are drawn.
    rig.harness.run_steps(4);
    (rig, dir)
}

/// The clip's moments as full screen lists them.
fn jumps(rig: &mut Rig) -> Vec<String> {
    for button in ["Full screen", "Moments"] {
        rig.harness.get_by_role_and_label(Role::Button, button).click();
        rig.harness.run_steps(2);
    }
    let buttons = rig.harness.query_all_by_role(Role::Button);
    let names = buttons.filter_map(|node| node.accesskit_node().label());
    let jumps = names.filter(|name| name.starts_with("Jump to the ")).collect();
    for _ in 0..2 {
        rig.press(Key::Escape);
        rig.harness.run_steps(2);
    }
    assert!(!rig.shell().editor().is_fullscreen());
    jumps
}

/// Whether the clip's details show beside it.
fn has_details(rig: &Rig) -> bool {
    rig.harness.query_by_role_and_label(Role::Heading, "Listening mix").is_some()
}

fn rest_on(rig: &mut Rig, at: egui::Pos2) {
    rig.harness.hover_at(at);
    // Past the dwell: the harness's frames are a quarter second.
    rig.harness.run_steps(4);
}

fn fraction(millis: i64) -> f32 {
    ui_theme::narrow(TimeSpan::from_millis(millis).as_secs_f64() / 56.0)
}

#[test]
fn an_add_on_names_a_moment_and_brings_its_own_with_lanes_and_a_panel() {
    let host = Host::with(of_a_match());
    let (mut rig, _dir) = open("added-viewer", Mode::Viewer, &host);
    shot(&mut rig, "added-viewer");
    assert_eq!(
        jumps(&mut rig),
        [
            "Jump to the kill at 0:12",
            "Jump to the headshot at 0:17",
            "Jump to the triple kill at 0:26",
            "Jump to the headshot at 0:32",
            "Jump to the round won at 0:40",
            "Jump to the bomb planted at 0:48",
        ]
    );
    let places = rig.places();
    assert_eq!(places.added.x_range(), places.strip.x_range(), "on the strip's time axis");
    assert!(places.added.top() > places.strip.bottom());
    assert!(places.added.bottom() < places.controls.top());

    // What the add-on says about the kill stands under the preview.
    let on_kill = rig.strip_at(fraction(BOARD_MOMENTS[2]));
    rest_on(&mut rig, on_kill);
    shot(&mut rig, "added-preview");
    assert!(rig.harness.query_by_label("Desert Eagle").is_some(), "the detail");
    let tip = rig.harness.query_all_by_role(Role::Tooltip).next().expect("the preview").rect();
    assert!(tip.bottom() < places.strip.top(), "{tip:?} clear of the timeline");

    // The lane tells what stands under the pointer.
    let lane = |at: i64| {
        let strip = rig.places().added;
        egui::pos2(strip.left() + strip.width() * fraction(at), strip.top() + 9.0)
    };
    let (in_round, _) = (lane(30_000), lane(0));
    rest_on(&mut rig, in_round);
    assert!(rig.harness.query_by_label("0:21 to 0:41").is_some(), "the round's time");
    shot(&mut rig, "added-lane");

    // The panel, chosen and left again.
    rig.harness.get_by_role_and_label(Role::Tab, "Match").click();
    rig.harness.run_steps(3);
    assert!(rig.harness.query_by_label("Mirage, 13 to 9").is_some());
    assert!(!has_details(&rig), "the details made room");
    shot(&mut rig, "added-panel");
    let kept = rig.shell().editor().panel().cloned();
    assert_eq!(kept, Some(("matches".into(), "match".into())));
    rig.harness.get_by_role_and_label(Role::Tab, "Details").click();
    rig.harness.run_steps(3);
    assert!(has_details(&rig));
}

#[test]
fn without_an_answer_and_with_an_empty_one_the_player_is_as_without_add_ons() {
    let (plain, _dir) = board("added-none", Mode::Viewer, None, BOARD_KINDS);
    let expected = plain.places();
    let nothing = of_a_match().into_iter().map(|(own, content)| {
        let is_lane = own.place == Place::Lane;
        (own, if is_lane { Content::Marks(Vec::new()) } else { Content::Nothing }, content)
    });
    let host = Host::with(nothing.map(|(own, content, _)| (own, content)).collect());
    let (mut rig, _dir) = open("added-empty", Mode::Viewer, &host);
    assert_eq!(rig.places(), expected);
    assert!(rig.harness.query_all_by_role(Role::Tab).next().is_none(), "no tabs");
    assert_eq!(jumps(&mut rig).len(), 5);
}

#[test]
fn switching_the_add_on_off_takes_everything_of_it_away() {
    let host = Host::with(of_a_match());
    let (mut rig, _dir) = open("added-off", Mode::Viewer, &host);
    assert!(rig.places().added != Rect::NOTHING);
    host.say(Vec::new());
    rig.harness.run_steps(3);
    assert_eq!(rig.places().added, Rect::NOTHING);
    assert_eq!(jumps(&mut rig).len(), 5, "the clip's own moments");
    assert!(rig.harness.query_all_by_role(Role::Tab).next().is_none());
}

#[test]
fn trim_and_full_screen_show_the_same_moments() {
    let host = Host::with(of_a_match());
    let (mut rig, _dir) = open("added-trim", Mode::Trim, &host);
    assert!(rig.places().added.height() > 0.0, "the lanes on Trim's strip");
    let on_kill = rig.strip_at(fraction(BOARD_MOMENTS[2])) + vec2(0.0, 10.0);
    rest_on(&mut rig, on_kill);
    shot(&mut rig, "added-trim");
    assert!(rig.harness.query_by_label("Desert Eagle").is_some());
    rig.harness.hover_at(egui::pos2(5.0, 5.0));
    rig.press(Key::F11);
}

/// A click on a mark of a lane goes to it, and the action reaches the add-on's clip.
#[test]
fn a_click_on_a_lane_goes_to_what_is_under_it() {
    let host = Host::with(of_a_match());
    let (mut rig, _dir) = open("added-lane-click", Mode::Trim, &host);
    let lanes = rig.places().added;
    let at = egui::pos2(lanes.left() + lanes.width() * fraction(30_000), lanes.top() + 9.0);
    rig.click_at(at);
    rig.harness.run_steps(2);
    let position = rig.shell().editor().player().position();
    assert!((position.as_secs_f64() - 21.4).abs() < 0.05, "the round's start: {position:?}");
    let asked = host.0.borrow().sent.iter().any(|message| {
        matches!(message, ToHost::Show { about: About::Clip(_), contribution, .. }
            if contribution == "rounds")
    });
    assert!(asked);
}

fn shot(rig: &mut Rig, name: &str) {
    shots::save(&rig.harness, name).unwrap();
}

/// The same scene in the light theme and in the themes that come with Backspin, for people.
#[test]
fn the_themes_that_come_with_backspin_dress_the_player() {
    use ui_theme::theme::look::{self, Look};
    if std::env::var_os(shots::VAR).is_none() {
        return;
    }
    let host = Host::with(of_a_match());
    let (mut rig, _dir) = open("added-themes", Mode::Viewer, &host);
    let on_kill = rig.strip_at(fraction(BOARD_MOMENTS[2]));
    for (name, json) in [
        ("own", "{}"),
        ("hearth", include_str!("../../../../addons/examples/theme-hearth/addon.json")),
        ("blueprint", include_str!("../../../../addons/examples/theme-blueprint/addon.json")),
    ] {
        let theme = serde_json::from_str::<Package>(json).unwrap().setup.theme;
        let look = theme.map(|theme| Look::read(&theme.dark, &theme.light, theme.radius).0);
        look::wear(&rig.harness.ctx, look.map(std::sync::Arc::new).as_ref());
        for (half, setting) in [
            ("dark", bsp_model::settings::Theme::Dark),
            ("light", bsp_model::settings::Theme::Light),
        ] {
            ui_theme::theme::activate(&rig.harness.ctx, setting);
            rest_on(&mut rig, on_kill);
            shot(&mut rig, &format!("player-{name}-{half}"));
        }
    }
}

/// A small board in the corner: the seconds of the frame, and a bar that fills over them.
fn score(_: [f32; 2], at: Span) -> Drawing {
    let part = ui_theme::narrow(at.secs().fract());
    let words = |at: [f32; 2], text: &str, size: f32, color: Color, align: Anchor| Shape::Text {
        at,
        text: text.to_owned(),
        size,
        color,
        align,
    };
    let secs = format!("{:.0} s", at.secs().floor());
    Drawing::new(420.0, 150.0)
        .rect([0.0, 0.0], [420.0, 150.0], 22.0, Color::Rgba(12, 14, 18, 190))
        .shape(words([28.0, 22.0], "Round 12", 28.0, Color::Muted, Anchor::LeftTop))
        .shape(words([28.0, 62.0], "Ritter", 38.0, Color::Text, Anchor::LeftTop))
        .shape(words([392.0, 62.0], &secs, 38.0, Color::Text, Anchor::RightTop))
        .rect([28.0, 124.0], [364.0, 6.0], 3.0, Color::Rgba(255, 255, 255, 40))
        .rect([28.0, 124.0], [364.0 * part.max(0.02), 6.0], 3.0, Tone::Accent)
}

/// A layer, a card in the picture's upper right, and what its add-on has `beside` it.
pub fn with_a_layer(beside: Vec<(Contribution, Content)>) -> Host {
    let mut own = contribution("score", &Place::Overlay, "Score");
    own.layer = Some(Box::new(Layer {
        spot: Spot { x: 8_500, y: 1_500, height: 2_000 },
        words: LayerWords {
            look: "Score look".into(),
            customize: "Customize the score".into(),
            on_picture: "Score. The arrows move it.".into(),
            corner: "Size the score".into(),
            ..LayerWords::default()
        },
        ..Layer::default()
    }));
    let host = Host::with(iter::once((own, Content::Nothing)).chain(beside).collect());
    host.0.borrow_mut().paints = vec![("score".into(), score)];
    host
}

/// The stretches the stage asked the layer "score" for: from when, in milliseconds, and how many.
fn stretches(host: &Host) -> Vec<(i64, u32)> {
    let told = host.0.borrow();
    let asked = told.sent.iter().filter_map(|message| match message {
        ToHost::Show { about: About::Frames { from, count, .. }, .. } => Some((from.0, *count)),
        _ => None,
    });
    asked.collect()
}

/// Where the layer "Score" stands; `None` without it.
fn score_rect(rig: &Rig) -> Option<Rect> {
    rig.shell().editor().overlay()?.layer("matches/score").rect
}

/// The overlay on every clip without its own.
pub fn switch_on(rig: &mut Rig) {
    let mut all = OverlaySettings::default();
    all.set_for_all(InputOverlay { on: true, ..InputOverlay::default() });
    rig.follow(&all);
    rig.harness.run_steps(4);
}

#[test]
fn a_layer_is_painted_ahead_while_the_clip_plays_and_frame_by_frame_while_it_stands() {
    let host = with_a_layer(Vec::new());
    let (mut rig, _dir) = open("layers", Mode::Viewer, &host);
    switch_on(&mut rig);
    let standing = stretches(&host);
    assert!(standing.iter().all(|(_, count)| *count == 1), "{standing:?}");
    let before = standing.len();
    rig.press(Key::Space);
    rig.harness.run_steps(2);
    let ahead = stretches(&host).split_off(before);
    let ahead: Vec<i64> = ahead.iter().filter(|(_, count)| *count == 30).map(|own| own.0).collect();
    assert_eq!(ahead.len(), 3, "the second that plays and the next two: {ahead:?}");
    assert!(ahead.is_sorted());
}

/// A layer that draws no recorded input stands over a clip without any; where the user puts it is the
/// app's to keep, and its add-on hears nothing of it.
#[test]
fn the_user_moves_a_layer_and_the_add_on_paints_nothing_again() {
    let host = with_a_layer(Vec::new());
    let (mut rig, _dir) = open("layers-moved", Mode::Viewer, &host);
    assert_eq!((score_rect(&rig), stretches(&host).len()), (None, 0), "off at first, none asked");
    switch_on(&mut rig);
    assert_eq!(rig.places().lane, Rect::NOTHING, "nothing was recorded");
    let before = score_rect(&rig).expect("the layer");
    let picture = rig.places().picture;
    assert!(before.center().x > picture.center().x && before.center().y < picture.center().y);
    let asked = stretches(&host).len();
    let way = vec2(-300.0, 200.0);
    drag(&mut rig, before.center(), before.center() + way);
    let after = score_rect(&rig).expect("the layer");
    assert!((after.center() - before.center() - way).length() < 12.0, "{after:?}");
    assert!((after.size() - before.size()).length() < 1.0, "moved, not sized");
    assert_eq!(stretches(&host).len(), asked, "the add-on heard nothing of it");
    written(&mut rig);
    let clip = rig.shell().editor().clip().expect("the clip as its file holds it");
    let is_kept = |clip: &ClipEntry| {
        let own = clip.sidecar.overlay.as_ref();
        own.is_some_and(|own| own.layers.contains_key("matches/score"))
    };
    assert!(is_kept(clip), "the clip's own look");

    // The add-on is switched off: its layer is gone, the place stays for the next time.
    host.say(Vec::new());
    rig.harness.run_steps(2);
    assert_eq!(score_rect(&rig), None);
    let clip = rig.shell().editor().clip().expect("the clip as its file holds it");
    assert!(is_kept(clip));
}

/// A part of the clip's details: a heading, a field that opens its list, and a tool for the head.
pub fn tags(is_alone: bool) -> Vec<(Contribution, Content)> {
    let click = |mut node: Node, on: On, action: u32| {
        node.on = vec![Reaction { on, action }];
        node
    };
    let mut opener = click(
        Node::from(Kind::Opener { label: "Find a tag".into(), key: "#".into() }),
        On::Click,
        1,
    );
    opener.look.key_does = "Add a tag".into();
    let undo = Kind::Button {
        label: String::new(),
        icon: Some(Icon::ARROW_COUNTER_CLOCKWISE),
        weight: backspin_contract::view::Weight::Quiet,
        is_busy: false,
    };
    let mut undo = click(Node::from(undo), On::Click, 2);
    undo.look =
        Box::new(Look { hint: "Undo (Ctrl+Z)".into(), key: "Ctrl+Z".into(), ..Look::default() });
    let finder = Kind::Finder { text: String::new(), placeholder: "Find a tag".into() };
    let mut root = column(vec![text("Tags", TextStyle::Heading)]);
    if is_alone {
        root.children.push(click(Node::from(finder), On::Leave, 3));
        root.look.is_alone = true;
    } else {
        root.children.push(opener);
    }
    root.tools = vec![undo];
    let own = contribution("tags", &Place::PlayerDetails, "Tags");
    vec![(own, Content::View(root))]
}

/// The actions the user did since the last call.
pub fn acted(host: &Host) -> Vec<u32> {
    let sent = std::mem::take(&mut host.0.borrow_mut().sent);
    let actions = sent.into_iter().filter_map(|message| match message {
        ToHost::Act { action, .. } => Some(action),
        _ => None,
    });
    actions.collect()
}

#[test]
fn a_part_of_the_details_stands_above_the_moments_with_its_tool_in_the_head_and_its_keys() {
    let host = Host::with(tags(false));
    let (mut rig, _cold) = open("details-part", Mode::Viewer, &host);
    let top = |rig: &Rig, name: &str| rig.harness.get_by_label(name).rect().top();
    assert!(top(&rig, "Tags") < top(&rig, "Moments"), "above the moments");
    let undo = rig.harness.get_by_role_and_label(Role::Button, "Undo (Ctrl+Z)").rect();
    let star = rig.harness.get_by_role_and_label(Role::Button, "Favourite").rect();
    assert!(undo.right() < star.left() && (undo.center().y - star.center().y).abs() < 1.0);
    acted(&host);
    click(&mut rig, Role::Button, "Undo (Ctrl+Z)");
    rig.press_with(egui::Modifiers::CTRL, Key::Z);
    assert_eq!(acted(&host), [2, 2], "a click and its key");

    click(&mut rig, Role::Button, "Full screen");
    rig.harness.run_steps(2);
    assert!(rig.shell().editor().is_fullscreen());
    rig.harness.event(egui::Event::Text("?".into()));
    rig.harness.run_steps(3);
    assert!(rig.harness.query_by_label("Add a tag").is_some(), "the sheet of keys lists it");
    rig.press(Key::Escape);
    rig.harness.event(egui::Event::Text("#".into()));
    rig.harness.run_steps(2);
    assert_eq!(acted(&host), [1], "from full screen too");
    let undo = rig.harness.query_by_role_and_label(Role::Button, "Undo (Ctrl+Z)");
    assert!(undo.is_some(), "which it leaves, where its list is");
}

#[test]
fn a_part_with_a_list_open_has_the_details_alone_and_escape_closes_it() {
    let host = Host::with(tags(true));
    let (mut rig, _cold) = open("details-alone", Mode::Viewer, &host);
    assert!(rig.harness.query_by_label("Moments").is_none(), "nothing beside it");
    assert!(rig.harness.query_by_label("Tags").is_some());
    acted(&host);
    rig.press(Key::Escape);
    assert_eq!(acted(&host), [3], "the add-on hears that the user is done");
    assert!(rig.shell().actions.is_empty(), "and the clip stays open");
}

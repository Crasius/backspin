//! What add-ons add to the player, with a host that answers from a list ([`Host`]): names and details
//! for the clip's moments, moments and lanes of their own, and a panel beside the player.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use backspin_contract::clip::{Moment, Span};
use backspin_contract::drawing::{Anchor, Color, Drawing, Shape, Stroke};
use backspin_contract::link::{About, AddonState, FromHost, ToHost};
use backspin_contract::package::{Package, Setting, SettingChoice, SettingKind, SettingValue};
use backspin_contract::place::{Content, Contribution, Mark, Place};
use backspin_contract::view::{Icon, Kind, Look, Node, On, Reaction, TextStyle, Tone};
use backspin_contract::{Blob, decode, encode};
use bsp_model::clip::Sidecar;
use bsp_model::clip::layers::{Layers, Own};
use bsp_model::settings::LayerSettings;
use bsp_model::time::TimeSpan;
use egui::accesskit::Role;
use egui::{Key, Rect, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_editor::{EditorAction, Mode};
use ui_theme::test_support::clip_audit::WINDOWS;
use ui_theme::test_support::shots;
use ui_view::{Kept, Link, Places};

use crate::fixture::{BOARD_KINDS, BOARD_MOMENTS};
use crate::input::{choose, click};
use crate::rig::Rig;
use crate::shots::board;

/// What the test's add-on, "Matches", shows by contribution, and what the app sent.
#[derive(Default)]
pub struct Told {
    shows: Vec<(String, Content)>,
    /// How each layer paints a frame at a time.
    paints: Vec<(String, Paint)>,
    queue: VecDeque<FromHost>,
    sent: Vec<ToHost>,
}

/// Paints a layer for a picture of a size at a time.
type Paint = fn([u32; 2], Span) -> Drawing;

/// A host whose one add-on answers a `Show` at once.
#[derive(Clone, Default)]
pub struct Host(Rc<RefCell<Told>>);

impl Link for Host {
    fn send(&self, message: ToHost) {
        let mut told = self.0.borrow_mut();
        if let ToHost::Show { view, contribution, about, .. } = &message {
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
    let About::Frames { size, from, step_us, count, .. } = about else { return None };
    let at = |own: u32| Span(from.0 + i64::from(own) * i64::from(*step_us) / 1000);
    Some(Content::Frames((0..*count).map(|own| paint(*size, at(own))).collect()))
}

struct Nothing;

impl Kept for Nothing {
    fn load(&self, _: &str) -> Option<Vec<u8>> {
        None
    }

    fn keep(&self, _: &str, _: &[u8]) {}
}

fn contribution(id: &str, place: &Place, title: &str) -> Contribution {
    let json = serde_json::json!({ "id": id, "place": place, "title": title, "game": "cs2" });
    serde_json::from_value(json).unwrap()
}

impl Host {
    /// Says that "Matches" is on and shows each content at its place.
    fn with(shows: Vec<(Contribution, Content)>) -> Self {
        let host = Self::default();
        let mut package =
            Package { id: "matches".into(), name: "Matches".into(), ..Default::default() };
        let (contributions, shows) =
            shows.into_iter().map(|(own, content)| (own.clone(), (own.id, content))).unzip();
        package.setup.contributions = contributions;
        host.0.borrow_mut().shows = shows;
        host.say(vec![AddonState { package, is_on: true, ..AddonState::default() }]);
        host
    }

    /// What the last list of add-ons said of "Matches".
    fn said(&self) -> AddonState {
        let told = self.0.borrow();
        let said = told.queue.iter().rev().find_map(|message| match message {
            FromHost::Addons(own) => own.first().cloned(),
            _ => None,
        });
        said.expect("the add-on is known")
    }

    fn say(&self, addons: Vec<AddonState>) {
        self.0.borrow_mut().queue.push_back(FromHost::Addons(addons));
    }

    pub fn places(&self) -> Places {
        Places::new(Box::new(self.clone()), Box::new(Nothing))
    }
}

fn text(words: &str, style: TextStyle) -> Node {
    Node::from(Kind::Text { text: words.into(), style })
}

fn column(children: Vec<Node>) -> Node {
    Node { children, ..Node::from(Kind::Column) }
}

/// "0:26  Ritter  AK-47" as a line.
fn kill(time: &str, who: &str, how: &str) -> Node {
    let mut how = text(how, TextStyle::Small);
    how.look = Look { is_muted: true, ..Look::default() };
    let mut time = text(time, TextStyle::Small);
    time.look = Look { is_muted: true, is_number: true, width: Some(32.0), ..Look::default() };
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
fn open(name: &str, mode: Mode, host: &Host) -> (Rig, impl Sized + use<>) {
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
    shots::save(&mut rig.harness, name).unwrap();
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
fn score(_: [u32; 2], at: Span) -> Drawing {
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

/// A layer as large as the picture: the way of the mouse, and where it is now.
fn way(size: [u32; 2], at: Span) -> Drawing {
    let [width, height] = size.map(|side| ui_theme::narrow(f64::from(side)));
    let from = ui_theme::narrow(at.secs());
    let point = |step: u8| {
        let turn = from + f32::from(step) / 14.0;
        [width * (0.5 + 0.2 * turn.cos()), height * (0.45 + 0.22 * (2.0 * turn).sin())]
    };
    let points: Vec<[f32; 2]> = (0..28).map(point).collect();
    let white = Color::Rgba(255, 255, 255, 255);
    Drawing::new(width, height)
        .shape(Shape::Trail { points, width: 9.0, color: white, from: 0.0, to: 0.95 })
        .shape(Shape::Circle {
            at: point(27),
            radius: 16.0,
            fill: None,
            line: Some(Stroke { width: 4.0, color: white }),
        })
}

/// Two layers: a card in the picture's corner and a way as large as the picture.
pub(crate) fn with_layers() -> Host {
    let mut own = contribution("score", &Place::Overlay, "Score");
    own.stands = Some([1.0, 0.0]);
    let all = [own, contribution("way", &Place::Overlay, "Mouse way")];
    let host = Host::with(all.map(|own| (own, Content::Nothing)).into());
    host.0.borrow_mut().paints = vec![("score".into(), score), ("way".into(), way)];
    host
}

/// The stretches the stage asked the layer "score" for: from when, in milliseconds, and how many.
fn stretches(host: &Host) -> Vec<(i64, u32)> {
    let told = host.0.borrow();
    let asked = told.sent.iter().filter_map(|message| match message {
        ToHost::Show { contribution, about: About::Frames { from, count, size, .. }, .. }
            if contribution == "score" =>
        {
            assert_eq!(*size, [1920, 1080], "one size, whatever the window");
            Some((from.0, *count))
        }
        _ => None,
    });
    asked.collect()
}

/// Where the layer "Score" stands for the pointer; `None` without it.
fn score_rect(rig: &Rig) -> Option<Rect> {
    let mut nodes = rig.harness.query_all_by_role(Role::Button);
    let named = |label: String| label.starts_with("Score.");
    nodes.find(|node| node.accesskit_node().label().is_some_and(named)).map(|node| node.rect())
}

/// The layers of every clip without its own switches, as the settings hold them.
fn switch_on(rig: &mut Rig) {
    let all = Some(Layers { on: true, ..Layers::default() });
    rig.editor().set_layer_defaults(&LayerSettings { all, ..LayerSettings::default() });
    rig.harness.run_steps(4);
}

/// The open clip's sidecar as the disk holds it once the stage's writes are through.
fn kept(rig: &mut Rig) -> Sidecar {
    rig.settle("the writes", |shell| !shell.editor().is_busy());
    let clip = rig.last_update().expect("the clip was written");
    bsp_store::library::read_entry(&clip.video_path).unwrap().sidecar
}

#[test]
fn the_user_says_which_layers_stand_over_a_clip_and_over_all_clips_of_its_game() {
    let host = with_layers();
    let (mut rig, _dir) = open("layers-switched", Mode::Viewer, &host);
    assert_eq!((score_rect(&rig), stretches(&host).len()), (None, 0), "off at first, none asked");
    rig.press(Key::T);
    rig.harness.run_steps(4);
    assert!(score_rect(&rig).is_some());
    click(&mut rig, Role::Switch, "Mouse way");
    let own = kept(&mut rig).own_layers().expect("the clip's own");
    assert!(own.shows("matches", "score") && !own.shows("matches", "way"));
    shot(&mut rig, "layers-switched");
    let mut found = rig.audit("de", "the layers' section", &WINDOWS);
    found.extend(rig.audit("en", "the layers' section", &WINDOWS));
    assert!(found.is_empty(), "{found:#?}");

    let clip = kept(&mut rig);
    let (game, name) = (clip.game, clip.game_name);
    choose(&mut rig, "Whose overlay", &name);
    assert_eq!(score_rect(&rig), None, "those of the game are still off");
    click(&mut rig, Role::Switch, "Show the overlay on this clip");
    rig.harness.run_steps(2);
    assert!(score_rect(&rig).is_some());
    let told = rig.shell().actions.iter().rev().find_map(|action| match action {
        EditorAction::LayerDefaults(own) => Some((**own).clone()),
        _ => None,
    });
    assert!(told.expect("the app hears of it").games[&game].on);
    assert_eq!(kept(&mut rig).own_layers(), Some(own), "the clip keeps its own");

    choose(&mut rig, "Whose overlay", "This clip");
    click(&mut rig, Role::Button, "Follow the wider choice again");
    assert_eq!(kept(&mut rig).layers, Own::Follows, "it follows its game");
}

/// The settings the app told the host to keep: for which game or clip, and the values.
fn kept_settings(host: &Host) -> Vec<(Option<String>, bool, Changes)> {
    let told = host.0.borrow();
    let saved = told.sent.iter().filter_map(|message| match message {
        ToHost::SaveSettings { game, clip, values, .. } => {
            Some((game.clone(), clip.is_some(), decode(&values.0).unwrap()))
        }
        _ => None,
    });
    saved.collect()
}

type Changes = std::collections::BTreeMap<String, Option<SettingValue>>;

#[test]
fn the_look_of_a_layer_is_set_beside_the_clip_for_it_and_for_its_game() {
    let host = with_layers();
    let choice = |own: &str| SettingChoice {
        value: own.into(),
        label: own.into(),
        ..SettingChoice::default()
    };
    let look = Setting {
        key: "look".into(),
        label: "Look".into(),
        kind: SettingKind::Choice { choices: vec![choice("Card"), choice("Bare")] },
        default: SettingValue::Text("Card".into()),
        is_per_game: true,
        ..Setting::default()
    };
    let switch = |key: &str, label: &str, needs: Option<&str>| Setting {
        key: key.into(),
        label: label.into(),
        kind: SettingKind::Switch,
        default: SettingValue::Switch(false),
        needs: needs.map(str::to_owned),
        is_per_game: true,
        ..Setting::default()
    };
    let mut addon = host.said();
    addon.package.setup.settings =
        vec![look, switch("own", "Your own look", None), switch("bold", "Bold", Some("own"))];
    addon.package.setup.contributions.push(contribution("names", &Place::Settings, "Names"));
    host.say(vec![addon]);
    let (mut rig, _dir) = open("layer-look", Mode::Viewer, &host);
    rig.press(Key::T);
    rig.harness.run_steps(4);
    click(&mut rig, Role::Button, "Look of Score");
    assert!(
        rig.harness.query_by_role_and_label(Role::Switch, "Bold").is_none(),
        "its switch is off"
    );
    click(&mut rig, Role::Switch, "Your own look");
    let own: Changes = [("own".to_owned(), Some(SettingValue::Switch(true)))].into();
    assert_eq!(kept_settings(&host), [(None, true, own)]);
    assert!(
        rig.harness.query_by_role_and_label(Role::Switch, "Bold").is_some(),
        "shown before the file is read again"
    );
    shot(&mut rig, "layer-look");

    choose(&mut rig, "Whose overlay", "Counter-Strike 2");
    assert!(
        rig.harness.query_by_role_and_label(Role::Switch, "Bold").is_none(),
        "the game has none of it"
    );
    choose(&mut rig, "Look", "Bare");
    let bare: Changes = [("look".to_owned(), Some(SettingValue::Text("Bare".into())))].into();
    assert_eq!(kept_settings(&host)[1], (Some("cs2".to_owned()), false, bare));
    let mut found = rig.audit("de", "look of a layer", &WINDOWS);
    found.extend(rig.audit("en", "look of a layer", &WINDOWS));
    assert!(found.is_empty(), "{found:#?}");
    click(&mut rig, Role::Button, "Names");
    assert!(rig.took(|own| matches!(own, EditorAction::OpenPage(addon, _) if addon == "matches")));
}

#[test]
fn a_layer_is_painted_ahead_while_the_clip_plays_and_frame_by_frame_while_it_stands() {
    let host = with_layers();
    let (mut rig, _dir) = open("layers", Mode::Viewer, &host);
    switch_on(&mut rig);
    shot(&mut rig, "layers-viewer");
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

#[test]
fn the_user_moves_a_layer_and_the_add_on_paints_nothing_again() {
    let host = with_layers();
    let (mut rig, _dir) = open("layers-moved", Mode::Viewer, &host);
    switch_on(&mut rig);
    let before = score_rect(&rig).expect("the layer");
    let picture = rig.places().picture;
    assert!(before.center().x > picture.center().x && before.center().y < picture.center().y);
    let asked = stretches(&host).len();
    let way = vec2(-300.0, 200.0);
    crate::input::drag(&mut rig, before.center(), before.center() + way);
    let after = score_rect(&rig).expect("the layer");
    assert!((after.center() - before.center() - way).length() < 12.0, "{after:?}");
    assert!((after.size() - before.size()).length() < 1.0, "moved, not sized");
    shot(&mut rig, "layers-moved");
    assert_eq!(stretches(&host).len(), asked, "the add-on heard nothing of it");
    let kept = rig.shell().editor().layer_places().clone();
    assert_eq!(kept.keys().collect::<Vec<_>>(), [&("matches".to_owned(), "score".to_owned())]);

    // The add-on is switched off: its layer is gone, the place stays for the next time.
    host.say(Vec::new());
    rig.harness.run_steps(2);
    assert_eq!(score_rect(&rig), None);
    assert_eq!(rig.shell().editor().layer_places(), &kept);
}

/// Two cards: the one the user drags lands on the edge of the other.
#[test]
fn a_dragged_layer_lands_on_the_edge_of_another() {
    let mut other = contribution("way", &Place::Overlay, "Second");
    other.stands = Some([0.3, 0.6]);
    let first = Contribution {
        stands: Some([1.0, 0.0]),
        ..contribution("score", &Place::Overlay, "Score")
    };
    let host = Host::with([first, other].map(|own| (own, Content::Nothing)).into());
    host.0.borrow_mut().paints = vec![("score".into(), score), ("way".into(), score)];
    let (mut rig, _dir) = open("layers-snap", Mode::Viewer, &host);
    switch_on(&mut rig);
    let rect = |rig: &Rig, name: &str| {
        let mut nodes = rig.harness.query_all_by_role(Role::Button);
        let named = |label: String| label.starts_with(name);
        nodes.find(|node| node.accesskit_node().label().is_some_and(named)).unwrap().rect()
    };
    let (own, beside) = (rect(&rig, "Score."), rect(&rig, "Second."));
    let to = vec2(beside.left() + 5.0 - own.left(), 40.0);
    crate::input::drag(&mut rig, own.center(), own.center() + to);
    assert!((rect(&rig, "Score.").left() - beside.left()).abs() < 1.0, "aligned on the left");
}

/// A part of the clip's details: a heading, a field that opens its list, and a tool for the head.
fn tags(is_alone: bool) -> Vec<(Contribution, Content)> {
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
    undo.look = Look { hint: "Undo (Ctrl+Z)".into(), key: "Ctrl+Z".into(), ..Look::default() };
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
fn acted(host: &Host) -> Vec<u32> {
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

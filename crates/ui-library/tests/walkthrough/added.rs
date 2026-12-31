//! What add-ons put on the wall: groups with their headings among several games and alone, the words
//! on cards, entries in the clip menu, keys, the choice of a grouping, and that nothing moves under
//! the user's hand. The host is played (`crate::host`).

mod areas;
mod areas_measure;
mod groups;
mod keys;
mod menu;
mod picks;
mod rows;
mod still;

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use backspin_contract::clip::ClipId as Id;
use backspin_contract::drawing::{Color, Drawing, Shape};
use backspin_contract::link::About;
use backspin_contract::place::{
    Badge, Card, Content, Contribution, Does, Group, Heading, Kept, MomentFilter, NamedPicture,
    Place, WallFilter,
};
use backspin_contract::view::{
    Icon, Kind, MenuEntry, Node, Picture, Shows, Space, TextStyle, Tone, Value, Weight,
};
use bsp_media::RgbaImage;
use bsp_model::game::GameId;
use bsp_model::settings::Theme;
use bsp_store::library::picture;
use egui::accesskit::Role;
use egui::{Key, Modifiers, MouseWheelUnit, Pos2, Rect, Vec2, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_library::logic::filter::{Filter, Own, Pick};
use ui_library::logic::moment::Moment;
use ui_library::logic::place::Where;
use ui_library::{Choices, PictureSource, Unplayable};
use ui_theme::test_support::{clip_audit, shots};

use crate::host::{Done, Host, adds, slope};
use crate::support::{self, App, Clip, HeldWrites, Scratch, card_rect, cards, settle, wheel};

const LEAGUE: &str = "league-of-legends";
const VALORANT: &str = "valorant";
const KOVAAKS: &str = "kovaaks";
const BOARD: Vec2 = vec2(1440.0, 900.0);
const SMALLEST: Vec2 = vec2(960.0, 640.0);

/// The clips: an evening of several games, a match over midnight, and days before the add-ons.
fn clips() -> Vec<Clip> {
    let at = |id: u128, game: &'static str, minutes: i64| Clip::new(id).of(game).at(minutes);
    let mut clips = vec![
        at(1, "cs2", 5),
        at(2, LEAGUE, 20),
        at(3, LEAGUE, 30).titled(None).with(&["kill", "kill"]),
        at(4, LEAGUE, 42),
        at(5, LEAGUE, 70),
        at(6, LEAGUE, 85),
        at(15, "the-finals", 240),
        at(16, "the-finals", 250),
        at(17, LEAGUE, 300),
        at(18, KOVAAKS, 400),
        at(19, KOVAAKS, 410),
        at(20, LEAGUE, 1278),
        at(21, LEAGUE, 1300),
        at(22, "cs2", 1500),
        at(23, "cs2", 1510),
        at(24, "the-finals", 1520),
        at(30, KOVAAKS, 4000),
        at(31, KOVAAKS, 4010),
    ];
    clips.extend((7..15).map(|id| at(id, VALORANT, 80 + i64::try_from(id).unwrap() * 7)));
    clips.extend((40..52).map(|id| at(id, "cs2", 5800 + i64::try_from(id).unwrap() * 9)));
    clips
}

fn badge(text: &str, tone: Tone) -> Badge {
    Badge { text: text.to_owned(), tone, ..Badge::default() }
}

fn group(key: &str, clips: impl IntoIterator<Item = u128>, heading: Heading) -> Group {
    let clips = clips.into_iter().map(Id).collect();
    Group { key: key.to_owned(), clips, heading, ..Group::default() }
}

/// "Ahri  Ranked · 31 min  Victory" and the build.
fn match_of(champion: &str, line: &str, is_won: bool) -> Heading {
    let chip = if is_won { badge("Victory", Tone::Good) } else { badge("Defeat", Tone::Bad) };
    let items = ["Luden's Echo", "Sorcerer's Shoes", "Shadowflame", "Rabadon's Deathcap"];
    Heading {
        title: champion.to_owned(),
        picture: Some(Picture::Asset(champion.to_owned())),
        line: line.to_owned(),
        chips: vec![chip],
        pictures: items
            .map(|item| NamedPicture {
                picture: Picture::Asset(item.to_owned()),
                name: item.to_owned(),
            })
            .into(),
        single_game_view: None,
        drawing: None,
    }
}

/// How the gold of a match went: over the line in the good tone, under it in the bad one.
fn gold(points: &[f32]) -> Drawing {
    let mut drawing =
        Drawing::new(96.0, 24.0).line(vec![[0.0, 12.0], [96.0, 12.0]], 1.0, Color::Line);
    let step = 96.0 / f32::from(u16::try_from(points.len() - 1).unwrap());
    let mut x = 0.0;
    for pair in points.windows(2) {
        let tone = if pair[0] + pair[1] > 0.0 { Tone::Good } else { Tone::Bad };
        let own = vec![[x, 12.0 - pair[0]], [x + step, 12.0 - pair[1]]];
        drawing = drawing.line(own, 1.5, tone);
        x += step;
    }
    drawing
}

/// The rounds of a match, won ones up and lost ones down.
fn rounds(won: &str) -> Drawing {
    let mut drawing = Drawing::new(96.0, 24.0);
    for (x, round) in (0_u16..).zip(won.chars()) {
        let (y, tone) = if round == '1' { (2.0, Tone::Good) } else { (13.0, Tone::Bad) };
        drawing.shapes.push(Shape::Rect {
            at: [f32::from(x) * 4.3, y],
            size: [3.0, 9.0],
            round: 1.0,
            fill: Some(tone.into()),
            line: None,
        });
    }
    drawing
}

fn league() -> Vec<Group> {
    let details =
        MenuEntry { label: "Copy build".to_owned(), action: Some(7), ..MenuEntry::default() };
    let mut first = group(
        "m1",
        [2, 3, 4],
        match_of("Ahri", "Ranked Solo \u{b7} 31 min \u{b7} 12 / 3 / 8", true),
    );
    first.menu = vec![details];
    first.heading.drawing = Some(gold(&[0.0, -2.0, -4.0, -1.0, 2.0, 3.0, 6.0, 5.0, 9.0, 11.0]));
    let mut second = match_of("Jinx", "ARAM \u{b7} 18 min", false);
    second.drawing = Some(gold(&[0.0, 2.0, 1.0, -3.0, -4.0, -8.0, -7.0, -10.0]));
    vec![
        first,
        group("m2", [5, 6], second),
        group("m3", [17], match_of("Lux", "Ranked Solo \u{b7} 27 min", true)),
        group("m4", [20, 21], match_of("Miss Fortune", "Ranked Flex \u{b7} 34 min", true)),
    ]
}

/// A host and what its add-ons put where.
type Added = (Host, Vec<(&'static str, Vec<Contribution>)>);

/// What the add-ons of [`host`] put where.
fn placed() -> Vec<(&'static str, Vec<Contribution>)> {
    let send = Contribution {
        needs_video: true,
        ..adds("send", Place::ClipMenu, "Send to Discord", None)
    };
    vec![
        (
            "league",
            vec![
                adds("wall", Place::Wall, "By match", Some(LEAGUE)),
                adds("cards", Place::Card, "", Some(LEAGUE)),
                Contribution {
                    does: Does::Asks,
                    ..adds("match", Place::ClipMenu, "Match", Some(LEAGUE))
                },
            ],
        ),
        ("valorant", vec![adds("wall", Place::Wall, "By match", Some(VALORANT))]),
        ("kovaaks", vec![adds("wall", Place::Wall, "By scenario", Some(KOVAAKS))]),
        (
            "discord",
            vec![
                Contribution { key: Some("Ctrl+D".to_owned()), ..send },
                adds("cards", Place::Card, "", None),
            ],
        ),
    ]
}

fn host() -> Added {
    let host = Host::default();
    let addons = placed();
    let library = |game: &str| About::Library(game.to_owned());
    host.show("league", "wall", library(LEAGUE), Content::Groups(league()));
    let jett = Heading {
        title: "Jett".to_owned(),
        picture: Some(Picture::Asset("Jett".to_owned())),
        line: "Ascent \u{b7} Competitive \u{b7} 13 : 9".to_owned(),
        chips: vec![badge("Victory", Tone::Good)],
        drawing: Some(rounds("1101001110010111010111")),
        ..Heading::default()
    };
    host.show(
        "valorant",
        "wall",
        library(VALORANT),
        Content::Groups(vec![group("v1", 7..15, jett)]),
    );
    let scenario = Heading {
        title: "1w6ts reload".to_owned(),
        line: "Best 1,042".to_owned(),
        ..Heading::default()
    };
    let scenario = group("1w6ts", [18, 19, 30, 31], scenario);
    host.show("kovaaks", "wall", library(KOVAAKS), Content::Groups(vec![scenario]));
    let entries = ["Open match page", "Copy match id"].map(|label| MenuEntry {
        label: label.to_owned(),
        action: Some(if label.starts_with("Open") { 1 } else { 2 }),
        ..MenuEntry::default()
    });
    host.show("league", "match", About::Clips(vec![Id(2)]), Content::Menu(entries.into()));
    host.cards(
        "league",
        "cards",
        vec![Card {
            clip: Id(3),
            title: "Double kill with Ahri".to_owned(),
            line: "Mid \u{b7} level 11 \u{b7} against Syndra".to_owned(),
            ..Card::default()
        }],
    );
    let sent = Badge {
        icon: Some(Icon("link_simple".into())),
        hint: "Sent to #clips".to_owned(),
        ..Badge::default()
    };
    let sending = Badge {
        progress: Some(0.6),
        hint: "Sending".to_owned(),
        icon: Some(Icon("arrow_up".into())),
        ..Badge::default()
    };
    let card = |clip: u128, badges: Vec<Badge>| Card { clip: Id(clip), badges, ..Card::default() };
    let own = vec![
        card(4, vec![sent.clone()]),
        card(8, vec![sending]),
        card(23, vec![sent, badge("2 replies", Tone::Accent)]),
    ];
    host.cards("discord", "cards", own);
    (host, addons)
}

/// A line that shows `count` clips on the wall, over the lines below it.
fn shows(label: &str, count: usize, below: Vec<Node>) -> Node {
    let kind = Kind::Item {
        label: label.to_owned(),
        icon: Some(Icon("stack".into())),
        trailing: count.to_string(),
        starts_closed: false,
    };
    let mut node = Node::from(kind);
    let (title, key) = (label.to_owned(), label.to_owned());
    node.look.shows = Some(Shows { title, key, ..Shows::default() });
    node.children = below;
    node
}

/// What the host is asked for the clips of a line.
fn line_of(key: &str) -> About {
    About::Shown(key.to_owned())
}

/// The clips of the line `key` as its add-on says them.
fn clips_of(key: &str, clips: &[u128]) -> Content {
    Content::Clips { key: key.to_owned(), clips: clips.iter().copied().map(Id).collect() }
}

/// The section "Collections" an add-on puts into the rail.
fn collections(aces: usize) -> Content {
    let mut list = Node::from(Kind::Column);
    list.look.gap = Some(Space::None);
    let below = vec![shows("Clutches", 2, Vec::new()), shows("Aces", aces, Vec::new())];
    list.children = vec![shows("Highlights", 5, below), shows("For the montage", 3, Vec::new())];
    list.tools = [("Find a collection", "magnifying_glass"), ("New collection", "plus")]
        .map(|(hint, icon)| {
            let mut tool = Node::from(Kind::Button {
                label: String::new(),
                icon: Some(Icon(icon.into())),
                weight: Weight::Quiet,
                is_busy: false,
            });
            tool.look.hint = hint.to_owned();
            tool
        })
        .into();
    Content::View(list)
}

/// A line of words as a view.
fn line(words: &str) -> Content {
    let kind = Kind::text(words, TextStyle::Body);
    Content::View(Node::from(kind))
}

/// The add-on `organise`, with the rail's section and the head over what it shows, and League's
/// head over its own wall.
fn with_rail((host, mut addons): Added) -> Added {
    let own = vec![
        adds("collections", Place::Rail, "Collections", None),
        adds("rules", Place::ShownHead, "", None),
    ];
    addons.push(("organise", own));
    addons.push(("records", vec![adds("record", Place::WallHead, "", Some(LEAGUE))]));
    host.show("organise", "collections", About::None, collections(2));
    host.show("organise", "collections", line_of("Aces"), clips_of("Aces", &[2, 7]));
    let rules = "Clips from any game with an ace, and 1 added by hand";
    host.show("organise", "rules", line_of("Aces"), line(rules));
    let record = "7 matches, 5 won, most kills with Ahri";
    host.show("records", "record", About::Game(LEAGUE.to_owned()), line(record));
    (host, addons)
}

fn stat(value: &str, label: &str) -> Node {
    Node::from(Kind::Stat { value: value.to_owned(), label: label.to_owned() })
}

/// VALORANT's match in one line under a heading of its own, as its wall alone shows it.
fn with_own((host, addons): Added) -> Added {
    let mut row = Node::from(Kind::Row);
    row.look.gap = Some(Space::Large);
    row.children =
        vec![stat("13 : 9", "Ascent"), stat("24 / 14 / 6", "Jett"), stat("31 %", "Headshots")];
    let heading = Heading {
        title: "Jett".to_owned(),
        single_game_view: Some(row.into()),
        ..Heading::default()
    };
    let own = Group { in_one_line: true, ..group("v1", 7..15, heading) };
    host.show("valorant", "wall", About::Library(VALORANT.to_owned()), Content::Groups(vec![own]));
    (host, addons)
}

/// Pictures of two colours each, so tiles are told apart; with `BSP_STILLS` the drawn scenes that lie
/// in that folder as `<game>-<number>.jpg` (`tools/sample-clips`), for shots of a real-looking wall.
fn colours() -> PictureSource {
    let stills = std::env::var_os("BSP_STILLS").map(PathBuf::from);
    Arc::new(move |video, _, width| {
        fs::metadata(video).map_err(|_| Unplayable::Missing)?;
        let name = video.file_name().unwrap().to_string_lossy().into_owned();
        let seed = name.bytes().fold(3, |sum: u32, byte| sum.wrapping_mul(33) ^ u32::from(byte));
        if let Some(stills) = &stills {
            let id = name.trim_end_matches(".mp4").rsplit(' ').next().unwrap();
            let game = clips().into_iter().find(|clip| clip.id.to_string() == id);
            let game = game.map_or("cs2", |clip| clip.game);
            let still = stills.join(format!("{game}-{}.jpg", seed % 6));
            let still = picture::decode(&fs::read(still).unwrap(), width).unwrap();
            return Ok(RgbaImage {
                width: still.width,
                height: still.height,
                pixels: still.pixels,
            });
        }
        let size = [usize::try_from(width).unwrap(), usize::try_from(width * 9 / 16).unwrap()];
        let pixels = slope(size, seed).pixels().iter().flat_map(egui::Color32::to_array).collect();
        Ok(RgbaImage { width, height: width * 9 / 16, pixels })
    })
}

/// The page over [`clips`] with the add-ons of [`host`].
fn stage(theme: Theme, size: Vec2) -> (Harness<'static, App>, Host, Scratch) {
    stage_with(Filter::default(), theme, size)
}

fn stage_with(filter: Filter, theme: Theme, size: Vec2) -> (Harness<'static, App>, Host, Scratch) {
    stage_of(host(), filter, theme, size)
}

fn stage_of(
    added: Added,
    filter: Filter,
    theme: Theme,
    size: Vec2,
) -> (Harness<'static, App>, Host, Scratch) {
    stage_over(|_| {}, added, (filter, theme, size))
}

/// [`stage_of`] over [`clips`] after a `change`.
fn stage_over(
    change: impl FnOnce(&mut Vec<Clip>),
    (host, addons): Added,
    (filter, theme, size): (Filter, Theme, Vec2),
) -> (Harness<'static, App>, Host, Scratch) {
    let scratch = Scratch::new("added");
    let mut clips = clips();
    change(&mut clips);
    for clip in clips {
        clip.write(&scratch.paths());
    }
    let app = App::filtered(&scratch, HeldWrites::open(), colours(), filter);
    let app = app.with_added(&host, host.places(&addons));
    let mut harness = support::harness_in(app, size, theme);
    settle(&mut harness);
    (harness, host, scratch)
}

fn order(harness: &Harness<'_, App>) -> Vec<u128> {
    cards(harness).iter().map(|(clip, _)| clip.as_u128()).collect()
}

fn headings(harness: &Harness<'_, App>) -> Vec<String> {
    let nodes = harness.get_all_by_role(Role::Heading);
    nodes.filter_map(|node| node.accesskit_node().label()).collect()
}

/// The filter with `game` picked.
fn only(game: &str) -> Filter {
    let mut filter = Filter::default();
    filter.pick(Pick::Game(GameId::new(game)));
    filter
}

#[test]
fn groups_of_several_games_stand_in_one_stream_under_one_kind_of_line() {
    let (harness, _host, _scratch) = stage(Theme::Dark, vec2(1440.0, 3000.0));
    let shown = order(&harness);
    assert_eq!(shown[..6], [1, 2, 3, 4, 5, 6]);
    assert_eq!(shown[6..14], [7, 8, 9, 10, 11, 12, 13, 14], "the match in the add-on's order");
    let said = headings(&harness);
    assert_eq!(said[0], "Today, 21 clips");
    assert!(said[1].starts_with("Ahri, Ranked Solo"), "{said:?}");
    assert!(said[1].contains("Victory") && said[1].ends_with("3 clips"));
    assert!(!said.iter().any(|said| said.starts_with("Lux")), "one clip has no heading: {said:?}");
    let card = harness.get_by_label_contains("Round 17,").accesskit_node().label().unwrap();
    assert!(card.contains("Lux, Ranked Solo"), "its card says it: {card}");
    let midnight = said.iter().find(|said| said.starts_with("Miss Fortune")).unwrap();
    assert!(midnight.contains("Thu to Fri"), "{midnight}");
    let sittings = said.iter().filter(|said| said.starts_with("1w6ts reload")).count();
    assert_eq!(sittings, 2, "a scenario stands in each of its evenings");
}

#[test]
fn a_picked_game_stands_as_its_add_on_says_until_the_user_wants_days() {
    let (mut harness, _host, _scratch) = stage_with(only(LEAGUE), Theme::Dark, BOARD);
    assert_eq!(order(&harness), [2, 3, 4, 5, 6, 17, 20, 21], "its matches in its order");
    assert!(headings(&harness)[0].starts_with("Ahri"), "and no day over them");
    harness.get_by_label("By day").click();
    settle(&mut harness);
    assert_eq!(headings(&harness)[0], "Today, 7 clips");
    let kept = harness.state().library.grouping().clone();
    assert_eq!(kept, Choices([(LEAGUE.to_owned(), String::new())].into()), "the app keeps it");
}

#[test]
fn a_tool_that_works_with_the_filter_stands_in_it_and_rests_without_one() {
    let with_tool = || {
        let (host, mut addons) = host();
        let save = adds("save", Place::WallTool, "Save as collection", None);
        let save = Contribution { needs_filter: true, ..save };
        addons.push(("organise", vec![save]));
        (host, addons)
    };
    let searched = Filter { search: "round".to_owned(), ..Filter::default() };
    let (mut harness, host, _scratch) = stage_of(with_tool(), searched, Theme::Dark, BOARD);
    assert!(harness.query_by_label("Save as collection").is_none(), "it stands in the filter");
    harness.get_by_role_and_label(Role::Button, "Filter").click();
    settle(&mut harness);
    let rests = harness.get_by_label("Save as collection");
    assert!(rests.accesskit_node().is_disabled(), "a search is no filter");
    rests.click();
    settle(&mut harness);
    assert_eq!(host.take_done(), []);

    // The add-on's list beside the wall has no menu: it takes no new line now.
    let closed = with_rail(with_tool());
    let (mut harness, _host, _scratch) = stage_of(closed, only(LEAGUE), Theme::Dark, BOARD);
    harness.get_by_role_and_label(Role::Button, "Filter").click();
    settle(&mut harness);
    assert!(harness.get_by_label("Save as collection").accesskit_node().is_disabled());

    let filter = Filter { place: Some(Where::ThisPcOnly), ..only(LEAGUE) };
    let (mut harness, host, _scratch) = stage_of(with_tool(), filter, Theme::Dark, BOARD);
    let clips = order(&harness).into_iter().map(Id).collect();
    harness.get_by_role_and_label(Role::Button, "Filter").click();
    settle(&mut harness);
    harness.get_by_label("Save as collection").click();
    settle(&mut harness);
    let filter = WallFilter {
        game: Some(LEAGUE.to_owned()),
        kept: Some(Kept { is_here: true, has_copy: false }),
        ..WallFilter::default()
    };
    let wall = host.wall().expect("the host knows the wall");
    assert_eq!((wall.clips, wall.filter), (clips, filter));
    let about = About::Wall;
    assert_eq!(host.take_done(), [Done::Ran { contribution: "save".to_owned(), about }]);
}

/// "3K" in a game without one: the wall shows nothing, and the rule is still three kills or more.
#[test]
fn a_streak_no_shown_clip_has_is_handed_over_as_what_it_counts() {
    let (host, mut addons) = host();
    let save = adds("save", Place::WallTool, "Save as collection", None);
    addons.push(("organise", vec![Contribution { needs_filter: true, ..save }]));
    let triple = Moment { kind: "multi_kill".to_owned(), value: Some(3) };
    let mut filter = only(LEAGUE);
    filter.pick(Pick::Moment(triple));
    let has_one = |clips: &mut Vec<Clip>| clips[0] = clips[0].clone().valued("multi_kill", 3);
    let (mut harness, host, _scratch) =
        stage_over(has_one, (host, addons), (filter, Theme::Dark, BOARD));
    assert_eq!(order(&harness), [0; 0]);
    harness.get_by_role_and_label(Role::Button, "Filter").click();
    settle(&mut harness);
    harness.get_by_label("Save as collection").click();
    settle(&mut harness);
    let moment = Some(MomentFilter { kind: "kill".to_owned(), at_least: 3 });
    let filter = WallFilter { game: Some(LEAGUE.to_owned()), moment, ..WallFilter::default() };
    let wall = host.wall().expect("the host knows the wall");
    assert_eq!((wall.clips, wall.filter), (Vec::new(), filter));
    let about = About::Wall;
    assert_eq!(host.take_done(), [Done::Ran { contribution: "save".to_owned(), about }]);
}

#[test]
fn nothing_moves_under_the_hand_and_a_filter_leaves_no_empty_group() {
    let (mut harness, host, _scratch) = stage(Theme::Dark, BOARD);
    let before = cards(&harness);
    harness.hover_at(card_rect(&harness, 5).center());
    harness.step();
    let mut other = league();
    other[1].clips = vec![Id(4), Id(5), Id(6)];
    other[0].clips = vec![Id(2), Id(3)];
    let about = About::Library(LEAGUE.to_owned());
    host.show("league", "wall", about, Content::Groups(other));
    harness.step();
    harness.step();
    let placed = |cards: &[_]| cards.iter().map(|&(clip, rect)| (clip, rect)).collect::<Vec<_>>();
    assert_eq!(placed(&cards(&harness)), placed(&before), "the pointer is on a clip");
    harness.hover_at(pos2(4.0, 890.0));
    settle(&mut harness);
    let said = headings(&harness);
    assert!(said[1].ends_with("2 clips"), "it moves once the pointer is off: {said:?}");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::F);
    harness.run();
    harness.event(egui::Event::Text("Round 5".to_owned()));
    settle(&mut harness);
    let said = headings(&harness);
    assert!(!said.iter().any(|said| said.starts_with("Jinx")), "{said:?}");
}

#[test]
fn the_tile_in_view_keeps_its_place_when_groups_come_above_it() {
    let (mut harness, host, _scratch) = stage(Theme::Dark, SMALLEST);
    harness.hover_at(pos2(4.0, 300.0));
    wheel(&mut harness, MouseWheelUnit::Point, 700.0);
    let first = cards(&harness)[0];
    let about = About::Library(LEAGUE.to_owned());
    host.show("league", "wall", about, Content::Groups(Vec::new()));
    settle(&mut harness);
    let now = card_rect(&harness, first.0.as_u128());
    assert!((now.top() - first.1.top()).abs() < 1.0, "{first:?} went to {now:?}");
}

#[test]
fn a_groups_own_menu_acts_and_an_add_on_that_is_off_leaves_the_plain_wall() {
    let (mut harness, host, _scratch) = stage(Theme::Dark, BOARD);
    harness.get_by_label_contains("Ahri, Ranked").click_secondary();
    harness.run();
    harness.get_by_role_and_label(Role::MenuItem, "Copy build").click();
    harness.run();
    let about = About::Library(LEAGUE.to_owned());
    let contribution = "wall".to_owned();
    let acted = Done::Acted { contribution, about, action: 7, value: Value::None };
    assert_eq!(host.take_done(), [acted]);
    host.set(&[]);
    harness.remove_cursor();
    harness.step();
    settle(&mut harness);
    let said = headings(&harness);
    assert!(said.iter().all(|said| said.contains("day")), "days alone: {said:?}");
    let mut sorted = clips();
    sorted.sort_by_key(|clip| clip.minutes_ago);
    let by_time: Vec<u128> = sorted.iter().map(|clip| clip.id).collect();
    let mut shown = order(&harness);
    shown.sort_by_key(|id| by_time.iter().position(|known| known == id));
    assert_eq!(shown[..], by_time[..shown.len()], "and nothing left out");
}

#[test]
fn a_line_of_the_rail_shows_its_clips_and_follows_its_add_on() {
    let added = with_rail(host());
    let (mut harness, host, _scratch) = stage_of(added, Filter::default(), Theme::Dark, BOARD);
    assert!(harness.query_by_label("Collections").is_some());
    assert!(!host.is_asked("collections", &line_of("Aces")), "nobody came to it");
    harness.get_by_label_contains("Aces").click();
    // The click, the frame that hears it, and the one after it with the answer.
    harness.step();
    harness.step();
    harness.step();
    assert_eq!(order(&harness), [2, 7]);
    let head = harness.query_by_label_contains("Clips from any game with an ace");
    assert!(head.is_some(), "the add-on's head came with them");
    assert_eq!(host.take_done(), [], "a click on a line does nothing in the add-on");
    // A clip joins the collection, then the collection is deleted.
    host.show("organise", "collections", line_of("Aces"), clips_of("Aces", &[2, 7, 15]));
    host.show("organise", "collections", About::None, collections(3));
    harness.step();
    settle(&mut harness);
    assert_eq!(order(&harness), [2, 7, 15]);
    host.show("organise", "collections", About::None, line("Nothing yet"));
    harness.step();
    settle(&mut harness);
    assert!(order(&harness).len() > 10, "all clips again: {:?}", order(&harness));
    host.set(&[]);
    harness.step();
    settle(&mut harness);
    assert!(harness.query_by_label("All clips").is_none(), "no rail without add-ons");
}

#[test]
fn the_wall_stands_until_the_clips_of_a_line_are_there() {
    let (mut harness, host, _scratch) =
        stage_of(with_rail(host()), Filter::default(), Theme::Dark, BOARD);
    let picks = |harness: &mut Harness<'_, App>, line: &str| {
        harness.get_by_label_contains(line).click();
        settle(harness);
    };
    let montage = || clips_of("For the montage", &[5, 9]);
    let all = order(&harness);
    let is_lit = |harness: &Harness<'_, App>, line: &str| {
        harness.get_by_label_contains(line).accesskit_node().is_selected() == Some(true)
    };
    picks(&mut harness, "For the montage");
    assert!(host.is_asked("collections", &line_of("For the montage")));
    assert_eq!(order(&harness), all, "its add-on takes a while");
    assert!(is_lit(&harness, "For the montage") && !is_lit(&harness, "All clips"));
    picks(&mut harness, "All clips");
    host.show("organise", "collections", line_of("For the montage"), montage());
    settle(&mut harness);
    assert_eq!(order(&harness), all, "the user went back meanwhile");
    picks(&mut harness, "Aces");
    assert_eq!(order(&harness), [2, 7]);
    picks(&mut harness, "Clutches");
    assert_eq!(order(&harness), [2, 7], "from line to line too");
    picks(&mut harness, "For the montage");
    assert_eq!(order(&harness), [5, 9]);
}

#[test]
fn the_wall_starts_with_the_line_it_was_left_on_and_never_with_all_clips() {
    let mut filter = Filter::default();
    filter.pick(Pick::Own(Own::new("organise", "Clutches")));
    let added = with_rail(host());
    let (mut harness, host, _scratch) = stage_of(added, filter, Theme::Dark, BOARD);
    assert_eq!(order(&harness), [], "nobody said yet what it shows");
    host.show("organise", "collections", line_of("Clutches"), clips_of("Clutches", &[15, 40]));
    settle(&mut harness);
    assert_eq!(order(&harness), [15, 40]);
}

#[test]
fn a_line_picked_while_the_wall_waits_at_the_start_takes_the_place_of_the_kept_one() {
    let mut filter = Filter::default();
    filter.pick(Pick::Own(Own::new("organise", "Clutches")));
    let (mut harness, ..) = stage_of(with_rail(host()), filter, Theme::Dark, BOARD);
    harness.get_by_label_contains("Aces").click();
    settle(&mut harness);
    assert_eq!(order(&harness), [2, 7]);
}

#[test]
fn the_grouped_wall_holds_at_every_window_of_the_audit() {
    let added = with_rail(host());
    let (mut harness, _host, _scratch) = stage_of(added, only(LEAGUE), Theme::Dark, BOARD);
    let findings = clip_audit::audit(&mut harness, "the rail and a head", &clip_audit::WINDOWS);
    assert_eq!(findings, Vec::<String>::new());
    let (mut harness, _host, _scratch) = stage(Theme::Dark, BOARD);
    let findings = clip_audit::audit(&mut harness, "grouped wall", &clip_audit::WINDOWS);
    assert_eq!(findings, Vec::<String>::new());
}

type Scene = fn(&mut Harness<'static, App>);

/// Scrolls until all of the card of clip 17 is in view, a group's only one.
fn to_single(harness: &mut Harness<'static, App>) {
    harness.hover_at(pos2(6.0, 400.0));
    let height = harness.ctx.content_rect().height();
    let is_seen = |harness: &Harness<'_, App>| {
        cards(harness).iter().any(|(clip, rect)| clip.as_u128() == 17 && rect.bottom() < height)
    };
    while !is_seen(harness) {
        wheel(harness, MouseWheelUnit::Line, 1.0);
    }
}

const SCENES: [(&str, Option<&str>, Scene); 13] = [
    ("1-mixed", None, |_| {}),
    ("2-lit", None, |harness| {
        harness.hover_at(card_rect(harness, 3).center());
        harness.step();
        harness.step();
    }),
    ("3-league", Some(LEAGUE), |_| {}),
    ("7-valorant", Some(VALORANT), |_| {}),
    ("8-rail", None, |_| {}),
    ("9-rail-aces", None, |harness| {
        harness.get_by_label_contains("Aces").click();
        settle(harness);
        harness.remove_cursor();
        settle(harness);
    }),
    ("9-rail-league", Some(LEAGUE), |_| {}),
    ("4-menu", None, |harness| {
        harness.get_by_label_contains("Round 2,").click_secondary();
        harness.run();
        harness.run();
    }),
    ("5-scrolled", None, |harness| {
        harness.hover_at(pos2(4.0, 300.0));
        wheel(harness, MouseWheelUnit::Point, 420.0);
    }),
    ("10-own", Some(VALORANT), |_| {}),
    ("11-single", None, to_single),
    ("12-single-lit", None, |harness| {
        to_single(harness);
        harness.hover_at(card_rect(harness, 17).center());
        harness.step();
        harness.step();
    }),
    ("6-heading", None, |harness| {
        harness.hover_at(harness.get_by_label_contains("Ahri, Ranked").rect().center());
        harness.step();
        harness.step();
    }),
];

/// Draws every scene in `theme` in a window of `size`.
fn draw((theme, look): (Theme, &str), (size, window): (Vec2, &str)) {
    assert!(std::env::var_os(shots::VAR).is_some(), "set {} to a folder for the shots", shots::VAR);
    // `BSP_SCENES`: the scenes to draw, by a part of their names; all without it.
    let wanted = std::env::var("BSP_SCENES").unwrap_or_default();
    let is_wanted = |scene: &str| wanted.split(',').any(|part| scene.contains(part));
    for (scene, game, set_up) in SCENES.into_iter().filter(|(scene, ..)| is_wanted(scene)) {
        let added = match scene {
            _ if scene.contains("rail") => with_rail(host()),
            _ if scene.contains("own") => with_own(host()),
            _ => host(),
        };
        let (mut harness, _host, _scratch) =
            stage_of(added, game.map_or_default(only), theme, size);
        set_up(&mut harness);
        shots::save(&harness, &format!("wall-{scene}-{look}-{window}")).unwrap();
    }
}

#[test]
#[ignore = "shots: only writes its shots with BSP_SHOTS set; run with --ignored"]
fn the_wall_with_add_ons_in_the_dark() {
    draw((Theme::Dark, "dark"), (BOARD, "1440"));
}

#[test]
#[ignore = "shots: only writes its shots with BSP_SHOTS set; run with --ignored"]
fn the_wall_with_add_ons_in_the_light() {
    draw((Theme::Light, "light"), (BOARD, "1440"));
}

#[test]
#[ignore = "shots: only writes its shots with BSP_SHOTS set; run with --ignored"]
fn the_smallest_wall_with_add_ons_in_the_dark() {
    draw((Theme::Dark, "dark"), (SMALLEST, "960"));
}

#[test]
#[ignore = "shots: only writes its shots with BSP_SHOTS set; run with --ignored"]
fn the_smallest_wall_with_add_ons_in_the_light() {
    draw((Theme::Light, "light"), (SMALLEST, "960"));
}

#[test]
fn the_drawing_of_a_heading_stands_where_its_row_has_the_room() {
    let (host, addons) = host();
    let mark = |name: &str| Picture::Asset(name.to_owned());
    let drawn = |name: &str| {
        let (picture, size) = (mark(name), [96.0, 24.0]);
        let shape = Shape::Picture { at: [0.0, 0.0], size, picture, round: 0.0 };
        Some(Drawing::new(96.0, 24.0).shape(shape))
    };
    let mut groups = league();
    groups[0].heading.drawing = drawn("beside its words");
    groups[1].heading.drawing = drawn("no room");
    groups[1].heading.line = "Ranked Flex with four friends ".repeat(6);
    groups[2].heading.drawing = drawn("one clip");
    host.show("league", "wall", About::Library(LEAGUE.to_owned()), Content::Groups(groups));
    let (harness, ..) = stage_of((host, addons), Filter::default(), Theme::Dark, BOARD);
    let painted = &harness.state().added.as_ref().unwrap().2;
    assert!(painted.has(&mark("beside its words")));
    assert!(!painted.has(&mark("no room")), "the words go first");
    assert!(!painted.has(&mark("one clip")), "which has no heading");
}

#[test]
fn a_group_in_one_line_says_that_more_clips_follow_and_slides_to_them() {
    let (mut harness, ..) = stage_of(with_own(host()), only(VALORANT), Theme::Dark, BOARD);
    // Six whole tiles fill the line: no cut one hints at the two that follow.
    let is_seen = |harness: &Harness<'_, App>, clip: u128| {
        let window = Rect::from_min_size(Pos2::ZERO, BOARD);
        cards(harness)
            .iter()
            .any(|(own, rect)| own.as_u128() == clip && window.contains_rect(*rect))
    };
    let ends = |harness: &Harness<'_, App>| (is_seen(harness, 7), is_seen(harness, 14));
    let first = ends(&harness);
    assert_ne!(first.0, first.1, "one end of the line is in view");
    assert!(harness.query_by_label("Earlier clips").is_none());
    harness.get_by_label("More clips").click();
    settle(&mut harness);
    assert_eq!(ends(&harness), (first.1, first.0), "the other end");
    assert!(harness.query_by_label("More clips").is_none());
    harness.get_by_label("Earlier clips").click();
    settle(&mut harness);
    assert_eq!(ends(&harness), first);
}

#[test]
fn ctrl_b_closes_and_opens_the_rail_only_while_an_add_on_has_a_place_in_it() {
    let press = |harness: &mut Harness<'_, App>| {
        harness.key_press_modifiers(Modifiers::COMMAND, Key::B);
        settle(harness);
    };
    let (mut harness, ..) = stage_of(with_rail(host()), Filter::default(), Theme::Dark, BOARD);
    let beside = card_rect(&harness, 1).left();
    press(&mut harness);
    assert!(harness.query_by_label("Collections").is_none());
    assert!(!harness.state().library.is_rail_open(), "what the app keeps for the next start");
    assert!(card_rect(&harness, 1).left() < beside, "the wall takes the room");
    press(&mut harness);
    assert!(harness.query_by_label("Collections").is_some());
    let (mut plain, ..) = stage(Theme::Dark, BOARD);
    press(&mut plain);
    assert!(plain.state().library.is_rail_open(), "nothing to close");
}

#[test]
fn the_rail_takes_the_width_the_user_drags_and_the_wall_the_rest() {
    let (mut harness, ..) = stage_of(with_rail(host()), Filter::default(), Theme::Dark, BOARD);
    let line = |harness: &Harness<'_, App>| {
        harness.get_by_role_and_label(Role::Splitter, "Width of the sidebar").rect().center()
    };
    let (from, beside) = (line(&harness), card_rect(&harness, 1).left());
    for by in [100.0, 40.0] {
        let (from, to) = (line(&harness), from + vec2(by, 0.0));
        harness.hover_at(from);
        harness.drag_at(from);
        harness.step();
        harness.hover_at(to);
        harness.step();
        harness.drop_at(to);
        settle(&mut harness);
        assert!((line(&harness).x - to.x).abs() < 0.5, "under the pointer");
        assert!((card_rect(&harness, 1).left() - beside - by).abs() < 1.0, "beside it");
    }
    let hide = harness.get_by_label("Hide the sidebar (Ctrl+B)").rect();
    assert!(hide.right() < line(&harness).x, "its head follows");
}

#[test]
fn headings_of_their_own_may_show_the_same_pictures_and_words() {
    let (host, addons) = host();
    let heading = || {
        let item = || {
            let mut item = Node::from(Kind::Picture(Picture::Asset("Luden's Echo".to_owned())));
            (item.look.width, item.look.height) = (Some(24.0), Some(24.0));
            item
        };
        let mut row = Node::from(Kind::Row);
        row.children = vec![item(), item(), stat("12 / 3 / 9", "Ahri")];
        Heading { single_game_view: Some(row.into()), ..Heading::default() }
    };
    let own = vec![group("m1", [2, 3, 4], heading()), group("m2", [5, 6], heading())];
    host.show("league", "wall", About::Library(LEAGUE.to_owned()), Content::Groups(own));
    // `settle` looks for ids used twice.
    let (harness, ..) = stage_of((host, addons), only(LEAGUE), Theme::Dark, BOARD);
    assert_eq!(harness.query_all_by_label_contains("12 / 3 / 9").count(), 2);
}

#[test]
fn a_single_clip_says_its_groups_result_as_a_word_or_as_its_dot() {
    // On the card of clip 17: whether the word stands there, and the dot.
    let result = |harness: &Harness<'_, App>| {
        let card = card_rect(harness, 17);
        let (mut has_word, mut has_dot) = (false, false);
        for clipped in &harness.output().shapes {
            match &clipped.shape {
                egui::Shape::Text(text) if card.contains(text.pos) => {
                    has_word |= text.galley.text() == "Victory";
                }
                egui::Shape::Circle(dot) if card.contains(dot.center) => {
                    has_dot |= dot.fill == ui_theme::theme::DARK.success;
                }
                _ => {}
            }
        }
        (has_word, has_dot)
    };
    for (line, has_word) in [("ARAM", true), ("Ranked Solo with four friends", false)] {
        let (host, addons) = host();
        let mut groups = league();
        groups[2].heading.line = line.to_owned();
        host.show("league", "wall", About::Library(LEAGUE.to_owned()), Content::Groups(groups));
        let (mut harness, ..) = stage_of((host, addons), Filter::default(), Theme::Dark, BOARD);
        assert_eq!(result(&harness), (has_word, true), "{line}");
        harness.hover_at(card_rect(&harness, 17).center());
        harness.step();
        harness.step();
        assert_eq!(result(&harness), (true, true), "under the pointer the word says it: {line}");
    }
}

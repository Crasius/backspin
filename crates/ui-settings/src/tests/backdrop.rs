//! Walkthroughs of the overlay page's backdrop on a synthetic library of two games' clips whose
//! frames are drawn here ([`frames`]), never a recording: on a game's page the Background stage
//! names its sources with "Newest clip" as the default; "A frame of a clip" opens the clip list
//! over the picture with that game's clips, its chip off lists all; a picked clip becomes the
//! backdrop at once and its strip shows, a click on its middle and a step right move the frame
//! without a Done, and leaving and reopening the page shows the same clip and frame; "Sample scene"
//! puts the drawn scene there and "Newest clip" brings the default back. The clip list closes on
//! Escape and on a press beside it and changes nothing; a game without clips says so and offers
//! every clip. Undo takes back a background and a move. The shots are saved with `BSP_SHOTS` set;
//! the page idles once every frame is in.

use std::path::PathBuf;
use std::sync::Arc;

use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::settings::{Settings, Theme};
use bsp_model::time::{TimeSpan, WallTime};
use bsp_store::library::picture::{Moment, Picture};
use egui::accesskit::{Role, Toggled};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_overlay::canvas::Stage;
use ui_theme::test_support::{repaint_sources, shots};

use super::Settle as _;
use super::own::{cs2, open_tab, settings as with_cs2};
use super::{Scratch, State, harness, press, saved, settle, writes_end};
use crate::Frames;
use crate::logic::backdrop::{self, FRAME, LibraryClip, NEWEST, SCENE, Shown};
use crate::ui::bind::backdrop::{picker, strip};
use crate::ui::bind::overlay::{EDIT, OVERLAY_FOR, PICTURE};

const AREA: Vec2 = vec2(1440.0, 900.0);
const CS2: &str = "Counter-Strike 2";
const FINALS: &str = "THE FINALS";
const BACK: &str = "Back to Counter-Strike 2";
const KEYBOARD: &str = "Keyboard overlay. The arrows move it, Shift and the arrows size it.";

/// The synthetic decoder: a 16:9 picture of a dusk sky over a floor with a bright bar, whose
/// hue moves with the frame's time, so two times give two pictures (module doc).
pub(crate) fn frames() -> Frames {
    Arc::new(|_video: &std::path::Path, moment: Moment, width: u32| {
        let width = width.min(640);
        let height = width * 9 / 16;
        let shift = u8::try_from(moment.at.as_millis().rem_euclid(30_000) * 200 / 30_000).ok()?;
        let mut pixels = Vec::with_capacity(usize::try_from(width * height * 4).ok()?);
        for y in 0..height {
            for x in 0..width {
                let sky = y < height * 11 / 20;
                let bar = y.abs_diff(height * 9 / 10) < height / 60 && x < width / 3;
                let fade = u8::try_from(y * 120 / height).unwrap_or(0);
                let pixel = match (bar, sky) {
                    (true, _) => [235, 235, 235, 255],
                    (false, true) => [40 + fade, 50 + shift / 2, 90 + fade, 255],
                    (false, false) => [70 - fade / 2, 60, 50 + shift / 4, 255],
                };
                pixels.extend_from_slice(&pixel);
            }
        }
        Some(Picture { width, height, pixels })
    })
}

/// A clip of `game` named `title`, made `made` seconds into 2026-11-07, 30 s long, on this PC.
fn clip(id: u128, (game, name): (&str, &str), title: &str, made: i64) -> LibraryClip {
    LibraryClip {
        id: ClipId::from_u128(id),
        game: GameId::new(game),
        game_name: name.to_owned(),
        title: title.to_owned(),
        created: WallTime::from_unix_millis(1_794_009_600_000 + made * 1_000),
        duration: TimeSpan::from_secs(30),
        video: PathBuf::from(format!("synthetic-{id}.mp4")),
        is_here: true,
    }
}

/// Two games' clips: two of CS2, one of THE FINALS.
fn library() -> Vec<LibraryClip> {
    vec![
        clip(1, ("cs2", CS2), "Ace on Mirage", 600),
        clip(2, ("the-finals", FINALS), "Cashout steal", 3_600),
        clip(3, ("cs2", CS2), "Clutch on Nuke", 7_200),
    ]
}

/// The cards the list shows, by their titles, in its order.
fn cards(harness: &Harness<'_, State>) -> Vec<String> {
    let titles = ["Ace on Mirage", "Cashout steal", "Clutch on Nuke"];
    harness
        .query_all_by_role(Role::Button)
        .filter_map(|node| node.accesskit_node().label())
        .filter_map(|label| {
            titles.iter().find(|title| label.starts_with(&format!("{title}, "))).copied()
        })
        .map(str::to_owned)
        .collect()
}

/// Clicks the card of `title`.
fn pick(harness: &mut Harness<'_, State>, title: &str) {
    let card = harness
        .query_all_by_role(Role::Button)
        .find(|node| {
            node.accesskit_node()
                .label()
                .is_some_and(|label| label.starts_with(&format!("{title}, ")))
        })
        .unwrap_or_else(|| panic!("a card for {title}"));
    card.click();
    harness.run_settled();
}

/// Waits for every decode a frame started and takes them in.
fn decoded(harness: &mut Harness<'_, State>) {
    for _ in 0..8 {
        assert!(writes_end(harness), "a decode still runs after 10 s");
        harness.run_settled();
        if !harness.state().page().is_loading() {
            return;
        }
    }
    panic!("the pictures still load");
}

fn open_editor(harness: &mut Harness<'_, State>) {
    press(harness, Role::Button, EDIT);
    harness.run_settled();
    assert!(harness.query_by_role_and_label(Role::Image, PICTURE).is_some(), "the page");
}

/// Opens the Background stage by its tab.
fn background(harness: &mut Harness<'_, State>) {
    harness.get_by_role_and_label(Role::RadioButton, "Background").click();
    harness.run_settled();
    assert_eq!(harness.state().page().view.overlay.stage(), Stage::Background);
}

/// Clicks the source named `name`.
fn source(harness: &mut Harness<'_, State>, name: &str) {
    harness.get_by_role_and_label(Role::RadioButton, name).click();
    harness.run_settled();
}

/// Whether the source named `name` is the one on.
fn is_on(harness: &Harness<'_, State>, name: &str) -> bool {
    let node = harness.get_by_role_and_label(Role::RadioButton, name);
    node.accesskit_node().toggled() == Some(Toggled::True)
}

fn is_list_open(harness: &Harness<'_, State>) -> bool {
    let open = harness.state().page().view.overlay.is_list_open();
    let heading = harness.query_by_role_and_label(Role::Heading, picker::TITLE).is_some();
    assert_eq!(open, heading, "the list shows while it is open");
    open
}

/// What the picture of `game`'s scope shows now, and the frame the loader holds.
fn shown(
    harness: &Harness<'_, State>,
    game: Option<&GameId>,
) -> (Shown, Option<(ClipId, TimeSpan)>) {
    let loader = &harness.state().page().backdrop;
    let shown = backdrop::resolve(&loader.clips, game, loader.chosen.get(game));
    (shown, loader.frame_shown())
}

/// The frame of the scope `game` keeps, if a clip's.
fn kept(harness: &Harness<'_, State>, game: Option<&GameId>) -> Option<(ClipId, TimeSpan)> {
    let chosen = harness.state().page().backdrops().get(game)?;
    Some((chosen.clip?, chosen.at))
}

/// Shots of both palettes.
fn shot(harness: &mut Harness<'_, State>, name: &str) {
    harness.run_settled();
    let saved = shots::save(harness, &format!("{name}-dark"));
    assert!(saved.is_ok(), "{name}: {saved:?}");
    ui_theme::theme::activate(&harness.ctx, Theme::Light);
    harness.run_settled();
    let saved = shots::save(harness, &format!("{name}-light"));
    assert!(saved.is_ok(), "{name}: {saved:?}");
    ui_theme::theme::activate(&harness.ctx, Theme::Dark);
    harness.run_settled();
}

/// The page on CS2's page in a window of `size`, with the library.
fn on_cs2(scratch: &Scratch, size: Vec2) -> Harness<'static, State> {
    let mut harness = harness(scratch, with_cs2(), size);
    harness.run_settled();
    harness.state_mut().page_mut().set_clips(library());
    open_tab(&mut harness, CS2, "Recording");
    open_editor(&mut harness);
    harness
}

/// The acceptance walk of the backdrop in a window of `size` (`tag` names its shots; module doc):
/// the frame is kept without a Done and survives leaving the page, and the default comes back.
/// Shots 0 to 4.
fn walk(size: Vec2, tag: &str) {
    let scratch = Scratch::new(&format!("overlay-backdrop-{tag}"));
    let mut harness = on_cs2(&scratch, size);
    assert_eq!(shown(&harness, Some(&cs2())).0, Shown::Newest, "a game's page: its newest still");
    shot(&mut harness, &format!("a-f0-layout-{tag}"));
    press(&mut harness, Role::ComboBox, OVERLAY_FOR);
    harness.run_settled();
    shot(&mut harness, &format!("a-f1-scope-{tag}"));
    harness.key_press(Key::Escape);
    harness.run_settled();
    assert!(harness.query_by_role_and_label(Role::Image, PICTURE).is_some(), "the list closed");
    harness.get_by_role_and_label(Role::RadioButton, "Keys").click();
    harness.run_settled();
    shot(&mut harness, &format!("a-f2-keys-{tag}"));

    // The sources: the default is the newest clip and is on.
    background(&mut harness);
    assert!(is_on(&harness, NEWEST), "the default is on");

    // "A frame of a clip" opens the list with the game's clips, newest first.
    source(&mut harness, FRAME);
    assert!(is_list_open(&harness));
    decoded(&mut harness);
    assert_eq!(cards(&harness), ["Clutch on Nuke", "Ace on Mirage"]);
    shot(&mut harness, &format!("a-f4-list-{tag}"));
    // The game's chip off: every game's clips.
    harness.get_by_role_and_label(Role::Button, CS2).click();
    harness.run_settled();
    assert_eq!(cards(&harness), ["Clutch on Nuke", "Cashout steal", "Ace on Mirage"]);

    // A picked clip closes the list and is the backdrop at once, a third into it.
    pick(&mut harness, "Clutch on Nuke");
    let id = ClipId::from_u128(3);
    assert!(!is_list_open(&harness), "a pick closes the list");
    assert!(is_on(&harness, FRAME));
    assert_eq!(kept(&harness, Some(&cs2())), Some((id, TimeSpan::from_secs(10))));

    // A click on the strip's middle and a step right move the frame, kept without a Done.
    let bar = harness.get_by_role_and_label(Role::Slider, strip::STRIP).rect();
    assert!(bar.width() > 400.0, "the strip spans the tray: {bar:?}");
    harness.get_by_role_and_label(Role::Slider, strip::STRIP).click();
    harness.run_settled();
    let middle = backdrop::at_of(0.5, TimeSpan::from_secs(30));
    assert_eq!(kept(&harness, Some(&cs2())), Some((id, middle)), "kept when the press ends");
    harness.key_press(Key::ArrowRight);
    harness.run_settled();
    let at = backdrop::stepped(middle, 1, TimeSpan::from_secs(30));
    assert_eq!(kept(&harness, Some(&cs2())), Some((id, at)), "a second on");
    decoded(&mut harness);
    assert_eq!(shown(&harness, Some(&cs2())), (Shown::Frame { clip: 2, at }, Some((id, at))));
    shot(&mut harness, &format!("a-f3-background-{tag}"));

    // Left and opened again: the same clip and frame.
    harness.get_by_role_and_label(Role::Link, BACK).click();
    harness.run_settled();
    assert!(harness.state().page().backdrop.frame_shown().is_none(), "closed, it holds no frame");
    open_editor(&mut harness);
    decoded(&mut harness);
    assert_eq!(shown(&harness, Some(&cs2())), (Shown::Frame { clip: 2, at }, Some((id, at))));
    assert!(harness.state().page().backdrops().get(None).is_none(), "all games keep theirs");

    // "Sample scene" puts the drawn scene there; "Newest clip" brings the default back.
    background(&mut harness);
    source(&mut harness, SCENE);
    assert_eq!(shown(&harness, Some(&cs2())).0, Shown::Scene);
    assert!(is_on(&harness, SCENE));
    source(&mut harness, NEWEST);
    assert_eq!(shown(&harness, Some(&cs2())).0, Shown::Newest, "the default is back");
    assert!(harness.state().page().backdrops().get(Some(&cs2())).is_none(), "no entry");
    // Once every picture the walk asked for is in, the page asks for no frame.
    decoded(&mut harness);
    harness.run_settled();
    assert_eq!(repaint_sources(&harness.ctx), Vec::<String>::new(), "the page idles");
}

#[test]
fn a_scrubbed_frame_is_kept_without_done_and_survives_leaving() {
    walk(AREA, "1440");
}

/// The same walk at 2560 by 1440.
#[test]
fn the_backdrop_walk_holds_on_a_large_window() {
    walk(vec2(2560.0, 1440.0), "2560");
}

/// On a game's page the default comes back after the sample scene.
#[test]
fn default_background_comes_back_on_a_games_page() {
    let scratch = Scratch::new("overlay-backdrop-default");
    let mut harness = on_cs2(&scratch, AREA);
    background(&mut harness);
    source(&mut harness, SCENE);
    assert_eq!(shown(&harness, Some(&cs2())).0, Shown::Scene);
    harness.get_by_role_and_label(Role::Link, BACK).click();
    harness.run_settled();
    open_editor(&mut harness);
    background(&mut harness);
    assert!(is_on(&harness, SCENE), "the scene is kept");
    source(&mut harness, NEWEST);
    assert!(is_on(&harness, NEWEST));
    assert_eq!(shown(&harness, Some(&cs2())).0, Shown::Newest);
}

/// The clip list closes on Escape and on a press beside it, and changes nothing; Escape then
/// keeps the page. A game without clips says so and offers every clip; on the page of all
/// games no chip is on and a chip narrows the list.
#[test]
fn the_clip_list_closes_on_escape_and_changes_nothing() {
    let scratch = Scratch::new("overlay-backdrop-list");
    let mut harness = harness(&scratch, with_cs2(), AREA);
    harness.run_settled();
    let finals_only = library().into_iter().filter(|clip| clip.game.as_str() != "cs2").collect();
    harness.state_mut().page_mut().set_clips(finals_only);
    open_tab(&mut harness, CS2, "Recording");
    open_editor(&mut harness);
    background(&mut harness);
    source(&mut harness, FRAME);
    assert!(is_list_open(&harness));
    assert_eq!(cards(&harness), Vec::<String>::new());
    assert!(super::shows(&harness, "No clips of Counter-Strike 2 on this PC yet."));
    harness.get_by_role_and_label(Role::Button, picker::SHOW_ALL).click();
    harness.run_settled();
    assert_eq!(cards(&harness), ["Cashout steal"]);
    harness.key_press(Key::Escape);
    harness.run_settled();
    assert!(!is_list_open(&harness), "Escape closes the list");
    assert!(harness.query_by_role_and_label(Role::Image, PICTURE).is_some(), "the page stays");
    assert!(is_on(&harness, NEWEST), "nothing changed");
    assert!(harness.state().page().backdrops().get(Some(&cs2())).is_none());

    // A press beside the list closes it too, and changes nothing.
    source(&mut harness, FRAME);
    assert!(is_list_open(&harness));
    let corner =
        harness.get_by_role_and_label(Role::Image, PICTURE).rect().left_top() + vec2(4.0, 4.0);
    click_at(&mut harness, corner);
    assert!(!is_list_open(&harness), "a press beside closes it");
    assert!(is_on(&harness, NEWEST), "nothing changed");

    // The page of all games: no chip on, every clip; a chip narrows to its game.
    harness.get_by_role_and_label(Role::Link, BACK).click();
    harness.run_settled();
    harness.state_mut().page_mut().set_clips(library());
    super::show_page(&mut harness, crate::Page::Recording);
    open_editor(&mut harness);
    assert_eq!(shown(&harness, None).0, Shown::Scene, "all games: the sample scene");
    background(&mut harness);
    assert!(is_on(&harness, SCENE), "all games: the sample scene is the default");
    source(&mut harness, FRAME);
    assert_eq!(cards(&harness), ["Clutch on Nuke", "Cashout steal", "Ace on Mirage"]);
    harness.get_by_role_and_label(Role::Button, FINALS).click();
    harness.run_settled();
    assert_eq!(cards(&harness), ["Cashout steal"]);
    decoded(&mut harness);
}

/// A press and release at `at`.
fn click_at(harness: &mut Harness<'_, State>, at: Pos2) {
    harness.event(Event::PointerMoved(at));
    harness.step();
    for pressed in [true, false] {
        let button = PointerButton::Primary;
        harness.event(Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        });
        harness.step();
    }
    harness.run_settled();
}

/// A drag from `from` to `to` in three moves.
fn drag(harness: &mut Harness<'_, State>, from: Pos2, to: Pos2) {
    let button = PointerButton::Primary;
    harness.event(Event::PointerMoved(from));
    harness.step();
    harness.event(Event::PointerButton {
        pos: from,
        button,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    harness.step();
    for step in 1..=3_u8 {
        harness.event(Event::PointerMoved(from + (to - from) * (f32::from(step) / 3.0)));
        harness.step();
    }
    harness.event(Event::PointerButton {
        pos: to,
        button,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    harness.run_settled();
}

/// Ctrl+Z takes back a background's choice and then a move of the keys; Ctrl+Y and Redo do them
/// again (one saving rule).
#[test]
fn undo_takes_back_a_key_move_and_a_background() {
    let scratch = Scratch::new("overlay-backdrop-undo");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    harness.run_settled();
    harness.state_mut().page_mut().set_clips(library());
    open_editor(&mut harness);
    let before = saved(&scratch).overlay.defaults.keys.place;
    let keys = harness.get_by_label(KEYBOARD).rect();
    drag(&mut harness, keys.center(), keys.center() + vec2(90.0, -50.0));
    settle(&mut harness);
    let moved = saved(&scratch).overlay.defaults.keys.place;
    assert_ne!(moved, before, "the keys moved");

    background(&mut harness);
    source(&mut harness, FRAME);
    pick(&mut harness, "Cashout steal");
    let id = ClipId::from_u128(2);
    assert_eq!(kept(&harness, None).map(|(clip, _)| clip), Some(id), "the frame is the backdrop");

    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run_settled();
    assert_eq!(kept(&harness, None), None, "the background is taken back");
    assert!(is_on(&harness, SCENE));
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    harness.run_settled();
    settle(&mut harness);
    assert_eq!(saved(&scratch).overlay.defaults.keys.place, before, "the move is taken back");

    harness.key_press_modifiers(Modifiers::COMMAND, Key::Y);
    harness.run_settled();
    settle(&mut harness);
    assert_eq!(saved(&scratch).overlay.defaults.keys.place, moved, "Ctrl+Y does it again");
    harness.get_by_role_and_label(Role::Button, "Redo").click();
    harness.run_settled();
    assert_eq!(kept(&harness, None).map(|(clip, _)| clip), Some(id), "Redo: the frame again");
}

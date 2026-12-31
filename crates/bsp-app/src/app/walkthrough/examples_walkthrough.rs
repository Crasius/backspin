//! The example add-ons in the app, for the pages of the documentation about them: the one for Discord
//! from the menu of a clip to the word that it is in the channel, the player for a coach, and the stage
//! on which a clip is cut.
//!
//! Nothing goes out: the test answers in Discord's place, and the address it types leads nowhere. With
//! `BSP_SHOTS` set each step is written there ([`pictured`]).

use std::cell::{Cell, OnceCell};
use std::rc::Rc;

use backspin_contract::op::{HttpReply, Op};
use backspin_contract::{Blob, area, encode};
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, PointerButton, Rect, Vec2, pos2, vec2};
use egui_kittest::kittest::Queryable;
use gallery::place::GAME;
use ui_library::logic::filter::Filter;
use ui_theme::surfaces;

use super::host_walkthrough::{click, press};
use super::pictured::{self, Part, Screen, card, corner, painted, rest};
use super::viewer_walkthrough::viewer_shown;
use super::{Stage, World};
use crate::app::nav::Page;
use crate::app::ui_state::UiState;

/// Small, so that the words are large on a page.
const LIBRARY: Vec2 = vec2(780.0, 560.0);
/// The least the player's buttons stand beside each other in.
const PLAYER: Vec2 = vec2(1_280.0, 800.0);
const ACE: &str = "Last stand at the mill";
const ROW: &str = "Four in a row";
/// The entry in a clip's menu.
const SEND: (Role, &str) = (Role::MenuItem, "Send to Discord");

/// What Discord says to a clip: a status, or nothing yet.
type Says = Rc<Cell<Option<u16>>>;

fn open(
    (name, size): (&str, Vec2),
    add_on: impl FnOnce(bsp_addon_stage::Stage) -> bsp_addon_stage::Stage + 'static,
) -> Stage {
    let game = Filter { game: Some(bsp_model::game::GameId::new(GAME)), ..Filter::default() };
    let world = World::new(name);
    pictured::write_clips(&world);
    pictured::open(world, (&UiState { library: game, ..UiState::default() }, size), add_on).0
}

/// The app with it, and its stage.
fn with_discord(says: &Says) -> (Stage, Rc<OnceCell<bsp_addon_stage::Stage>>) {
    let host = Rc::new(OnceCell::new());
    let (says, own_host) = (Rc::clone(says), Rc::clone(&host));
    let answers = move |op: &Op| {
        let Op::Http(_) = op else { return None };
        let reply = HttpReply { status: says.get()?, headers: Vec::new(), body: Blob::default() };
        Some(Ok(Blob(encode(&reply))))
    };
    let app = open(("example-discord", LIBRARY), move |stage| {
        stage.outside(answers);
        assert!(own_host.set(stage.clone()).is_ok(), "one stage");
        stage.with::<discord::Discord>("discord", "Discord", "arrow_square_out").by_somebody_else()
    });
    (app, host)
}

/// Around everything that says one of these words, the topmost of each.
fn around(stage: &Stage, words: &[&str]) -> Rect {
    let found = words.iter().map(|words| {
        let spoken = stage.harness.query_all_by_label(words).map(|node| node.rect());
        let all = painted(stage, words).into_iter().chain(spoken);
        let topmost = all.min_by(|a, b| a.top().total_cmp(&b.top()));
        topmost.unwrap_or_else(|| panic!("nothing says `{words}`"))
    });
    found.reduce(Rect::union).expect("some words")
}

/// Keeps the picture `id` of the add-on `of` with what is on it: the code that puts it there, what it
/// is, and the words on it.
fn keep(stage: &mut Stage, (of, id, title): (&str, &str, &str), parts: &[(&str, &str, &[&str])]) {
    stage.harness.step();
    let parts =
        parts.iter().map(|(call, title, words)| Part { call, title, rect: around(stage, words) });
    let parts = parts.collect();
    Screen { id, title, of: Some(of), areas: Vec::new(), parts }.keep(stage);
}

fn open_menu(stage: &mut Stage, clip: &str) {
    let clip = card(stage, clip).center();
    stage.click_at(clip, PointerButton::Secondary);
}

/// Presses `name` and looks away until the window says all of `words`. A note leaves by itself, so
/// nothing else is waited for.
fn press_and_hear(stage: &mut Stage, (role, name): (Role, &str), words: &[&str]) {
    stage.harness.get_by_role_and_label(role, name).click();
    stage.harness.step();
    stage.move_to(corner(stage));
    stage
        .until_drawn("the note", |stage| words.iter().all(|word| !painted(stage, word).is_empty()));
}

#[test]
fn a_clip_goes_to_discord_from_its_menu() {
    let says = Says::default();
    let (mut stage, host) = with_discord(&says);
    let discord = |id, title| ("discord", id, title);

    open_menu(&mut stage, ACE);
    click(&mut stage, SEND.0, SEND.1);
    rest(&mut stage);
    let asks: &[&str] = &["Discord needs: Webhook address", "Cancel", "Save"];
    let title = "The add-on asks for the address once";
    let part = ("prefs.webhook.ask_if_missing()", "The dialog for a secret", asks);
    keep(&mut stage, discord("discord-webhook", title), &[part]);

    says.set(Some(200));
    let address = "https://discord.com/api/webhooks/0/not-an-address";
    stage.harness.event(Event::Text(address.to_owned()));
    stage.settle();
    let sent: &[&str] = &["Discord: The clip is in your channel"];
    let sign: &[&str] = &["icon arrow_square_out"];
    press_and_hear(&mut stage, (Role::Button, "Save"), &[sent, sign].concat());
    let parts =
        [("app::tell(..)", "The note", sent), ("app.card(..)", "The sign on the card", sign)];
    keep(&mut stage, discord("discord-sent", "The clip is in the channel"), &parts);
    click(&mut stage, Role::Button, "Dismiss");

    open_menu(&mut stage, ROW);
    let entry: &[&str] = &[SEND.1];
    let parts = [
        ("app.clip_menu(..)", "The entry in the menu", entry),
        ("app.card(..)", "The sign on the card", sign),
    ];
    keep(&mut stage, discord("discord-menu", "The menu of a clip"), &parts);
    press(&mut stage, Modifiers::NONE, Key::Escape);

    says.set(Some(413));
    let large: &[&str] =
        &["Discord: The clip is too large for this server. Pick a smaller size in the settings"];
    open_menu(&mut stage, ROW);
    press_and_hear(&mut stage, SEND, large);
    let part = ("bail!(..)", "What went wrong", large);
    keep(&mut stage, discord("discord-too-large", "Discord does not take the clip"), &[part]);
    click(&mut stage, Role::Button, "Dismiss");

    stage.open(Page::Addons);
    click(&mut stage, Role::Button, "Details of Discord");
    click(&mut stage, Role::Button, "Open");
    rest(&mut stage);
    let settings: &[&str] =
        &["Webhook address", "Write the clip's title into the message", "Largest file"];
    let part = ("app.settings::<Prefs>()", "The settings from the struct", settings);
    keep(&mut stage, discord("discord-settings", "The settings of the add-on"), &[part]);
    stage.open(Page::Library);

    says.set(None);
    open_menu(&mut stage, ROW);
    click(&mut stage, SEND.0, SEND.1);
    host.get().expect("its stage").outside_goes(0.42);
    rest(&mut stage);
    let job: &[&str] = &["Sending to Discord", "42 %"];
    let part = ("jobs::start(..)", "The work while it goes on", job);
    keep(&mut stage, discord("discord-sending", "The clip is on its way"), &[part]);
}

#[test]
fn a_coach_writes_notes_beside_the_clip() {
    let mut stage = open(("example-coach", PLAYER), |stage| {
        stage.with::<coach::Coach>("coach", "Coach", "eye").by_somebody_else()
    });
    // What the user switches on has the areas nobody else has.
    for is_on in [false, true] {
        stage.harness.state().host.places.switch("coach", is_on);
        stage.settle();
    }
    stage.harness.get_by_label_contains(&format!("{ACE},")).click();
    viewer_shown(&mut stage);
    for note in ["Wait for the smoke", "Good angle, hold it"] {
        // The next kill: a note keeps its time.
        press(&mut stage, Modifiers::NONE, Key::L);
        click(&mut stage, Role::Button, "New note");
        click(&mut stage, Role::TextInput, "What do you see here?");
        stage.harness.event(Event::Text(note.to_owned()));
        press(&mut stage, Modifiers::NONE, Key::Enter);
    }
    stage.until("the strip", |app| app.stage.editor().held_strips() > 0);
    rest(&mut stage);

    let ctx = &stage.harness.ctx;
    let own = area::ALL.iter().filter(|own| area::is_inside(own.name, "backspin/player"));
    let areas: Vec<_> = own.filter_map(|own| Some((own, surfaces::area(ctx, own.name)?))).collect();
    let names: Vec<&str> = areas.iter().map(|(own, _)| own.name).collect();
    for name in ["picture", "timeline", "controls", "actions"] {
        let name = format!("backspin/player/{name}");
        assert!(names.contains(&name.as_str()), "{name} is on none of {names:?}");
    }
    let actions = areas.iter().find(|(own, _)| own.name.ends_with("actions")).expect("its buttons");
    let delete = stage.harness.get_by_role_and_label(Role::Button, "Delete").rect();
    assert_eq!(delete.left(), actions.1.left(), "they begin where their room does");
    let notes: &[&str] = &["Notes", "Wait for the smoke", "Good angle, hold it", "New note"];
    let part = Part { call: "ClipNotes::new(..)", title: "The notes", rect: around(&stage, notes) };
    let (id, title) = ("coach-player", "A player with notes beside the clip");
    Screen { id, title, of: Some("coach"), areas, parts: vec![part] }.keep(&mut stage);
}

#[test]
fn a_clip_is_cut_on_a_stage_with_its_player() {
    let mut stage = open(("example-trim", PLAYER), |stage| {
        let icon = "sliders_horizontal";
        stage.with::<workbench::Workbench>("workbench", "Workbench", icon).by_somebody_else()
    });
    open_menu(&mut stage, ACE);
    click(&mut stage, Role::MenuItem, "Trim plan");
    rest(&mut stage);
    stage.until("its row of pictures", |app| app.players.held_rows() > 0);
    let strip = stage.harness.get_by_role_and_label(Role::Slider, "Position in the clip").rect();
    let film = stage.harness.get_by_role_and_label(Role::Button, "Play or pause").rect();
    assert_eq!(strip.x_range(), film.x_range(), "both ends of the strip are the film's");
    // The clip has 24 seconds. A click goes to a time through the drawing that lies over the strip.
    let time = |seconds: f32| pos2(strip.left() + strip.width() * seconds / 24.0, strip.center().y);
    stage.click_at(time(6.0), PointerButton::Primary);
    press(&mut stage, Modifiers::NONE, Key::I);
    // Also where it is dark now.
    for (seconds, words) in [(3.0, "0:03.00"), (12.0, "0:12.00")] {
        stage.click_at(time(seconds), PointerButton::Primary);
        assert!(stage.harness.query_by_label_contains(words).is_some(), "{words}");
    }
    // The handle at the end goes with the hand, and jumps to the moment at 17 seconds when it is
    // let go. The playhead under it stays.
    stage.move_to(time(23.9));
    stage.harness.step();
    stage.harness.drag_at(time(23.9));
    stage.harness.step();
    for seconds in [20.0, 17.2] {
        stage.harness.hover_at(time(seconds));
        stage.harness.step();
    }
    stage.harness.drop_at(time(17.2));
    stage.harness.step();
    stage.move_to(corner(&stage));
    stage.until("its picture", |app| app.players.player().shown().is_some());
    assert!(stage.harness.query_by_label_contains("0:12.00").is_some(), "it stands where it stood");
    // Without the ring of the keyboard's focus.
    stage.harness.ctx.memory_mut(egui::Memory::stop_text_input);
    rest(&mut stage);

    let parts: [(&str, &str, &[&str]); 5] = [
        ("player.picture()", "The picture", &["Play or pause"]),
        (
            "player.strip()",
            "The row of pictures, and a handle at each end of what is kept",
            &["Position in the clip"],
        ),
        (
            "player.with_time(..)",
            "The start and the end from the player",
            &["Set start", "Set end"],
        ),
        ("self.kept_times()", "What is kept", &["Keep", "0:06.00", "0:17.00", "0:11.00"]),
        ("media::compose(..)", "The new clip", &["Save as new clip"]),
    ];
    let own = ("workbench", "workbench-trim", "A clip is cut on a stage of its own");
    keep(&mut stage, own, &parts);
}

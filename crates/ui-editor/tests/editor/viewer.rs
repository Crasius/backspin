//! The Viewer on the fixture clips: its parts over the scrim, the chevrons and Left and Right,
//! Close, Escape and a click on the scrim, Next showing the next clip's first frame at once and
//! playing on, J, L and the moments landing two seconds before them, Shift with the arrows, the
//! saved trim it honours, F, E, F2, Delete, Ctrl+C and Escape, the Name field, the tags, the
//! header's file buttons and full screen, a click on the picture and its drag out, the frame keys
//! and buttons, Trim's arrows, and its keys kept off while a field has the keyboard.

use bsp_media::test_support::frames;
use bsp_model::time::{Clock, TimeSpan};
use egui::accesskit::Role;
use egui::{Key, Modifiers, ViewportCommand};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_editor::{EditorAction, Labels, Mode, Neighbour, OpenClip, Shows};
use ui_player::PlayerState;

use crate::fixture;
use crate::rig::{BOARD, Rig, Setup, TALL_BOARD};

const NAME: &str = "Clip name";
/// The key hint line under the card, as screen readers hear it.
const HINT: &str = "Left and Right switch clips. Space plays or pauses. I and O set start and end. Esc returns to clips.";

/// The Viewer open on "Mirage", second of three, with "Round 2" before it and "Round 4" after.
fn viewer(name: &str) -> (Rig, Neighbour) {
    let mut rig = Rig::new(name, BOARD, Setup::labels(Labels::Off));
    let next = Neighbour {
        entry: fixture::clip_entry(rig.dir.path(), "Round 4", 8),
        here: true,
        title: "Round 4".to_owned(),
    };
    let previous = Neighbour {
        entry: fixture::clip_entry(rig.dir.path(), "Round 2", 9),
        here: true,
        title: "Round 2".to_owned(),
    };
    let entry = rig.entry.clone();
    rig.editor().enter(Mode::Viewer);
    rig.editor().open(OpenClip {
        entry,
        title: "Mirage".to_owned(),
        previous: Some(previous),
        next: Some(next.clone()),
        place: Some((2, 3)),
    });
    rig.settle("the Viewer's first frame and the neighbours' first frames", |shell| {
        let editor = shell.editor();
        editor.player().shown().is_some()
            && editor.frame_count().is_some()
            && editor.held_first_frames() == 2
    });
    (rig, next)
}

/// Presses `key` in one frame, so the frame's output holds what the press sent; the release
/// follows in the next.
fn press_alone(rig: &mut Rig, key: Key) {
    let event = |pressed| egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    rig.harness.event(event(true));
    rig.harness.step();
    rig.harness.event(event(false));
}

/// Opens `next` as the app does on the Next action, and draws one frame.
fn open_next(rig: &mut Rig, next: &Neighbour) {
    let before = rig.shell().actions.len();
    rig.press(Key::ArrowRight);
    let asked = rig.shell().actions.get(before..).unwrap_or_default().to_vec();
    assert_eq!(asked, vec![EditorAction::Open(next.entry.id)], "Right asks for the next clip");
    rig.editor().open(OpenClip {
        entry: next.entry.clone(),
        title: next.title.clone(),
        previous: None,
        next: None,
        place: Some((3, 3)),
    });
    rig.harness.step();
}

fn has_button(rig: &Rig, name: &str) -> bool {
    rig.harness.query_by_role_and_label(Role::Button, name).is_some()
}

fn field_value(rig: &Rig, name: &str) -> Option<String> {
    let field = rig.harness.query_by_role_and_label(Role::TextInput, name)?;
    Some(field.value().unwrap_or_default())
}

#[test]
fn the_viewer_has_the_boards_parts_and_no_trim_controls() {
    let (mut rig, _) = viewer("viewer-parts");
    rig.settle("the three strips", |shell| shell.editor().held_strips() == 3);
    rig.settle_on_label("Collections");
    for words in ["Counter-Strike 2, today 22:20", "2 of 3", "0:00 / 0:03", HINT] {
        assert!(rig.harness.query_by_label(words).is_some(), "{words}");
    }
    let buttons = [
        "Previous clip: Round 2 (Left)",
        "Next clip: Round 4 (Right)",
        "Favourite",
        "Export",
        "Close (Esc)",
        "Delete",
        "Copy file (Ctrl+C)",
        "Show in folder",
        "Play (Space)",
        "Previous moment (J)",
        "Next moment (L)",
        "Mute (M)",
        "Full screen",
        "Find or create a tag",
        "Find or create a collection",
    ];
    for name in buttons {
        assert!(has_button(&rig, name), "{name}");
    }
    for name in ["Jump to the kill at 0:01", "Jump to the assist at 0:02"] {
        assert!(has_button(&rig, name));
    }
    let sliders: Vec<String> = rig
        .harness
        .query_all_by_role(Role::Slider)
        .filter_map(|node| node.accesskit_node().label())
        .collect();
    let reading = ["Position in the clip", "Volume", "Game volume", "Microphone volume"];
    assert_eq!(sliders, reading, "the card's strip and control row, then the panel");
    for track in ["Game", "Microphone"] {
        assert!(rig.harness.query_by_role_and_label(Role::Switch, track).is_some(), "{track}");
    }
    let speeds = rig.harness.query_all_by_role(Role::RadioButton).count();
    assert_eq!(speeds, 5, "only the five playback speeds need a selection");
    assert_eq!(field_value(&rig, NAME).as_deref(), Some("Mirage"));
    // A detail row reads as one line: its name and its value.
    for words in ["Length: 0:03", "Size: ", "Saved by: "] {
        assert!(rig.harness.query_by_label_contains(words).is_some(), "the details: {words}");
    }
    for trim_only in ["Save", "Cancel", "Save as new clip", "Set start"] {
        assert!(!has_button(&rig, trim_only), "{trim_only} is Trim's");
    }
    let places = rig.places();
    assert_eq!(places.toasts, places.picture, "toasts stand in the picture's room");
}

/// The Viewer over the library: the details panel docks at the right under the head's band with
/// Close at its top right and Delete at its foot, the card stands centred left of it with the
/// chevrons beside it, and the key hint line under it.
#[test]
fn the_viewer_stands_over_the_scrim_with_two_cards_and_the_chevrons_beside_the_card() {
    let (rig, _) = viewer("viewer-overlay");
    let places = rig.places();
    let around = places.around;
    assert!(around.margins.is_wide);
    assert_eq!(places.aside.y_range(), around.card.y_range());
    assert!(places.aside.top() > around.scrim.top() + 56.0);
    assert!(around.scrim.contains_rect(around.card));
    let close = rig.harness.get_by_role_and_label(Role::Button, "Close (Esc)").rect();
    let delete = rig.harness.get_by_role_and_label(Role::Button, "Delete").rect();
    assert!(places.aside.contains_rect(close) && places.aside.contains_rect(delete));
    assert!(close.top() < places.aside.top() + 56.0, "Close at the panel's top: {close:?}");
    assert!(close.right() > places.aside.right() - 24.0, "at its right: {close:?}");
    assert!(delete.bottom() > places.aside.bottom() - 56.0, "Delete at its foot: {delete:?}");
    assert!(delete.left() < places.aside.left() + 24.0, "at its left: {delete:?}");
    let previous = rig.harness.get_by_role_and_label(Role::Button, "Previous clip: Round 2 (Left)");
    let next = rig.harness.get_by_role_and_label(Role::Button, "Next clip: Round 4 (Right)");
    assert!(previous.rect().right() <= around.card.left(), "left of the card");
    assert!(next.rect().left() >= around.card.right(), "right of the card");
    assert!(next.rect().right() <= places.aside.left(), "and left of the panel");
    assert!(previous.rect().width() >= 44.0, "a chevron is a large target");
    let hint = rig.harness.get_by_label(HINT).rect();
    assert!(hint.top() >= around.card.bottom() - 0.5, "the hint under the card: {hint:?}");
}

/// Close, Escape and a click on the scrim go back to the clip wall; a click on the card's or the
/// panel's ground closes nothing.
#[test]
fn close_escape_and_a_click_on_the_scrim_go_back_to_the_library() {
    let (mut rig, _) = viewer("viewer-close");
    let closes =
        |rig: &Rig| rig.shell().actions.iter().filter(|a| **a == EditorAction::Close).count();
    let places = rig.places();
    let card_ground = egui::pos2(places.around.card.left() + 4.0, places.around.card.center().y);
    let panel_ground = egui::pos2(places.aside.center().x, places.aside.bottom() - 60.0);
    for ground in [card_ground, panel_ground] {
        rig.click_at(ground);
        rig.harness.run_steps(2);
    }
    assert_eq!(closes(&rig), 0, "the card and the panel keep their clicks");
    rig.click_at(egui::pos2(places.around.card.center().x, places.around.scrim.top() + 20.0));
    rig.harness.step();
    assert_eq!(closes(&rig), 1, "a click on the scrim closes");
    rig.harness.get_by_role_and_label(Role::Button, "Close (Esc)").click();
    rig.harness.step();
    assert_eq!(closes(&rig), 2, "Close closes");
    rig.harness.remove_cursor();
    rig.press(Key::Escape);
    assert_eq!(closes(&rig), 3, "Escape closes");
}

#[test]
fn the_pager_and_left_and_right_open_the_neighbours_and_say_why_at_the_end() {
    let (mut rig, next) = viewer("viewer-pager");
    rig.harness.get_by_role_and_label(Role::Button, "Previous clip: Round 2 (Left)").click();
    rig.harness.step();
    let previous = rig.shell().actions.last().cloned();
    assert!(matches!(previous, Some(EditorAction::Open(id)) if id != next.entry.id));

    open_next(&mut rig, &next);
    assert!(rig.harness.query_by_label("3 of 3").is_some());
    let reason = "No next clip: this is the last in the library.";
    let button = rig.harness.get_by_role_and_label(Role::Button, reason);
    assert!(button.accesskit_node().is_disabled(), "the last clip has none after it");
    button.hover();
    rig.harness.run_steps(2);
    assert!(rig.harness.query_all_by_label(reason).count() >= 2, "the reason as its tooltip");
    let before = rig.shell().actions.len();
    rig.harness.remove_cursor();
    rig.press(Key::ArrowRight);
    assert_eq!(rig.shell().actions.len(), before, "Right at the end opens nothing");
}

/// Next shows the next clip's first frame on the frame after the press: no time passes on the
/// fake clock, and the frame decoded ahead stands until the player's own lands.
#[test]
fn next_shows_the_next_clips_first_frame_at_once_and_plays_on_when_it_played() {
    let (mut rig, next) = viewer("viewer-next");
    rig.press(Key::Space);
    assert!(rig.shell().editor().has_first_frame(&next.entry), "decoded ahead");
    let pressed_at = rig.clock.now();
    open_next(&mut rig, &next);
    let editor = rig.shell().editor();
    assert_eq!(editor.clip().map(|clip| clip.id), Some(next.entry.id));
    assert_ne!(editor.shows(), Shows::Nothing, "the first frame on the next frame");
    assert_eq!(rig.clock.now().since(pressed_at), TimeSpan::ZERO, "within one frame");
    rig.settle("the next clip playing", |shell| {
        shell.editor().player().state() == PlayerState::Playing
    });
    rig.started();
    rig.clock.advance(TimeSpan::from_millis(34));
    rig.settle("the player's own frame", |shell| shell.editor().shows() == Shows::Frame);
}

#[test]
fn a_paused_clip_opens_the_next_paused() {
    let (mut rig, next) = viewer("viewer-paused-next");
    open_next(&mut rig, &next);
    rig.settle("the next clip ready", |shell| shell.editor().player().shown().is_some());
    rig.harness.run_steps(2);
    assert_eq!(rig.shell().editor().player().state(), PlayerState::Ready, "paused as it was");
}

/// Regression: a clip that was to play on after the one before, and whose file did not open, stood still once it
/// did.
#[test]
fn try_again_plays_a_clip_that_was_to_play_and_leaves_a_paused_one_paused() {
    for plays in [true, false] {
        let (mut rig, next) = viewer("viewer-try-again");
        if plays {
            rig.press(Key::Space);
        }
        let video = next.entry.video_path.clone();
        let away = video.with_extension("away");
        std::fs::rename(&video, &away).unwrap();
        open_next(&mut rig, &next);
        rig.settle_on_label("Try again");
        std::fs::rename(&away, &video).unwrap();
        rig.harness.get_by_role_and_label(Role::Button, "Try again").click();
        rig.harness.step();
        rig.settle("its picture", |shell| shell.editor().player().shown().is_some());
        rig.harness.run_steps(2);
        let expected = if plays { PlayerState::Playing } else { PlayerState::Ready };
        assert_eq!(rig.shell().editor().player().state(), expected);
    }
}

/// Whether the moment row `name` is the lit one.
fn is_lit(rig: &Rig, name: &str) -> bool {
    let row = rig.harness.get_by_role_and_label(Role::Button, name);
    row.accesskit_node().is_selected() == Some(true)
}

/// Regression: a click on a moment arrived on its frame, too late to see it happen. J, L and a
/// moment's row land two seconds before it on the sample clip (kill 12.4 s, headshot 17.4 s, kill
/// 26.4 s, headshot 32.5 s at 30 fps), and the row gone to is lit while paused.
#[test]
fn j_and_l_and_the_moments_land_two_seconds_before_and_shift_with_an_arrow_seeks_five_seconds() {
    let mut rig = Rig::new("viewer-moments", TALL_BOARD, Setup::labels(Labels::Off));
    let entry = fixture::board_clip(rig.dir.path(), 21, None);
    rig.open_entry(entry);
    let (kill, later_kill, later_headshot) =
        ("Jump to the kill at 0:12", "Jump to the kill at 0:26", "Jump to the headshot at 0:32");
    assert!(!is_lit(&rig, kill), "no landing reached at the start");
    rig.press(Key::L);
    rig.settle_on(312);
    assert!(is_lit(&rig, kill), "L lands at 10.4 s and lights the kill");
    rig.press(Key::L);
    rig.settle_on(462);
    rig.press(Key::J);
    rig.settle_on(312);
    rig.harness.get_by_role_and_label(Role::Button, later_headshot).click();
    rig.settle_on(915);
    assert!(is_lit(&rig, later_headshot), "the row clicked, at 30.5 s");
    assert!(!is_lit(&rig, later_kill), "not the moment before it");
    rig.harness.get_by_role_and_label(Role::Button, "Previous moment (J)").click();
    rig.settle_on(732);
    rig.press_with(Modifiers::SHIFT, Key::ArrowRight);
    rig.settle_on(882);
    rig.press_with(Modifiers::SHIFT, Key::ArrowLeft);
    rig.settle_on(732);
}

/// The Viewer plays the whole clip and stops on its last frame (a trim is in the file or nowhere).
/// Regression: a frame that found the player at the file's end left it there, past the last frame.
#[test]
fn the_viewer_plays_the_whole_clip_and_stops_on_its_last_frame() {
    let mut rig = Rig::open("viewer-whole", Labels::Off);
    assert_eq!(rig.shell().editor().player().position(), frames(0), "it opens on the start");

    rig.press(Key::Space);
    rig.started();
    rig.clock.advance(TimeSpan::from_secs(4));
    rig.settle("the stop on the last frame", |shell| {
        let player = shell.editor().player();
        player.state() == PlayerState::Ready && player.position() == frames(89)
    });
    rig.press(Key::Space);
    let player = rig.shell().editor().player();
    assert_eq!(player.state(), PlayerState::Playing, "Space at the end plays it again");
    assert!(player.position() < frames(40), "from its start: {:?}", player.position());
    rig.press(Key::Space);

    rig.press_with(Modifiers::SHIFT, Key::ArrowRight);
    rig.press_with(Modifiers::SHIFT, Key::ArrowRight);
    rig.settle_on(89);
    assert_eq!(rig.shell().editor().player().position(), frames(89), "Shift stops at the end");
}

#[test]
fn f_e_f2_delete_ctrl_c_and_escape_do_what_the_keys_board_says() {
    let mut rig = Rig::open("viewer-keys", Labels::Off);
    rig.press(Key::F);
    rig.settle("the favourite", |shell| {
        shell.editor().clip().is_some_and(|clip| clip.sidecar.favourite)
    });

    rig.press(Key::E);
    assert_eq!(rig.shell().editor().mode(), Mode::Trim, "E opens Trim");
    rig.press(Key::Escape);
    assert_eq!(rig.shell().editor().mode(), Mode::Viewer, "Escape comes back");

    rig.harness.event(egui::Event::Copy);
    rig.harness.step();
    let path = rig.clip_path().to_path_buf();
    assert!(rig.took(|action| *action == EditorAction::CopyFile(path.clone())), "Ctrl+C");

    rig.press(Key::F2);
    rig.harness.run_steps(2);
    let field = rig.harness.get_by_role_and_label(Role::TextInput, NAME);
    assert!(field.is_focused(), "F2 puts the keyboard in the Name field");
    rig.press(Key::Escape);
    rig.harness.step();
    assert!(!rig.took(|action| *action == EditorAction::Close), "Escape leaves the field first");

    rig.press(Key::Delete);
    rig.harness.step();
    assert!(rig.harness.query_by_label("Delete \u{201c}Mirage\u{201d}?").is_some(), "it asks");
    rig.press(Key::Period);
    assert_eq!(
        rig.shell().editor().player().position(),
        TimeSpan::ZERO,
        "the question has the keys"
    );
    rig.press(Key::Escape);
    rig.harness.step();
    assert!(rig.harness.query_by_label("Delete \u{201c}Mirage\u{201d}?").is_none());
    assert!(rig.clip_path().exists());

    rig.press(Key::Escape);
    assert!(rig.took(|action| *action == EditorAction::Close), "Escape goes back to the library");
}

#[test]
fn the_name_field_renames_the_clip_and_escape_puts_the_name_back() {
    let mut rig = Rig::open("viewer-name", Labels::Off);
    rig.harness.get_by_role_and_label(Role::TextInput, NAME).click();
    rig.harness.run_steps(2);
    rig.press_with(Modifiers::COMMAND, Key::A);
    rig.harness.get_by_role_and_label(Role::TextInput, NAME).type_text("Ace on Mirage");
    rig.harness.step();
    rig.press(Key::Enter);
    rig.settle("the rename", |shell| {
        shell
            .editor()
            .clip()
            .is_some_and(|clip| clip.sidecar.title.as_deref() == Some("Ace on Mirage"))
    });
    rig.harness.run_steps(2);
    assert_eq!(field_value(&rig, NAME).as_deref(), Some("Ace on Mirage"), "the title");

    let renames = rig.shell().actions.len();
    rig.press(Key::F2);
    rig.harness.step();
    rig.harness.event(egui::Event::Text("x".to_owned()));
    rig.harness.step();
    let typed = field_value(&rig, NAME).unwrap_or_default();
    assert!(typed.contains('x') && typed.len() == "Ace on Mirage".len() + 1, "{typed:?}");
    rig.press(Key::Escape);
    rig.harness.run_steps(2);
    assert_eq!(field_value(&rig, NAME).as_deref(), Some("Ace on Mirage"), "the name comes back");
    rig.harness.run_steps(2);
    assert_eq!(rig.shell().actions.len(), renames, "nothing written");
}

#[test]
fn a_tag_is_added_with_its_field_and_taken_off_with_its_cross() {
    let mut rig = Rig::open("viewer-tags", Labels::Off);
    rig.harness.get_by_role_and_label(Role::Button, "Find or create a tag").click();
    rig.harness.run_steps(2);
    let field = rig.harness.get_by_role_and_label(Role::TextInput, "Find or create a tag");
    assert!(field.is_focused(), "the new tag's field takes the keyboard");
    field.type_text("Clutch");
    rig.harness.step();
    rig.press(Key::Enter);
    rig.settle("the tag", |shell| {
        shell.editor().clip().is_some_and(|clip| clip.sidecar.tags == ["clutch"])
    });
    rig.harness.run_steps(2);
    assert!(rig.harness.query_by_role_and_label(Role::Label, "clutch").is_some(), "its chip");
    assert!(has_button(&rig, "Done Tags"), "more tags can be added without reopening");

    rig.harness.get_by_role_and_label(Role::Button, "Remove tag clutch").click();
    rig.settle("the tag taken off", |shell| {
        shell.editor().clip().is_some_and(|clip| clip.sidecar.tags.is_empty())
    });
}

#[test]
fn the_viewer_adds_multiple_tags_in_one_edit_and_undo_restores_the_original_list() {
    let mut rig = Rig::open("batch-tags", Labels::Off);
    rig.harness.get_by_role_and_label(Role::Button, "All Tags").click();
    rig.harness.run_steps(3);
    let field = rig.harness.get_by_role_and_label(Role::TextInput, "Find or create a tag");
    field.type_text("Clutch, ace attempt, CLUTCH");
    rig.harness.step();
    rig.press(Key::Enter);
    rig.settle("both tags", |shell| {
        shell.editor().clip().is_some_and(|c| c.sidecar.tags == ["clutch", "ace-attempt"])
    });
    rig.harness.run_steps(2);
    assert!(
        rig.harness.get_by_role_and_label(Role::TextInput, "Find or create a tag").is_focused()
    );
    rig.press(Key::Escape);
    rig.harness.run_steps(2);
    rig.press_with(Modifiers::CTRL, Key::Z);
    rig.settle("tags undone", |shell| {
        shell.editor().clip().is_some_and(|c| c.sidecar.tags.is_empty())
    });
}

#[test]
fn the_panels_buttons_mark_the_favourite_copy_show_and_delete_the_clip() {
    let mut rig = Rig::open("viewer-header", Labels::Off);
    rig.harness.get_by_role_and_label(Role::Button, "Favourite").click();
    rig.settle("the favourite", |shell| {
        shell.editor().clip().is_some_and(|clip| clip.sidecar.favourite)
    });
    let path = rig.clip_path().to_path_buf();
    rig.harness.get_by_role_and_label(Role::Button, "Copy file (Ctrl+C)").click();
    rig.harness.step();
    assert!(rig.took(|action| *action == EditorAction::CopyFile(path.clone())));
    rig.harness.get_by_role_and_label(Role::Button, "Show in folder").click();
    rig.harness.step();
    assert!(rig.took(|action| *action == EditorAction::ShowInFolder(path.clone())));
    rig.press(Key::E);
    rig.harness.run_steps(2);
    assert_eq!(rig.shell().editor().mode(), Mode::Trim);
    rig.harness.get_by_role_and_label(Role::Button, "Back to the clip (Esc)").click();
    rig.harness.run_steps(2);
    assert_eq!(rig.shell().editor().mode(), Mode::Viewer);

    rig.harness.get_by_role_and_label(Role::Button, "Delete").click();
    // The click, then the question's first frame, which egui lays out unseen.
    rig.harness.run_steps(3);
    assert!(rig.harness.query_by_label("Delete \u{201c}Mirage\u{201d}?").is_some(), "it asks");
    let permanent = "The clip is deleted permanently. This can't be undone.";
    assert!(rig.harness.query_by_label(permanent).is_some(), "and says it cannot come back");
    rig.harness.get_by_role_and_label(Role::Button, "Delete clip").click();
    let id = rig.entry.id;
    rig.settle("the delete", |shell| shell.actions.contains(&EditorAction::Deleted(id)));
    let sidecar = rig.clip_path().with_extension("json");
    assert!(!rig.clip_path().exists() && !sidecar.exists(), "deleted for good, with its sidecar");
}

/// Regression (Astra, 30 December): the file at the clip's place is another one by the time of the delete.
/// The editor has it then, and the next yes is for that one.
#[test]
fn a_clip_that_is_another_file_by_now_stays_and_the_user_hears_why() {
    let mut rig = Rig::open("viewer-delete-changed", Labels::Off);
    let video = rig.clip_path().to_path_buf();
    std::fs::rename(&video, video.with_extension("before")).unwrap();
    std::fs::write(&video, b"what another program put there").unwrap();
    rig.harness.get_by_role_and_label(Role::Button, "Delete").click();
    rig.harness.run_steps(3);
    rig.harness.get_by_role_and_label(Role::Button, "Delete clip").click();
    rig.settle("the answer", |shell| !shell.toasts.is_empty());
    // The message's own first frames.
    rig.harness.run_steps(3);
    let why = "\u{201c}Mirage\u{201d} changed after you chose to delete it, so its file stays.";
    assert!(rig.harness.query_by_label_contains(why).is_some());
    assert_eq!(std::fs::read(&video).unwrap(), b"what another program put there");
    assert!(video.with_extension("json").exists());
    rig.harness.get_by_role_and_label(Role::Button, "Delete").click();
    rig.harness.run_steps(3);
    rig.harness.get_by_role_and_label(Role::Button, "Delete clip").click();
    rig.settle("the delete", |shell| {
        shell.actions.iter().any(|own| matches!(own, EditorAction::Deleted(_)))
    });
    assert!(!video.exists());
}

#[test]
fn full_screen_comes_from_its_button_and_a_double_click_and_escape_leaves_it_first() {
    let mut rig = Rig::open("viewer-fullscreen", Labels::Off);
    let sent = |rig: &Rig, on: bool| {
        let commands = &rig.harness.output().viewport_output[&egui::ViewportId::ROOT].commands;
        commands.contains(&ViewportCommand::Fullscreen(on))
    };
    rig.harness.get_by_role_and_label(Role::Button, "Full screen").click();
    rig.harness.step();
    assert!(rig.shell().editor().is_fullscreen() && sent(&rig, true), "the button");
    // The click lands after the frame placed its parts; the next frame shows the picture alone.
    rig.harness.step();
    let places = rig.places();
    assert_eq!(places.picture, rig.harness.ctx.content_rect(), "the picture alone");
    press_alone(&mut rig, Key::Escape);
    assert!(!rig.shell().editor().is_fullscreen() && sent(&rig, false), "Escape leaves it");
    assert!(!rig.took(|action| *action == EditorAction::Close), "and closes nothing yet");

    double_click_picture(&mut rig);
    assert!(rig.shell().editor().is_fullscreen(), "a double-click on the picture");
    // In full screen quick clicks step play and pause; a double-click leaves it alone.
    double_click_picture(&mut rig);
    assert!(rig.shell().editor().is_fullscreen(), "a double-click in full screen stays");
    rig.press(Key::Escape);
    rig.press(Key::Escape);
    assert!(rig.took(|action| *action == EditorAction::Close), "the second Escape goes back");
}

/// A double-click on the picture's centre, then a frame to act on it.
fn double_click_picture(rig: &mut Rig) {
    let centre = rig.places().picture.center();
    rig.harness.hover_at(centre);
    // Each event runs its own frame, and the rig's frames are a quarter second apart: longer than
    // egui's double-click window. The four presses get their own times, 50 ms apart.
    let start = rig.harness.ctx.input(|input| input.time);
    for (pressed, after) in [(true, 0.05), (false, 0.1), (true, 0.15), (false, 0.2)] {
        rig.harness.input_mut().time = Some(start + after);
        rig.harness.event(egui::Event::PointerButton {
            pos: centre,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        rig.harness.step();
    }
    rig.harness.step();
}

/// A click on the picture plays and pauses as Space does.
#[test]
fn a_click_on_the_picture_plays_and_pauses() {
    let (mut rig, _) = viewer("viewer-picture-click");
    let centre = rig.places().picture.center();
    rig.click_at(centre);
    rig.harness.step();
    assert_eq!(rig.shell().editor().player().state(), PlayerState::Playing, "the click plays");
    // Further apart than egui's double-click window: a second click, not a double-click.
    rig.harness.run_steps(2);
    rig.click_at(centre);
    rig.harness.step();
    let editor = rig.shell().editor();
    assert_eq!(editor.player().state(), PlayerState::Ready, "the next click pauses");
    assert!(!editor.is_fullscreen(), "two single clicks leave full screen alone");
}

/// The picture dragged past a click's distance asks for the clip's file as a file drag, once per
/// press, and plays nothing; a click after it still plays.
#[test]
fn a_drag_of_the_picture_drags_the_clips_file_and_a_click_still_plays() {
    let (mut rig, _) = viewer("viewer-picture-drag");
    let path = rig.entry.video_path.clone();
    let centre = rig.places().picture.center();
    rig.harness.hover_at(centre);
    rig.harness.drag_at(centre);
    rig.harness.step();
    for step in 1..=4 {
        rig.harness
            .hover_at(centre + egui::vec2(15.0, 5.0) * f32::from(u8::try_from(step).unwrap()));
        rig.harness.step();
    }
    let drags = |rig: &Rig| {
        rig.shell()
            .actions
            .iter()
            .filter(|action| matches!(action, EditorAction::DragFile(_)))
            .count()
    };
    assert!(rig.took(|action| *action == EditorAction::DragFile(path.clone())), "the clip's file");
    assert_eq!(drags(&rig), 1, "once per press");
    rig.harness.drop_at(centre + egui::vec2(60.0, 20.0));
    rig.harness.run_steps(2);
    assert_eq!(rig.shell().editor().player().state(), PlayerState::Ready, "the drag plays nothing");
    rig.click_at(centre);
    rig.harness.step();
    assert_eq!(rig.shell().editor().player().state(), PlayerState::Playing, "a click plays");
    assert_eq!(drags(&rig), 1, "a click drags nothing");
}

/// "," and "." and the control row's frame buttons step one frame, inside the kept part.
#[test]
fn the_frame_keys_and_buttons_step_one_frame() {
    let (mut rig, _) = viewer("viewer-frame-step");
    rig.press(Key::Period);
    rig.settle_on(1);
    rig.harness.get_by_role_and_label(Role::Button, "Next frame (.)").click();
    rig.harness.step();
    rig.settle_on(2);
    rig.harness.get_by_role_and_label(Role::Button, "Previous frame (,)").click();
    rig.harness.step();
    rig.settle_on(1);
    rig.press(Key::Comma);
    rig.settle_on(0);
    rig.press(Key::Comma);
    rig.harness.run_steps(2);
    let editor = rig.shell().editor();
    assert_eq!(editor.player().position(), TimeSpan::ZERO, "the first frame stays the first");
    assert!(!rig.took(|action| matches!(action, EditorAction::Open(_))), "no clip opened");
}

/// Trim's Left and Right open the neighbours as the Viewer's do; the new clip opens in Trim.
#[test]
fn trims_arrows_open_the_previous_and_next_clip() {
    let (mut rig, next) = viewer("trim-arrows");
    rig.press(Key::E);
    assert_eq!(rig.shell().editor().mode(), Mode::Trim);
    open_next(&mut rig, &next);
    let editor = rig.shell().editor();
    assert_eq!(editor.mode(), Mode::Trim, "the next clip opens on the same page");
    assert_eq!(editor.clip().map(|clip| clip.id), Some(next.entry.id));
}

#[test]
fn the_viewers_keys_wait_while_the_name_field_has_the_keyboard() {
    let (mut rig, _) = viewer("viewer-typing");
    rig.press(Key::F2);
    rig.harness.step();
    for key in [Key::E, Key::F, Key::Space, Key::Delete, Key::ArrowRight, Key::L, Key::Period] {
        rig.press(key);
    }
    rig.harness.event(egui::Event::Copy);
    rig.harness.step();
    let editor = rig.shell().editor();
    assert_eq!(editor.mode(), Mode::Viewer, "E typed, not pressed");
    assert!(!editor.clip().is_some_and(|clip| clip.sidecar.favourite));
    assert_eq!(editor.player().state(), PlayerState::Ready);
    assert_eq!(editor.player().position(), TimeSpan::ZERO);
    assert!(rig.harness.query_by_label("Delete \u{201c}Mirage\u{201d}?").is_none());
    let opened =
        rig.took(|action| matches!(action, EditorAction::Open(_) | EditorAction::CopyFile(_)));
    assert!(!opened, "Right and Ctrl+C stay in the field");
}

/// Regression: the first-frame job of a neighbour only on a copy opened its missing video every
/// time the clip was opened and logged "no first frame ahead". Nothing is read ahead from a file
/// for such a neighbour.
#[test]
fn a_neighbour_only_on_a_copy_gets_no_first_frame_job() {
    let mut rig = Rig::new("neighbour-away", BOARD, Setup::labels(Labels::Off));
    let here = Neighbour {
        entry: fixture::clip_entry(rig.dir.path(), "Round 2", 9),
        here: true,
        title: "Round 2".to_owned(),
    };
    // Its entry names where the video was; the file is not there.
    let mut entry = fixture::clip_entry(rig.dir.path(), "Round 4", 8);
    std::fs::remove_file(&entry.video_path).unwrap();
    entry.video_path = rig.dir.path().join("only-on-a-copy.mp4");
    let away = Neighbour { entry, here: false, title: "Round 4".to_owned() };
    let entry = rig.entry.clone();
    rig.editor().enter(Mode::Viewer);
    rig.editor().open(OpenClip {
        entry,
        title: "Mirage".to_owned(),
        previous: Some(here),
        next: Some(away),
        place: Some((2, 3)),
    });
    rig.settle("the first frame of the neighbour that is here", |shell| {
        shell.editor().held_first_frames() == 1 && shell.editor().held_strips() == 2
    });
    assert_eq!(rig.editor().asked_first_frames(), 1, "none was asked for the one away");
}

//! The user's changes: a favourite (the tile's star plate), a rename (the details panel's name,
//! from the menu's Rename) and a delete (its menu) show at once, dimmed while their write runs,
//! land on disk, or revert with a notice naming the clip and the reason and offer Retry (UW-03); a
//! refresh while a rename waits keeps the new name (UW-05); typing in the name field is text, not a
//! shortcut (UI-01).

use std::sync::Arc;

use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;
use egui::accesskit::Role;
use egui::{Event, Key};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_library::Action;
use ui_theme::toasts::Severity;

use crate::support::{self, App, Clip, HeldWrites, Scratch, WINDOW, choose, settle, shown, star};

fn id(n: u128) -> ClipId {
    ClipId::from_u128(n)
}

/// A page over clips 1 to 3 whose writes wait at a shut gate.
fn held(test: &str) -> (Scratch, Arc<HeldWrites>, Harness<'static, App>) {
    let scratch = Scratch::new(test);
    support::write_clips(&scratch.paths(), 1..=3);
    let writes = HeldWrites::open();
    writes.gate.close();
    let mut harness = support::harness(App::new(&scratch, writes.clone()), WINDOW);
    settle(&mut harness);
    harness.state_mut().take_actions();
    (scratch, writes, harness)
}

/// Draws frames until `is_done` while a held write keeps a worker busy, so the pool is never
/// idle: between them it blocks until the next wake (a job that ended, `App::wakes`).
fn settle_until(harness: &mut Harness<'_, App>, is_done: impl Fn(&App) -> bool) {
    loop {
        harness.state().wakes.drain();
        harness.step();
        if is_done(harness.state()) {
            return;
        }
        harness.state().wakes.next();
    }
}

fn errors(app: &App) -> Vec<(String, Vec<String>)> {
    app.toasts
        .standing()
        .filter(|toast| toast.severity() == Severity::Error)
        .map(|toast| {
            (
                toast.text().to_owned(),
                toast.actions().iter().map(|a| a.label().to_owned()).collect(),
            )
        })
        .collect()
}

#[test]
fn a_favourite_shows_at_once_dimmed_then_lands_on_disk() {
    let (_scratch, writes, mut harness) = held("favourite");
    star(&mut harness, 2);
    let app = harness.state();
    assert!(
        shown(app, 2).sidecar.favourite && app.library.is_pending(id(2)),
        "shown at once, dimmed"
    );
    writes.gate.open();
    settle(&mut harness);
    assert!(
        shown(harness.state(), 2).sidecar.favourite && !harness.state().library.is_pending(id(2))
    );
    assert_eq!(harness.state_mut().take_edits(), [Action::Favourite(id(2), true)]);
    harness.state_mut().refresh();
    settle(&mut harness);
    assert!(shown(harness.state(), 2).sidecar.favourite, "the sidecar on disk holds it");
}

#[test]
fn clip_details_show_the_favourite_as_the_star_in_their_head() {
    let (_scratch, _writes, mut harness) = held("details-star");
    choose(&mut harness, 2, "Rename");
    let close = harness.get_by_role_and_label(Role::Button, "Close details").rect();
    let in_head = |harness: &Harness<'_, App>| {
        harness
            .get_all_by_label("Favourite")
            .filter(|node| node.accesskit_node().role() == Role::Button)
            .map(|node| node.rect())
            .find(|rect| (rect.center().y - close.center().y).abs() < 0.5)
    };
    let star = in_head(&harness).expect("the star in the details' head");
    assert_eq!(star.height(), close.height(), "a head button beside the close button");
    assert!(star.right() < close.left(), "left of the close button");
}

/// Takes the first action of the toast that stands, Retry where there is one.
fn press_first_action(harness: &mut Harness<'_, App>) {
    let toast = harness.state().toasts.standing().next().map(ui_theme::toasts::Toast::id).unwrap();
    let retry = harness.state_mut().toasts.take_action(toast, 0).unwrap();
    retry.run(&harness.ctx).unwrap();
    harness.run();
}

#[test]
fn a_failed_favourite_reverts_with_a_notice_and_retry_lands_it() {
    let (_scratch, writes, mut harness) = held("favourite-fails");
    writes.set_failing(true);
    writes.gate.open();
    star(&mut harness, 2);
    settle(&mut harness);
    assert!(!shown(harness.state(), 2).sidecar.favourite, "taken back");
    let notice = "Could not add \u{201c}Round 2\u{201d} to favourites: Windows denied access; another program may have it open.";
    assert_eq!(
        errors(harness.state()),
        [(notice.to_owned(), vec!["Retry".to_owned(), "Open folder".to_owned()])]
    );
    writes.set_failing(false);
    press_first_action(&mut harness);
    settle(&mut harness);
    assert!(shown(harness.state(), 2).sidecar.favourite, "Retry wrote it");
    assert_eq!(harness.state_mut().take_edits(), [Action::Favourite(id(2), true)]);
}

#[test]
fn a_rename_shows_at_once_and_a_refresh_while_it_waits_keeps_the_new_name() {
    let (scratch, writes, mut harness) = held("rename");
    choose(&mut harness, 2, "Rename");
    let field = harness.get_by_role_and_label(Role::TextInput, "Clip name");
    assert_eq!(field.value().as_deref(), Some("Round 2"), "named for screen readers");
    assert!(field.is_focused(), "focused from its first frame (UI-04)");
    harness.event(Event::Text("Ancient overtime".to_owned()));
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    let title = |app: &App| shown(app, 2).sidecar.title;
    assert_eq!(
        title(harness.state()).as_deref(),
        Some("Ancient overtime"),
        "the typing replaced the selection"
    );
    assert!(harness.state().library.is_pending(id(2)));
    // The refresh reads the old sidecar while the write waits; a new clip tells its arrival.
    Clip::new(9).write(&scratch.paths());
    harness.state_mut().refresh();
    settle_until(&mut harness, |app| support::ids(app).contains(&9));
    assert_eq!(title(harness.state()).as_deref(), Some("Ancient overtime"), "UW-05");
    writes.gate.open();
    settle(&mut harness);
    let renamed = shown(harness.state(), 2);
    assert!(!harness.state().library.is_pending(id(2)));
    assert!(renamed.video_path.ends_with("Ancient overtime.mp4"), "{:?}", renamed.video_path);
    assert_eq!(
        harness.state_mut().take_edits(),
        [Action::Rename(id(2), "Ancient overtime".to_owned())]
    );
    harness.state_mut().refresh();
    settle(&mut harness);
    assert_eq!(title(harness.state()).as_deref(), Some("Ancient overtime"), "on disk");
}

#[test]
fn typing_j_in_the_rename_field_is_text_not_a_shortcut() {
    let (_scratch, _writes, mut harness) = held("rename-keys");
    choose(&mut harness, 2, "Rename");
    harness.key_press(Key::J);
    harness.event(Event::Text("j".to_owned()));
    harness.run();
    let field =
        harness.get_all_by_role(Role::TextInput).find(|node| node.value().as_deref() == Some("j"));
    assert!(field.is_some(), "the J is text in the field");
    assert!(!harness.state().saw_j, "UI-01: no shortcut fired");
    harness.key_press(Key::Delete);
    harness.run();
    assert!(
        harness.query_by_label("Delete \u{201c}Round 2\u{201d}?").is_none(),
        "Delete is text editing too"
    );
    harness.key_press(Key::Escape);
    harness.run();
    assert_eq!(
        shown(harness.state(), 2).sidecar.title.as_deref(),
        Some("Round 2"),
        "Escape keeps the old title"
    );
    assert!(
        !harness.state().library.is_pending(id(2)) && harness.state_mut().take_edits().is_empty()
    );
}

#[test]
fn a_delete_asks_naming_the_clip_then_dims_and_removes_it() {
    let (_scratch, writes, mut harness) = held("delete");
    let entry = shown(harness.state(), 2);
    choose(&mut harness, 2, "Delete");
    assert!(
        harness.query_by_label("Delete \u{201c}Round 2\u{201d}?").is_some(),
        "the question names the clip"
    );
    assert!(
        harness.query_by_label("The clip is deleted permanently. This can't be undone.").is_some(),
        "and says plainly that it cannot come back"
    );
    harness.get_by_role_and_label(Role::Button, "Delete clip").click();
    harness.run();
    assert!(harness.state().library.is_pending(id(2)), "dimmed while it goes");
    assert!(support::ids(harness.state()).contains(&2));
    writes.gate.open();
    settle(&mut harness);
    assert_eq!(support::ids(harness.state()), [1, 3]);
    assert!(!entry.video_path.exists() && !entry.sidecar_path.exists());
    assert_eq!(harness.state_mut().take_edits(), [Action::Delete(id(2))]);
    let said: Vec<_> =
        harness.state().toasts.standing().map(|toast| toast.text().to_owned()).collect();
    assert_eq!(said, ["Deleted \u{201c}Round 2\u{201d} permanently."]);
    harness.state_mut().refresh();
    settle(&mut harness);
    assert_eq!(support::ids(harness.state()), [1, 3]);
}

/// Puts another video in the place of the one of `entry`, with its time, as a restore or a sync program
/// does; whether it is as long as that one.
fn replaces(entry: &ClipEntry, is_as_long: bool) {
    let video = entry.video_path.as_path();
    let time = std::fs::metadata(video).unwrap().modified().unwrap();
    let mut bytes = std::fs::read(video).unwrap();
    bytes.extend_from_slice(if is_as_long { b"" } else { b" and more" });
    std::fs::rename(video, video.with_extension("before")).unwrap();
    std::fs::write(video, &bytes).unwrap();
    std::fs::File::options().write(true).open(video).unwrap().set_modified(time).unwrap();
}

/// Says yes to the delete of clip 2.
fn deletes(harness: &mut Harness<'_, App>) {
    choose(harness, 2, "Delete");
    harness.get_by_role_and_label(Role::Button, "Delete clip").click();
    harness.run();
}

const CHANGED: &str = "Could not delete \u{201c}Round 2\u{201d}: Its video changed after you chose to delete it, so the file stays.";

/// Regression (Astra, 30 December): a delete that waited for its turn named only the clip. It took whatever
/// video the clip had then, one that the library had read meanwhile or one that looked like the old one.
/// There is no Retry: another file needs another yes, and then it goes.
#[test]
fn a_clip_that_changed_after_its_delete_was_chosen_stays_until_the_user_says_yes_again() {
    for is_as_long in [true, false] {
        let (_scratch, writes, mut harness) = held("delete-changed");
        let entry = shown(harness.state(), 2);
        // Another write is at it first.
        star(&mut harness, 3);
        deletes(&mut harness);
        replaces(&entry, is_as_long);
        harness.state_mut().refresh();
        settle_until(&mut harness, |app| is_as_long || shown(app, 2).files != entry.files);
        writes.gate.open();
        settle(&mut harness);
        assert!(entry.video_path.exists());
        assert_eq!(errors(harness.state()), [(CHANGED.to_owned(), vec!["Open folder".to_owned()])]);
        assert_eq!(support::ids(harness.state()), [1, 2, 3]);
        deletes(&mut harness);
        settle(&mut harness);
        assert!(!entry.video_path.exists());
    }
}

/// Regression (Astra, 30 December): Retry on a delete that had failed chose the file anew, so it took one
/// that came into the clip's place since. It takes the clip the user said yes to, or none.
#[test]
fn retry_deletes_the_file_the_user_saw_and_no_other() {
    for replaced in [None, Some(true), Some(false)] {
        let (_scratch, writes, mut harness) = held("delete-retry");
        writes.gate.open();
        writes.hold(2);
        let entry = shown(harness.state(), 2);
        deletes(&mut harness);
        settle(&mut harness);
        assert_eq!(errors(harness.state()).len(), 1);
        if let Some(is_as_long) = replaced {
            replaces(&entry, is_as_long);
            harness.state_mut().refresh();
            settle(&mut harness);
        }
        writes.let_go();
        press_first_action(&mut harness);
        settle(&mut harness);
        assert_eq!(entry.video_path.exists(), replaced.is_some());
        let changed = errors(harness.state()).into_iter().filter(|(said, _)| said == CHANGED);
        assert_eq!(changed.count(), usize::from(replaced.is_some()));
    }
}

/// The question of a delete is about the clip as it is when it comes, and so is the yes.
#[test]
fn a_yes_is_for_the_clip_as_it_was_when_the_question_came() {
    let (_scratch, writes, mut harness) = held("delete-asked");
    writes.gate.open();
    let entry = shown(harness.state(), 2);
    choose(&mut harness, 2, "Delete");
    replaces(&entry, false);
    harness.state_mut().refresh();
    settle(&mut harness);
    assert_ne!(shown(harness.state(), 2).files, entry.files);
    harness.get_by_role_and_label(Role::Button, "Delete clip").click();
    harness.run();
    settle(&mut harness);
    assert!(entry.video_path.exists());
    assert_eq!(errors(harness.state()).len(), 1);
}

/// Regression (Astra, 30 December): as long as a write of the clip was under way, the question took the clip as
/// it was after that, and with it a video that had come into its place meanwhile. Their own new name for it is
/// no other clip.
#[test]
fn a_write_under_way_when_the_question_came_does_not_change_what_goes() {
    for (is_renamed, is_replaced) in [(false, true), (true, false), (true, true)] {
        let (_scratch, writes, mut harness) = held("delete-asked-pending");
        let entry = shown(harness.state(), 2);
        if is_renamed {
            choose(&mut harness, 2, "Rename");
            harness.event(Event::Text("Mirage".to_owned()));
            harness.run();
            harness.key_press(Key::Enter);
            harness.run();
        } else {
            star(&mut harness, 2);
        }
        assert!(harness.state().library.is_pending(entry.id));
        let title = if is_renamed { "Mirage" } else { "Round 2" };
        harness.get_by_label_contains(&format!("{title},")).click_secondary();
        harness.run();
        // The menu's own Delete rests meanwhile, and the one of a selection does not.
        harness.get_by_role_and_label(Role::MenuItem, "Select").click();
        harness.run();
        harness.get_by_role_and_label(Role::Button, "Delete the 1 clip selected").click();
        harness.run();
        if is_replaced {
            replaces(&entry, false);
            harness.state_mut().refresh();
            settle_until(&mut harness, |app| shown(app, 2).files != entry.files);
        }
        writes.gate.open();
        settle(&mut harness);
        let now = shown(harness.state(), 2);
        assert_eq!(now.video_path != entry.video_path, is_renamed);
        harness.get_by_role_and_label(Role::Button, "Delete clip").click();
        harness.run();
        settle(&mut harness);
        assert_eq!(now.video_path.exists(), is_replaced, "{is_renamed}");
        assert_eq!(errors(harness.state()).len(), usize::from(is_replaced));
        assert_eq!(support::ids(harness.state()).len(), if is_replaced { 3 } else { 2 });
    }
}

/// Backspin died while it changed a clip, and both versions are clips now: the one beside says in its title
/// which one it is and in its details why it is there, until it has a name of the user's.
#[test]
fn one_of_two_versions_of_a_clip_says_so() {
    let scratch = Scratch::new("both-versions");
    Clip::new(1).write(&scratch.paths());
    Clip::new(2).old_version().write(&scratch.paths());
    let mut harness = support::harness(App::new(&scratch, HeldWrites::open()), WINDOW);
    settle(&mut harness);
    choose(&mut harness, 1, "Rename");
    let why = "Backspin was interrupted while it changed the clip, so both versions are kept. Delete the one you do not want.";
    assert!(harness.query_by_label(why).is_none());
    let title = "Old version of \u{201c}Round 2\u{201d}";
    harness.get_by_label_contains(&format!("{title},")).click_secondary();
    harness.run();
    harness.get_by_role_and_label(Role::MenuItem, "Rename").click();
    harness.run();
    assert!(harness.query_by_label(why).is_some());
    let field = harness.get_by_role_and_label(Role::TextInput, "Clip name");
    assert_eq!(field.value().as_deref(), Some(title));
    harness.event(Event::Text("Before the cut".to_owned()));
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    settle(&mut harness);
    assert_eq!(errors(harness.state()), []);
    let renamed = shown(harness.state(), 2);
    assert_eq!(renamed.sidecar.shown_title(), "Before the cut");
    assert!(harness.query_by_label(why).is_none());
}

/// Regression (30 December): with the panel open already, Rename on another clip left its field without
/// the keyboard. What was typed went to the wall, where letters are shortcuts.
#[test]
fn rename_on_a_second_clip_has_its_field_ready_too() {
    let (_scratch, _writes, mut harness) = held("rename-second");
    for id in [1, 2] {
        choose(&mut harness, id, "Rename");
        let field = harness.get_by_role_and_label(Role::TextInput, "Clip name");
        assert_eq!(field.value(), Some(format!("Round {id}")));
        assert!(field.is_focused(), "Round {id}");
    }
}

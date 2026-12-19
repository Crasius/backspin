//! An add-on's sheet, copied text and its own "Stop upload" in the clip's menu, against the add-on
//! in memory whose sheet is the stand-in view (`addons::fake_sheet`) through the real section:
//! - "Upload a copy…" opens the add-on's sheet for the clip over the library, with the
//!   keyboard in it; Escape closes it at the add-on; the sheet closing itself (`ViewResult`)
//!   closes it in the app. Shot over the library in both themes.
//! - "Copy link" puts the entry's text on the clipboard and toasts its sentence, and
//!   nothing goes to the add-on.
//! - "Stop upload", the add-on's own entry while it uploads the clip, goes to the add-on as the
//!   action `stop_upload` on that clip.
//! - The add-on's page and its sheet, left alone, cost the app no frames.
//! - A paste goes into the page's fields, and copy comes out of each of them, masked or not.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use bsp_addon::manifest::Manifest;
use bsp_addon::message::action::{Action, Does, STOP_UPLOAD};
use bsp_addon::message::{FromAddon, Outcome, ToAddon};
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_model::settings::{Settings, Theme};
use bsp_store::addons::Discovered;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;
use ui_theme::toasts::Severity;

use super::{Clip, Stage, WATCHDOG, Watchdog, World, shots_on};
use crate::app::addons::fake::{self, FakeDial};
use crate::app::addons::fake_sheet::{self, Heard, Seen};
use crate::app::addons::link::LinkState;
use crate::app::addons::view::page::{OpenView, PageState};
use crate::app::nav::Page;
use crate::app::parts::AddonParts;

const ID: &str = "publish";
const LINK: &str = "https://videos.example.com/v/2";

/// The manifest of an add-on that publishes clips: a page and the sheet.
fn manifest() -> Manifest {
    serde_json::from_str(
        r#"{"id":"publish","name":"Publish","version":"0.1.0","contract":2,
            "exe":"Backspin Publish.exe","background":true,
            "views":[{"id":"settings","kind":"page","title":"Publish","icon":"export"},
                     {"id":"upload","kind":"sheet"}]}"#,
    )
    .unwrap()
}

fn entry(id: &str, label: &str, does: Does) -> Action {
    Action { id: id.to_owned(), label: label.to_owned(), icon: None, disabled: None, does }
}

/// The add-on in memory: its menu holds the sheet, the link to copy and the stop of its own
/// upload; a sheet it is asked for is the stand-in on the real section.
fn dial(heard: &Heard) -> Arc<FakeDial> {
    let heard = Arc::clone(heard);
    FakeDial::new(Arc::new(move |message: &ToAddon| match message {
        ToAddon::Hello { .. } => vec![FromAddon::Welcome {
            contract: bsp_addon::CONTRACT,
            manifest: Box::new(manifest()),
        }],
        ToAddon::ClipActions { ask, clips } => {
            let actions = vec![
                entry(STOP_UPLOAD, "Stop upload", Does::Runs),
                entry(
                    "upload_sheet",
                    "Upload a copy…",
                    Does::OpensSheet { view: "upload".to_owned() },
                ),
                entry(
                    "copy_link",
                    "Copy link",
                    Does::CopiesText {
                        text: LINK.to_owned(),
                        sentence: Some("The link is on the clipboard.".to_owned()),
                    },
                ),
            ];
            fake::offers(*ask, clips, |_| Some(actions.clone()))
        }
        ToAddon::OpenView { open, section, .. } => {
            fake_sheet::serve(section.clone(), Arc::clone(&heard));
            vec![FromAddon::ViewOpened { open: *open }]
        }
        ToAddon::Invoke { job, .. } => vec![FromAddon::Done {
            job: *job,
            outcome: Outcome::Nothing,
            sentence: Some("The upload was stopped.".to_owned()),
        }],
        _ => Vec::new(),
    }))
}

/// The app with clip 2 and the add-on in memory switched on, once it is ready.
fn started(name: &str, dial: &Arc<FakeDial>) -> Stage {
    let world = World::new(name);
    Clip::new(2).write(&world.scratch.paths());
    let mut settings = Settings::default();
    settings.addons.set_enabled(AddonId::new(ID).unwrap(), true);
    world.write_settings(&settings);
    let mut parts = world.parts();
    let folder = PathBuf::from(r"C:\nowhere\addons\publish");
    let found = vec![Discovered { folder, manifest: Ok(manifest()) }];
    parts.addons = AddonParts { found, dial: Arc::clone(dial) as _ };
    let mut stage = world.start_with(parts);
    stage.until("the add-on to be ready", |app| {
        app.addons.link(ID).is_some_and(|link| link.state() == LinkState::Ready)
    });
    stage.settle();
    stage
}

/// Opens clip 2's menu and clicks `label`, without letting further frames run.
fn pick(stage: &mut Stage, label: &str) {
    stage.harness.get_by_label_contains("Round 2,").click_secondary();
    stage.harness.run();
    stage.until("the add-on's entries", |app| !app.addons.offers(&clip()).is_empty());
    stage.harness.run();
    stage.harness.get_by_role_and_label(Role::MenuItem, label).click();
}

fn clip() -> String {
    ClipId::from_u128(2).to_string()
}

fn open_sheet(stage: &mut Stage) -> u32 {
    pick(stage, "Upload a copy…");
    stage.until("the sheet to show", |app| {
        let held = app.addons_kept.sheet.as_ref();
        held.and_then(|sheet| app.addons.view(sheet.open)).map(OpenView::state)
            == Some(PageState::Ready)
    });
    settle_sheet(stage);
    stage.harness.state().addons_kept.sheet.as_ref().unwrap().open
}

/// Process the sheet's pending frame-ins at the current input time. Its text field
/// holds the keyboard. Advancing by a quarter second on each answer can make the
/// next caret blink due before the previous repaint has been consumed.
fn settle_sheet(stage: &mut Stage) {
    let now = stage.harness.ctx.input(|input| input.time);
    stage.harness.input_mut().time = Some(now);
    stage.settle();
    stage.harness.input_mut().time = None;
}

#[test]
fn a_sheet_opens_over_the_library_takes_the_keyboard_and_closes_through_the_contract() {
    let heard = Heard::default();
    let dial = dial(&heard);
    let mut stage = started("addon-sheet", &dial);
    stage.harness.set_size(egui::vec2(1440.0, 900.0));
    let open = open_sheet(&mut stage);
    let asked = dial.sent().into_iter().any(|sent| {
        matches!(sent, ToAddon::OpenView { ref view, clip: Some(ref c), .. }
            if view == "upload" && *c == clip())
    });
    assert!(asked, "the add-on was asked for its sheet on the clip");
    // The view shows from its first list on; the event goes out with the frame-in after it.
    until_seen(&mut stage, &heard, "the keyboard in the sheet", |seen| !seen.focus.is_empty());
    assert_eq!(
        heard.lock().unwrap().focus,
        [true],
        "the keyboard went into the sheet as it opened"
    );
    let wanted = stage.harness.state().addons.view(open).and_then(OpenView::wanted);
    assert!(wanted.is_some_and(|size| size.y > 100.0 && size.y < 400.0), "{wanted:?}");
    if shots_on() {
        shoot_both_themes(&mut stage);
    }

    stage.harness.key_press(egui::Key::Escape);
    stage.settle();
    assert!(stage.harness.state().addons_kept.sheet.is_none(), "Escape closed the sheet");
    assert!(dial.sent().contains(&ToAddon::CloseView { open }), "and at the add-on");

    let open = open_sheet(&mut stage);
    dial.push(FromAddon::ViewResult { open, done: true });
    stage.until("the sheet to close itself", |app| app.addons_kept.sheet.is_none());
    assert!(stage.harness.state().addons.view(open).is_none(), "its view is gone");
}

/// The sheet over the library in both themes (`BSP_SHOTS`); the dark theme is back after. The
/// sheet holds the keyboard, so its caret keeps it from resting: the wait is for its answer to
/// a frame-in sent in the theme's look, which a shot's reader checks on the picture.
fn shoot_both_themes(stage: &mut Stage) {
    let open = stage.harness.state().addons_kept.sheet.as_ref().unwrap().open;
    for (theme, name) in [(Theme::Dark, "addon-sheet"), (Theme::Light, "addon-sheet-light")] {
        ui_theme::theme::activate(&stage.harness.ctx, theme);
        settle_sheet(stage);
        let switched = sent(stage, open);
        stage.until("the sheet's answer in the theme's look", |app| {
            let view = app.addons.view(open).and_then(OpenView::view);
            view.is_some_and(|view| view.sent() > switched && view.answered_all())
        });
        if let Some(path) = shots::save(&mut stage.harness, name).unwrap() {
            assert!(path.is_file(), "{}", path.display());
        }
    }
    ui_theme::theme::activate(&stage.harness.ctx, Theme::Dark);
    settle_sheet(stage);
}

/// Runs frames until nothing is under way between the app and its open view `open`
/// (`View::rests`): the view answered everything it was sent and asked for no frame.
fn until_rests(stage: &mut Stage, open: u32) {
    stage.until("the view to rest", |app| {
        let view = app.addons.view(open).and_then(OpenView::view);
        view.is_some_and(crate::app::addons::view::View::rests)
    });
}

/// Opens the add-on's page in the settings and waits until the view shows; its number.
fn open_page(stage: &mut Stage) -> u32 {
    stage.open(Page::Addon(0));
    stage.until("the page to show", |app| {
        let view = app.addons_kept.page.and_then(|held| app.addons.view(held.open));
        view.map(OpenView::state) == Some(PageState::Ready)
    });
    stage.settle();
    stage.harness.state().addons_kept.page.unwrap().open
}

/// Frames the page and the sheet are watched for while left alone (our own: a second at 60
/// Hz). They are a window of the harness's clock, not a wait: nothing runs on in real time
/// once the view rests ([`View::rests`](crate::app::addons::view::View::rests)).
const IDLE_FRAMES: usize = 60;

/// The frame-ins sent to open view `open` so far.
fn sent(stage: &Stage, open: u32) -> u64 {
    let view = stage.harness.state().addons.view(open).and_then(OpenView::view);
    view.map_or(0, crate::app::addons::view::View::sent)
}

/// The frame-ins sent to open view `open` and the repaints the app was asked for within a
/// second, over [`IDLE_FRAMES`] frames without input, once what its opening started has ended.
///
/// What the opening starts ends in two steps. The app's own frames after it (a focus that
/// moved, a pointer that left) end with the app's settle. The view's answers come from its own
/// thread: its first lists take the app's look, which costs it a pass or two
/// (`bsp_addon_kit::view::runner`, The look), a field that lost the keyboard still asks for one
/// more frame, and the wake for its last list comes from the view's waker thread. Those are
/// waited for by what goes on ([`until_rests`]: every frame-in answered, no frame asked for,
/// the last wake with the app), never by a count of frames: on a loaded host the view's thread
/// answered after the count, inside the frames that are measured.
fn idle(stage: &mut Stage, open: u32) -> (u64, u32) {
    stage.settle();
    until_rests(stage, open);
    let (asked, before) = (stage.count_repaints(), sent(stage, open));
    stage.harness.run_steps(IDLE_FRAMES);
    stage.stop_counting();
    (sent(stage, open) - before, asked.load(Ordering::SeqCst))
}

/// Regression: an add-on's page that showed nothing new kept the app's UI thread at 350–400 ms CPU
/// per second, since every paint list asked for the next frame and the app sent a frame-in in every
/// frame. Shown and left alone, a page and a sheet are sent no frame-in and ask the app for no
/// frame; the stand-in asks for its next frame as an add-on's runner does, from its own egui pass.
#[test]
fn an_add_on_page_or_sheet_left_alone_costs_no_frames() {
    let dial = dial(&Heard::default());
    let mut stage = started("addon-page-idle", &dial);
    let page = open_page(&mut stage);
    assert_eq!(idle(&mut stage, page), (0, 0), "the page: frame-ins sent, repaints asked for");

    stage.open(Page::Library);
    let sheet = open_sheet(&mut stage);
    // The sheet opens with the keyboard in its first field, whose caret blinks and asks for
    // its frames as a field of the app's does; left alone means no field holds it: a press
    // beside the sheet takes the keyboard from it (the scrim does nothing else).
    stage.harness.event(egui::Event::PointerMoved(egui::pos2(4.0, 4.0)));
    for pressed in [true, false] {
        let (modifiers, button) = (egui::Modifiers::NONE, egui::PointerButton::Primary);
        let pos = egui::pos2(4.0, 4.0);
        stage.harness.event(egui::Event::PointerButton { pos, button, pressed, modifiers });
    }
    stage.settle();
    assert!(stage.harness.state().addons_kept.sheet.is_some(), "the sheet stays open");
    assert_eq!(idle(&mut stage, sheet), (0, 0), "the sheet: frame-ins sent, repaints asked for");
}

/// A click on an empty spot of open view `open`, near its top left corner: the view takes the
/// keyboard, and none of its fields holds it.
fn click_inside(stage: &mut Stage, heard: &Heard, open: u32) {
    let view = stage.harness.state().addons.view(open).and_then(OpenView::view);
    let corner = view.and_then(crate::app::addons::view::View::shown_at).unwrap().min;
    let at = corner + egui::vec2(8.0, 8.0);
    stage.harness.event(egui::Event::PointerMoved(at));
    for pressed in [true, false] {
        let (modifiers, button) = (egui::Modifiers::NONE, egui::PointerButton::Primary);
        stage.harness.event(egui::Event::PointerButton { pos: at, button, pressed, modifiers });
    }
    until_seen(stage, heard, "the keyboard in the page", |seen| seen.keyboard);
    // The press gives the page the keyboard. Wait for its answer to the release too,
    // or egui can see a click outside the field in the pass that tabs into it.
    until_rests(stage, open);
}

/// Tab inside the view: its next field takes the keyboard (one the stand-in did not hold
/// before).
fn tab(stage: &mut Stage, heard: &Heard) {
    let before = heard.lock().unwrap().field;
    stage.harness.key_press(egui::Key::Tab);
    until_seen(stage, heard, "the next field to take the Tab", |seen| {
        seen.field.is_some() && seen.field != before
    });
}

/// Runs frames until `done` holds for what the stand-in holds. The stand-in answers on its own
/// thread in real time and wakes the app with each list, so the wait has the hang guard and no
/// count of frames.
fn until_seen(stage: &mut Stage, heard: &Heard, what: &str, done: impl Fn(&Seen) -> bool) {
    stage.until_outside(what, || done(&heard.lock().unwrap()));
}

/// Ctrl+A and Ctrl+C on the focused field: the text the app puts on the clipboard, in the
/// frame that takes the view's list with it.
fn copy_all(stage: &mut Stage) -> String {
    // kittest hands the app one queued event per frame: the modifier and the key, down and up,
    // and the view takes them in the order the frame-ins carry them.
    stage.harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    // egui-winit turns Ctrl+C into egui's `Copy` (with its `clipboard` feature).
    stage.harness.event(egui::Event::Copy);
    let mut watchdog = Watchdog::new(WATCHDOG);
    loop {
        stage.wakes.drain();
        stage.harness.step();
        let commands = &stage.harness.output().platform_output.commands;
        let copied = commands.iter().find_map(|command| match command {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        });
        if let Some(text) = copied {
            return text;
        }
        stage.wait("the copied text", &mut watchdog);
    }
}

/// Regression: paste did nothing in the S3 page's fields, and nothing came out of them. Through the
/// real page host and section: a click hands the page the keyboard, Tab reaches its title field, a
/// paste lands in the add-on's field, Ctrl+A and Copy put the field's text on the app's clipboard;
/// the same for the masked key field, whose copy works too.
#[test]
fn paste_goes_into_an_add_on_pages_field_and_copy_comes_out_of_every_field() {
    let heard = Heard::default();
    let dial = dial(&heard);
    let mut stage = started("addon-page-clipboard", &dial);
    let page = open_page(&mut stage);
    click_inside(&mut stage, &heard, page);
    tab(&mut stage, &heard);

    let endpoint = "https://s3.eu-central-003.backblazeb2.com";
    stage.harness.event(egui::Event::Paste(endpoint.to_owned()));
    until_seen(&mut stage, &heard, "the paste in the title field", |seen| seen.title == endpoint);
    assert_eq!(copy_all(&mut stage), endpoint, "copy from a plain field");

    tab(&mut stage, &heard);
    let key = "K005-secret+/=";
    stage.harness.event(egui::Event::Paste(key.to_owned()));
    until_seen(&mut stage, &heard, "the paste in the key field", |seen| seen.key == key);
    assert_eq!(copy_all(&mut stage), key, "copy from the masked field");
}

#[test]
fn copy_link_puts_the_entrys_text_on_the_clipboard_without_the_add_on() {
    let dial = dial(&Heard::default());
    let mut stage = started("addon-copy", &dial);
    pick(&mut stage, "Copy link");
    stage.harness.step();
    let copied = stage
        .harness
        .output()
        .platform_output
        .commands
        .iter()
        .any(|command| matches!(command, egui::OutputCommand::CopyText(text) if text == LINK));
    assert!(copied, "the link is on the clipboard");
    stage.settle();
    assert!(!dial.sent().iter().any(|sent| matches!(sent, ToAddon::Invoke { .. })));
    let toasts: Vec<(Severity, String)> = stage
        .harness
        .state()
        .toasts
        .standing()
        .map(|toast| (toast.severity(), toast.text().to_owned()))
        .collect();
    let said = "The link is on the clipboard.".to_owned();
    assert_eq!(toasts, [(Severity::Success, said)]);
}

#[test]
fn the_add_ons_own_stop_upload_goes_to_the_add_on_for_the_clip() {
    let dial = dial(&Heard::default());
    let mut stage = started("addon-stop-upload", &dial);
    pick(&mut stage, "Stop upload");
    stage.settle();
    let stopped = dial.sent().into_iter().any(|sent| {
        matches!(sent, ToAddon::Invoke { ref action, clip: Some(ref c), .. }
            if action == STOP_UPLOAD && *c == clip())
    });
    assert!(stopped, "the add-on was asked to stop its upload of the clip");
}

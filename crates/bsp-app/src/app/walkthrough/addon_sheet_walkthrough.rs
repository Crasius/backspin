//! An add-on's dialog, its page and copied text, against the host in memory:
//! - "Upload a copy…" in a clip's menu goes to the add-on with that clip; the dialog it opens then
//!   stands over the library with the keyboard in its first field. Escape closes it and the add-on
//!   hears so; the add-on closing it closes it in the app.
//! - "Copy link" puts the add-on's text on the clipboard and says its sentence, no dialog between.
//! - The add-on's page and its dialog, left alone, cost the app no frames.
//! - A paste goes into the page's fields, and copy comes out of each of them, masked or not.

use std::sync::atomic::Ordering;

use backspin_contract::Blob;
use backspin_contract::link::{About, FromHost, ToHost, Whose};
use backspin_contract::op::{Op, SheetKind};
use backspin_contract::place::{Contribution, Place};
use backspin_contract::view::{Kind, Node, On, Reaction, Tone, Value};
use bsp_model::ids::ClipId;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use ui_theme::toasts::Severity;

use super::{Clip, Stage, World};
use crate::app::host;
use crate::app::host::fake::{FakeHost, storage};
use crate::app::nav::Page;

const ID: &str = "publish";
const LINK: &str = "https://videos.example.com/v/2";
const TITLE: &str = "Upload a copy";
/// The actions of the form's two fields.
const TITLE_FIELD: u32 = 1;
const KEY_FIELD: u32 = 2;

/// A form like an upload's: the title and a key, the first with the keyboard if `takes_focus`.
fn form(takes_focus: bool) -> Node {
    let field = |label: &str, action, is_secret, takes_focus| {
        let kind = Kind::Field {
            text: String::new(),
            placeholder: String::new(),
            is_secret,
            lines: 0,
            suggestions: Vec::new(),
            takes_focus,
            icon: None,
        };
        let on = vec![Reaction { on: On::Change, action }];
        let own = Node { on, ..Node::from(kind) };
        let row = Node::from(Kind::Setting { label: label.to_owned() });
        Node { children: vec![own], ..row }
    };
    let children = vec![
        field("Title", TITLE_FIELD, false, takes_focus),
        field("Secret key", KEY_FIELD, true, false),
    ];
    Node { children, ..Node::from(Kind::Card) }
}

/// The app with clip 2 and an add-on that publishes clips.
fn started(name: &str) -> (Stage, FakeHost) {
    let world = World::new(name);
    Clip::new(2).write(&world.scratch.paths());
    let mut own = storage(ID, "Publish", true);
    own.storage = None;
    own.package.setup.contributions = vec![
        Contribution::new("settings", Place::Settings, "Publish"),
        Contribution::new("upload", Place::ClipMenu, "Upload a copy…"),
        Contribution::new("copy", Place::ClipMenu, "Copy link"),
    ];
    let host = FakeHost::new(vec![own])
        .with_view(&format!("{ID}/settings"), form(false))
        .with_view(&format!("{ID}/form"), form(true));
    let mut parts = world.parts();
    parts.host = host.parts();
    let mut stage = world.start_with(parts);
    stage.settle();
    (stage, host)
}

/// Clicks `label` in clip 2's menu; the add-on hears of it, for that clip. Its entry's name.
fn pick(stage: &mut Stage, host: &FakeHost, label: &str) -> String {
    stage.harness.get_by_label_contains("Round 2,").click_secondary();
    stage.settle();
    host.take_told();
    stage.harness.get_by_role_and_label(Role::MenuItem, label).click();
    stage.settle();
    let clip = host::contract_id(ClipId::from_u128(2));
    let ran = host.take_told().into_iter().find_map(|told| match told {
        ToHost::Run(Whose { addon, contribution, about, .. }) => {
            assert_eq!(addon, ID);
            let is_it = about == About::Clip(clip) || about == About::Clips(vec![clip]);
            assert!(is_it, "for the clip under the pointer: {about:?}");
            Some(contribution)
        }
        _ => None,
    });
    ran.expect("the add-on runs its entry")
}

/// The add-on answers "Upload a copy…" with its dialog, as question `ask`.
fn open_sheet(stage: &mut Stage, host: &FakeHost, ask: u64) {
    assert_eq!(pick(stage, host, "Upload a copy…"), "upload");
    let op = Op::Sheet {
        id: "form".to_owned(),
        title: TITLE.to_owned(),
        subject: Blob::default(),
        kind: SheetKind::Dialog,
    };
    host.say(FromHost::Ask { ask, addon: ID.to_owned(), op });
    stage.settle();
    assert!(is_open(stage), "the dialog stands over the library");
}

fn is_open(stage: &Stage) -> bool {
    stage.harness.query_by_label(TITLE).is_some()
}

/// Whether the add-on heard that what it asked with `ask` is done.
fn is_answered(host: &FakeHost, ask: u64) -> bool {
    let is_it = |told: &ToHost| matches!(told, ToHost::Answer { ask: own, .. } if *own == ask);
    host.take_told().iter().any(is_it)
}

#[test]
fn a_sheet_opens_over_the_library_takes_the_keyboard_and_closes_through_the_contract() {
    let (mut stage, host) = started("addon-sheet");
    open_sheet(&mut stage, &host, 1);
    let title = stage.harness.get_by_role_and_label(Role::TextInput, "Title");
    assert!(title.is_focused(), "the keyboard went into the dialog as it opened");
    assert!(!is_answered(&host, 1), "it goes on while the dialog stands");
    stage.check_frame();

    stage.harness.key_press(egui::Key::Escape);
    stage.settle();
    assert!(!is_open(&stage), "Escape closed the dialog");
    assert!(is_answered(&host, 1), "and the add-on hears it");

    open_sheet(&mut stage, &host, 2);
    let op = Op::CloseSheet { id: "form".to_owned() };
    host.say(FromHost::Ask { ask: 3, addon: ID.to_owned(), op });
    stage.settle();
    assert!(!is_open(&stage), "the add-on closed it");
}

/// Frames the page and the dialog are watched for while left alone (our own: a second at 60 Hz).
/// They are a window of the harness's clock, not a wait.
const IDLE_FRAMES: usize = 60;

/// What the host is told and the repaints the app is asked for within a second, over
/// [`IDLE_FRAMES`] frames without input.
fn idle(stage: &mut Stage, host: &FakeHost) -> (Vec<ToHost>, u32) {
    stage.settle();
    host.take_told();
    let asked = stage.count_repaints();
    stage.harness.run_steps(IDLE_FRAMES);
    stage.stop_counting();
    (host.take_told(), asked.load(Ordering::SeqCst))
}

fn open_page(stage: &mut Stage) {
    let page = Page::OwnSettings(stage.harness.state_mut().host.slot(ID, "settings"));
    stage.open(page);
    stage.settle();
    assert!(stage.harness.query_by_role_and_label(Role::TextInput, "Title").is_some());
}

/// Regression: an add-on's page that showed nothing new kept the app's UI thread at 350–400 ms CPU
/// per second. Shown and left alone, a page and a dialog tell the host nothing and ask the app for
/// no frame.
#[test]
fn an_add_on_page_or_sheet_left_alone_costs_no_frames() {
    let (mut stage, host) = started("addon-page-idle");
    open_page(&mut stage);
    assert_eq!(idle(&mut stage, &host), (Vec::new(), 0), "the page: told, repaints asked for");

    stage.open(Page::Library);
    open_sheet(&mut stage, &host, 1);
    // The dialog opens with the keyboard in its first field, whose caret blinks and asks for its
    // frames; left alone means no field holds it: a press beside the dialog takes the keyboard
    // from it (the scrim does nothing else).
    stage.click_at(egui::pos2(4.0, 4.0), egui::PointerButton::Primary);
    assert!(is_open(&stage), "the dialog stays open");
    assert_eq!(idle(&mut stage, &host), (Vec::new(), 0), "the dialog: told, repaints asked for");
}

/// Ctrl+A and Ctrl+C on the focused field: the text the app puts on the clipboard.
fn copy_all(stage: &mut Stage) -> Option<String> {
    stage.harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    stage.settle();
    // egui-winit turns Ctrl+C into egui's `Copy` (with its `clipboard` feature).
    stage.harness.event(egui::Event::Copy);
    stage.harness.step();
    copied(stage)
}

/// The text the last frame put on the clipboard.
fn copied(stage: &Stage) -> Option<String> {
    let commands = &stage.harness.output().platform_output.commands;
    commands.iter().find_map(|command| match command {
        egui::OutputCommand::CopyText(text) => Some(text.clone()),
        _ => None,
    })
}

/// The last text the add-on heard from the field with `action`.
fn heard(host: &FakeHost, action: u32) -> Option<String> {
    host.take_told().into_iter().rev().find_map(|told| match told {
        ToHost::Act { action: own, value: Value::Text(text), .. } if own == action => Some(text),
        _ => None,
    })
}

/// Regression: paste did nothing in the S3 page's fields, and nothing came out of them. A paste
/// lands in the page's title field and at the add-on, Ctrl+A and Copy put the field's text on the
/// clipboard; the same for the masked key field, which Tab reaches and whose copy works too.
#[test]
fn paste_goes_into_an_add_on_pages_field_and_copy_comes_out_of_every_field() {
    let (mut stage, host) = started("addon-page-clipboard");
    open_page(&mut stage);
    stage.harness.get_by_role_and_label(Role::TextInput, "Title").click();
    stage.settle();

    let endpoint = "https://s3.eu-central-003.backblazeb2.com";
    stage.harness.event(egui::Event::Paste(endpoint.to_owned()));
    stage.settle();
    assert_eq!(heard(&host, TITLE_FIELD).as_deref(), Some(endpoint), "the paste in the title");
    assert_eq!(copy_all(&mut stage).as_deref(), Some(endpoint), "copy from a plain field");

    stage.harness.key_press(egui::Key::Tab);
    stage.settle();
    let key = "K005-secret+/=";
    stage.harness.event(egui::Event::Paste(key.to_owned()));
    stage.settle();
    assert_eq!(heard(&host, KEY_FIELD).as_deref(), Some(key), "the paste in the key field");
    assert_eq!(copy_all(&mut stage).as_deref(), Some(key), "copy from the masked field");
}

#[test]
fn copy_link_puts_the_add_ons_text_on_the_clipboard_and_says_its_sentence() {
    let (mut stage, host) = started("addon-copy");
    assert_eq!(pick(&mut stage, &host, "Copy link"), "copy");
    let said = "The link is on the clipboard.".to_owned();
    let addon = ID.to_owned();
    host.say(FromHost::Ask { ask: 1, addon: addon.clone(), op: Op::Copy(LINK.to_owned()) });
    let op = Op::Tell { text: said.clone(), tone: Tone::Good, opens: None, asks_again: false };
    host.say(FromHost::Ask { ask: 2, addon, op });
    stage.harness.step();
    assert_eq!(copied(&stage).as_deref(), Some(LINK), "the link is on the clipboard");
    stage.settle();
    let toasts: Vec<(Severity, String)> = stage
        .harness
        .state()
        .toasts
        .standing()
        .map(|toast| (toast.severity(), toast.text().to_owned()))
        .collect();
    assert_eq!(toasts, [(Severity::Success, said)]);
}

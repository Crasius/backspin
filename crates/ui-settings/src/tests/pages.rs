//! Walkthroughs of the settings pages: each page's groups in their lines and columns, and every
//! kind of row changing its setting and saving it: segments, dropdowns, switches, the rate slider's
//! two modes, keys with a refused one, the clips folder through the picker or a typed path, the
//! budgets, the shell's actions, the microphone meter that runs only while Audio shows, and the
//! replay buffer's "Keep it in", which shows only on an SSD.

use std::path::PathBuf;

use bsp_ipc::{Command, Notice};
use bsp_model::control::MicLevel;
use bsp_model::settings::{
    BufferStorage, CaptureSource, Hotkey, HotkeyAction, HoverPreview, LibrarySort,
    Modifiers as Keys, RateControl, RatePreset, Settings, Theme,
};
use bsp_model::time::TimeSpan;
use bsp_model::units::{Bitrate, ByteSize};
use bsp_store::InsideOneDrive;
use egui::accesskit::{Role, Toggled};
use egui::{Event, Key, Modifiers, PointerButton, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_base::platform::PickedFolder;

use super::Settle as _;
use super::{
    Scratch, State, build, choose, display_harness, draw, harness, press, rect_of, saved, search,
    settle, show_page, shows, writes_end,
};
use crate::logic::lists::quality::Hour;
use crate::ui::table;
use crate::{Action, METER_RENEWAL, Page};

/// kittest's panel margin around the page.
const MARGIN: f32 = 8.0;
/// The area beside the sidebar in a 1440 by 900 window (1440 less the 228 px sidebar, by 900)
/// inside kittest's margin.
const AREA: Vec2 = vec2(1212.0 + 2.0 * MARGIN, 900.0 + 2.0 * MARGIN);
const VK_F8: u16 = 0x77;
const VK_F9: u16 = 0x78;

fn secs(span: TimeSpan) -> i64 {
    span.as_millis() / 1000
}

#[test]
fn every_page_shows_its_groups_in_the_boards_lines_and_columns() {
    let scratch = Scratch::new("pages-layout");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    // Storage shows "Where clips go" only while a place can be picked, and "Move clips" only while
    // the shell hands one over.
    let id = bsp_model::addon::AddonId::new("a-place").unwrap();
    let name = "A place".to_owned();
    let place = crate::Place { id: id.clone(), name, standing: crate::Standing::Off };
    harness.state_mut().page_mut().set_places(vec![place]);
    let plan = crate::MovePlan {
        places: vec![(id.clone(), "Here".to_owned()), (id, "There".to_owned())],
        from: 0,
        to: 1,
        is_delete: false,
        amount: "2 clips".to_owned(),
        can_start: true,
        warning: None,
        question: Vec::new(),
    };
    harness.state_mut().page_mut().set_moving(Some(crate::Moving::Plan(plan)));
    for which in [Page::Recording, Page::Audio, Page::Keys, Page::Storage, Page::General] {
        show_page(&mut harness, which);
        // The title in the page head: at the head's 20 px padding, on the centre of the 55 px above
        // its line; the lines start under the 56 px head and the page's 24.
        let title = rect_of(&harness, Role::Heading, which.label());
        assert_eq!(title.left(), MARGIN + 20.0, "{which:?}");
        assert!((title.center().y - MARGIN - 27.5).abs() <= 0.5, "{which:?}: {title:?}");
        let mut line_top = MARGIN + 56.0 + 24.0;
        let lines = table::groups_of(which).map(|group| group.line).max().unwrap_or(0);
        let title_top = |line: usize| {
            let titles = table::groups_of(which).filter(move |group| group.line == line);
            titles.map(|group| rect_of(&harness, Role::Label, group.title).top()).reduce(f32::min)
        };
        for line in 0..=lines {
            for group in table::groups_of(which).filter(|group| group.line == line) {
                let rect = rect_of(&harness, Role::Label, group.title);
                // `1fr 1fr` with the 24 px gap in the 1172 px column: 574 each.
                let left = MARGIN + if group.right { 20.0 + 574.0 + 24.0 } else { 20.0 };
                assert!((rect.left() - left).abs() <= 1.0, "{}: {rect:?}", group.title);
                assert!((rect.width() - 574.0).abs() <= 1.0, "{}: {rect:?}", group.title);
                assert!((rect.top() - line_top).abs() <= 1.0, "{} at {rect:?}", group.title);
            }
            // The next line starts 20 under the line's lowest card: its last row and the card's
            // 1 px edge.
            let Some(next) = title_top(line + 1) else { break };
            let rows = harness.query_all_by_role(Role::Label).map(|node| node.rect());
            let line_rows = rows.filter(|rect| rect.top() >= line_top && rect.bottom() <= next);
            let bottom = line_rows.map(|rect| rect.bottom()).fold(line_top, f32::max);
            line_top = bottom + 1.0 + 20.0;
        }
    }
    assert_eq!(harness.state().page().revision(), 0, "showing the pages changes nothing");
    assert_eq!(harness.state().link.reloads(), 0);
    assert!(!scratch.paths().settings_file().exists(), "the pages wrote no file");
}

#[test]
fn recording_rows_change_and_save_their_settings() {
    let scratch = Scratch::new("pages-recording");
    let mut harness = display_harness(&scratch, Settings::default(), AREA);
    press(&mut harness, Role::RadioButton, "60");
    choose(&mut harness, "Keep the last", "5 minutes");
    press(&mut harness, Role::RadioButton, "Whole monitor");
    press(&mut harness, Role::Switch, "HDR");
    choose(&mut harness, "Quality", "Constant quality");
    harness.run_settled();
    assert!(harness.query_by_role_and_label(Role::Slider, "Quality level").is_some());
    let recording = &harness.state().page().settings().recording;
    assert_eq!(recording.frame_rate, 60);
    assert_eq!(secs(recording.replay_buffer), 300);
    assert_eq!(secs(recording.clip_length), 300, "a clip length equal to it follows");
    assert_eq!(recording.capture, CaptureSource::Monitor);
    assert!(recording.hdr);
    assert_eq!(recording.rate_control, RateControl::Quality(20));
    let hour = |harness: &Harness<'_, State>| {
        let settings = harness.state().page().settings();
        Hour::of(settings, None, crate::SCREEN).sentence()
    };
    let estimate = hour(&harness);
    assert!(estimate.starts_with("About "), "{estimate}");
    assert!(estimate.ends_with(" GB per hour."), "{estimate}");
    assert!(shows(&harness, &estimate));
    // An own bitrate starts at Balanced's on the reference picture (`ui::View`).
    choose(&mut harness, "Quality", "Custom bitrate");
    let bitrate = harness.state().page().settings().recording.rate_control;
    assert_eq!(bitrate, RateControl::Bitrate(Bitrate::from_mbps(60)), "an own bitrate");
    assert!(shows(&harness, "About 27 GB per hour."));
    choose(&mut harness, "Quality", "Balanced");
    let preset = harness.state().page().settings().recording.rate_control;
    assert_eq!(preset, RateControl::Preset(RatePreset::Balanced), "the preset came back");
    assert!(shows(&harness, &hour(&harness)));
    assert!(hour(&harness).ends_with(" GB per hour."), "{}", hour(&harness));
    settle(&mut harness);
    let file = saved(&scratch).recording;
    assert_eq!((file.frame_rate, secs(file.replay_buffer), file.hdr), (60, 300, true));
    assert_eq!(file.capture, CaptureSource::Monitor);
    // Each change commits at once; the changes that land while a write runs share the next one,
    // so how many writes the seven changes take depends on how fast the disk is (one reload each,
    // after the write). What holds every time: at least one reload, at most one per change, and
    // none waiting once the last write is on disk.
    let reloads = harness.state().link.reloads();
    assert!((1..=7).contains(&reloads), "one reload per write, at most one per change: {reloads}");
    assert!(!harness.state().page().is_saving(), "the last change is written and reloaded");
    show_page(&mut harness, Page::Keys);
    assert!(shows(&harness, "The last 5 minutes."), "Save clip's hint follows Keep the last");
}

/// Runs frames until the replay buffer's drive check answered on its worker (`crate::drive`,
/// `State::drive_on_worker`): the first frame after the worker's end takes the answer.
fn drive_checked(harness: &mut Harness<'_, State>) {
    assert!(writes_end(harness), "the drive check still runs after 10 s");
    harness.run_settled();
}

#[test]
fn keep_it_in_shows_on_an_ssd_and_puts_the_replay_buffer_there() {
    let scratch = Scratch::new("pages-keep-it-in");
    let mut settings = Settings::default();
    settings.recording.buffer_storage = BufferStorage::Memory;
    // The check runs on a worker, as in the app: the page asks it and takes its answer.
    let on_worker = |ui: &mut egui::Ui, state: &mut State| {
        state.drive_on_worker = true;
        draw(ui, state);
    };
    let display = Harness::builder().with_step_dt(super::DISPLAY_FRAME);
    let mut harness = build(display, &scratch, settings, AREA, on_worker);
    drive_checked(&mut harness);
    // The Replay buffer card's last row.
    let ram = harness.get_by_role_and_label(Role::RadioButton, "RAM");
    assert_eq!(ram.accesskit_node().toggled(), Some(Toggled::True), "the setting's choice");
    let short = rect_of(&harness, Role::Label, "Short clip length");
    let keep = rect_of(&harness, Role::Label, "Keep it in");
    assert!(keep.top() >= short.bottom(), "{keep:?} under {short:?}");
    // The card stays no taller than the Video card beside it, so the line under them stays
    // where it was without the row.
    let hdr = rect_of(&harness, Role::Label, "HDR");
    assert!(keep.bottom() <= hdr.bottom(), "{keep:?} above the Video card's end {hdr:?}");
    assert!(shows(&harness, "SSD leaves the RAM to the game."));
    let picture = ui_theme::test_support::shots::save(&mut harness, "settings-keep-it-in");
    assert!(picture.is_ok(), "{picture:?}");
    press(&mut harness, Role::RadioButton, "SSD");
    settle(&mut harness);
    assert_eq!(saved(&scratch).recording.buffer_storage, BufferStorage::Ssd);
    assert!(harness.state().link.reloads() >= 1, "the recorder takes it with a new session");
    search(&mut harness, "ssd");
    let found = harness.query_by_role_and_label(Role::RadioButton, "SSD");
    assert!(found.is_some(), "the search finds it");
}

#[test]
fn keep_it_in_is_absent_off_an_ssd_and_a_stored_ssd_choice_stays() {
    let scratch = Scratch::new("pages-keep-it-in-off-ssd");
    let mut settings = Settings::default();
    settings.recording.buffer_storage = BufferStorage::Ssd;
    let off_ssd = |ui: &mut egui::Ui, state: &mut State| {
        state.drive = |_| Err(std::io::ErrorKind::Unsupported.into());
        draw(ui, state);
    };
    let mut harness = build(Harness::builder(), &scratch, settings, AREA, off_ssd);
    assert!(harness.query_by_role_and_label(Role::Label, "Short clip length").is_some());
    assert!(harness.query_by_label("Keep it in").is_none(), "no row");
    assert!(harness.query_by_role_and_label(Role::RadioButton, "SSD").is_none());
    search(&mut harness, "ssd");
    let found = harness.query_by_role_and_label(Role::RadioButton, "SSD");
    assert!(found.is_none(), "nor does the search find it");
    let storage = harness.state().page().settings().recording.buffer_storage;
    assert_eq!(storage, BufferStorage::Ssd, "the stored choice stays; the recorder runs in RAM");
}

#[test]
fn audio_rows_are_off_until_turned_on_and_the_meter_runs_while_audio_shows() {
    let scratch = Scratch::new("pages-audio");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    let meters = |harness: &egui_kittest::Harness<'_, super::State>| {
        let sent = harness.state().link.sent.borrow();
        sent.iter().filter(|command| matches!(command, Command::MeterMicrophone { .. })).count()
    };
    assert_eq!(meters(&harness), 0, "no meter while Recording shows");
    show_page(&mut harness, Page::Audio);
    for name in ["Other apps", "Microphone"] {
        let switch = harness.get_by_role_and_label(Role::Switch, name);
        assert_eq!(switch.accesskit_node().toggled(), Some(Toggled::False), "{name} starts off");
    }
    let game = harness.get_by_role_and_label(Role::Switch, "Game sound");
    assert!(game.accesskit_node().is_disabled(), "the game's sound is always recorded");
    let first = meters(&harness);
    assert!(first >= 1, "Audio asks for the meter");
    // kittest's frames are a quarter second apart: past one renewal.
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a few frames")]
    let frames = (METER_RENEWAL / 0.25).ceil() as usize + 1;
    harness.run_steps(frames);
    assert!(meters(&harness) > first, "the lease is renewed while Audio shows");
    let level = MicLevel::from_peak(0.024);
    harness.state_mut().page_mut().on_notice(&Notice::MicLevel(level));
    press(&mut harness, Role::Switch, "Microphone");
    harness.run_settled();
    let meter = harness.get_by_role_and_label(Role::Meter, "Microphone level");
    let shown = meter.accesskit_node().numeric_value().map(f64::round);
    assert_eq!(shown, Some(f64::from(level.percent())), "the level in percent");
    assert!(shows(&harness, "Good level"));
    press(&mut harness, Role::Switch, "Other apps");
    settle(&mut harness);
    let audio = saved(&scratch).audio;
    assert!(audio.microphone && audio.system);
    show_page(&mut harness, Page::Recording);
    let left = meters(&harness);
    harness.run_steps(frames);
    assert_eq!(meters(&harness), left, "leaving Audio stops the asks");
}

#[test]
fn a_hotkey_takes_a_chord_and_a_taken_one_is_refused_naming_its_holder() {
    let scratch = Scratch::new("pages-keys");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    show_page(&mut harness, Page::Keys);
    assert!(shows(&harness, "The last 2 minutes."), "Save clip says what it keeps");
    assert!(shows(&harness, "Space") && shows(&harness, "Enter"), "the fixed keys show");
    harness.get_by_role_and_label(Role::Button, "Save clip").click();
    harness.run_settled();
    harness.key_press(Key::F9);
    harness.run_settled();
    let f8 = Hotkey::key(Keys::NONE, VK_F8);
    let hotkeys = &harness.state().page().settings().hotkeys;
    assert_eq!(hotkeys.binding(HotkeyAction::SaveClip), Some(f8), "kept");
    assert!(shows(&harness, "Start or stop recording already uses F9."), "names the holder");
    press(&mut harness, Role::Button, "Move F9 here");
    harness.run_settled();
    let hotkeys = &harness.state().page().settings().hotkeys;
    assert_eq!(hotkeys.binding(HotkeyAction::SaveClip), Some(Hotkey::key(Keys::NONE, VK_F9)));
    assert_eq!(hotkeys.binding(HotkeyAction::ToggleRecording), None, "the holder lets go");
    harness.get_by_role_and_label(Role::Button, "Bookmark").click();
    harness.run_settled();
    harness.key_press_modifiers(Modifiers::CTRL | Modifiers::SHIFT, Key::F8);
    harness.run_settled();
    let field = harness.get_by_role_and_label(Role::Button, "Save short clip");
    let at = field.rect().center();
    field.click();
    harness.run_settled();
    for pressed in [true, false] {
        let (button, modifiers) = (PointerButton::Extra1, Modifiers::NONE);
        harness.event(Event::PointerButton { pos: at, button, pressed, modifiers });
    }
    harness.run_settled();
    let short = harness.get_by_role_and_label(Role::Button, "Save short clip");
    assert_eq!(short.value().as_deref(), Some("Mouse\u{a0}4"), "a side button");
    settle(&mut harness);
    let chord = Hotkey::key(Keys::CTRL.union(Keys::SHIFT), VK_F8);
    let file = saved(&scratch).hotkeys;
    assert_eq!(file.binding(HotkeyAction::Bookmark), Some(chord));
    let short = file.binding(HotkeyAction::SaveShortClip).map(Hotkey::label);
    assert_eq!(short.as_deref(), Some("Mouse\u{a0}4"));
}

/// Storage with the fake picker answering `answer` to Change.
fn pick(answer: PickedFolder, scratch: &Scratch) -> egui_kittest::Harness<'static, super::State> {
    let mut harness = harness(scratch, Settings::default(), AREA);
    show_page(&mut harness, Page::Storage);
    harness.state().picker.answers.borrow_mut().push_back(answer);
    press(&mut harness, Role::Button, "Change the clips folder");
    harness.run_settled();
    harness
}

#[test]
fn change_opens_the_picker_in_the_folder_in_use_and_takes_the_folder_it_picks() {
    let scratch = Scratch::new("pages-picker");
    let folder = scratch.root().join("New clips");
    let mut harness = pick(PickedFolder::Chosen(folder.clone()), &scratch);
    let started = harness.state().picker.started_in.borrow().clone();
    assert_eq!(started, [scratch.paths().clips_dir().to_path_buf()], "starts in the folder in use");
    settle(&mut harness);
    assert_eq!(saved(&scratch).storage.clips_folder, Some(folder.clone()));
    assert!(shows(&harness, &folder.display().to_string()), "the row names the new folder");
    press(&mut harness, Role::Button, "Open the clips folder in Explorer");
    harness.run_settled();
    assert_eq!(harness.state().actions.last(), Some(&Action::OpenFolder(folder)));
}

#[test]
fn cancel_keeps_the_folder_and_a_folder_inside_onedrive_is_refused() {
    let scratch = Scratch::new("pages-picker-cancel");
    let harness = pick(PickedFolder::Cancelled, &scratch);
    assert_eq!(harness.state().page().revision(), 0, "Cancel changes nothing");
    let scratch = Scratch::new("pages-picker-onedrive");
    let inside = PathBuf::from(r"C:\Users\me\OneDrive - Contoso\Videos\Clips");
    let harness = pick(PickedFolder::Chosen(inside), &scratch);
    assert!(shows(&harness, InsideOneDrive::MESSAGE), "the refusal shows under the row");
    assert_eq!(harness.state().page().settings().storage.clips_folder, None);
}

#[test]
fn without_a_picker_a_typed_path_takes_a_new_clips_folder_and_escape_keeps_it() {
    let scratch = Scratch::new("pages-typed");
    let failed = || PickedFolder::Failed("no dialog".to_owned());
    let mut harness = pick(failed(), &scratch);
    let field = harness.get_by_role(Role::TextInput);
    field.focus();
    harness.run_settled();
    harness.key_press(Key::Escape);
    harness.run_settled();
    assert!(harness.query_by_role(Role::TextInput).is_none(), "Escape keeps the folder");
    assert_eq!(harness.state().page().revision(), 0);
    harness.state().picker.answers.borrow_mut().push_back(failed());
    press(&mut harness, Role::Button, "Change the clips folder");
    harness.run_settled();
    let typed = scratch.root().join("Typed clips");
    harness.get_by_role(Role::TextInput).focus();
    harness.run_settled();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
    harness.run_settled();
    harness.get_by_role(Role::TextInput).type_text(&typed.display().to_string());
    harness.run_settled();
    harness.key_press(Key::Enter);
    settle(&mut harness);
    assert_eq!(saved(&scratch).storage.clips_folder, Some(typed));
}

#[test]
fn the_space_rows_save_their_budgets_with_their_use_beside_them() {
    let scratch = Scratch::new("pages-space");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    harness.state_mut().page_mut().set_usage(&[bsp_store::library::view::GameUsage {
        game: bsp_model::game::GameId::new("cs2"),
        manual: bsp_store::library::view::KindUsage::default(),
        auto: bsp_store::library::view::KindUsage { count: 3, bytes: ByteSize::from_gib(38) },
        recording: bsp_store::library::view::KindUsage::default(),
        export: bsp_store::library::view::KindUsage::default(),
    }]);
    show_page(&mut harness, Page::Storage);
    assert!(super::writes_end(&harness), "the free space is read");
    harness.run_settled();
    let free = format!("{} free on this drive.", crate::logic::lists::size_words(super::FREE));
    assert_eq!(free, "612 GB free on this drive.", "the card's head");
    assert!(harness.query_by_role_and_label(Role::Label, &free).is_some(), "the folder's head");
    assert!(shows(&harness, "38 GB used"), "the use shows beside its budget");
    choose(&mut harness, "Auto clips up to", "200 GB");
    choose(&mut harness, "Delete old auto clips permanently", "After 30 days");
    assert!(shows(&harness, "Never removed"));
    settle(&mut harness);
    let storage = saved(&scratch).storage;
    assert_eq!(storage.auto_clip_budget, ByteSize::from_gib(200));
    assert_eq!(storage.max_age_days, Some(30));
}

#[test]
fn general_rows_save_and_about_opens_the_logs_and_the_settings_file() {
    let scratch = Scratch::new("pages-general");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    show_page(&mut harness, Page::General);
    press(&mut harness, Role::RadioButton, "Light");
    press(&mut harness, Role::RadioButton, "Whole clip");
    choose(&mut harness, "Sort", "Oldest first");
    press(&mut harness, Role::Switch, "Start with Windows");
    // The click lands in the next frame; the page changes only after it.
    harness.run_settled();
    show_page(&mut harness, Page::About);
    press(&mut harness, Role::Button, "Show the settings file");
    harness.run_settled();
    let file = scratch.paths().settings_file();
    assert_eq!(harness.state().actions.last(), Some(&Action::ShowFile(file)));
    press(&mut harness, Role::Button, "Open the log files");
    harness.run_settled();
    let logs = scratch.paths().logs_dir().unwrap();
    assert_eq!(harness.state().actions.last(), Some(&Action::OpenFolder(logs)));
    settle(&mut harness);
    let file = saved(&scratch);
    assert_eq!(file.general.theme, Theme::Light);
    assert!(file.general.start_with_windows);
    assert_eq!(file.library.hover_preview, HoverPreview::WholeClip);
    assert_eq!(file.library.sort, LibrarySort::OldestFirst);
}

/// General has no Activity card, and no About card since About is a page: About's Activity row
/// opens the log in a dialog with Copy all, Close has the focus, and Close, Escape and
/// `OpenSettings(Activity)` behave.
#[test]
fn abouts_activity_row_opens_the_log_in_a_dialog() {
    let scratch = Scratch::new("pages-activity");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    harness.state_mut().page_mut().log(crate::Level::Warning, "The recorder did not answer.");
    show_page(&mut harness, Page::General);
    assert!(harness.query_by_role_and_label(Role::Label, "Background events").is_none());
    for gone in ["About", "Log files", "Settings file"] {
        assert!(harness.query_by_role_and_label(Role::Label, gone).is_none(), "{gone} on General");
    }
    assert!(harness.query_by_role_and_label(Role::Button, "Open the activity log").is_none());
    show_page(&mut harness, Page::About);
    assert!(harness.query_by_role_and_label(Role::Heading, "Activity").is_none(), "closed");
    press(&mut harness, Role::Button, "Open the activity log");
    harness.run_settled();
    assert!(harness.query_by_role_and_label(Role::Heading, "Activity").is_some(), "open");
    assert!(shows(&harness, "The recorder did not answer."), "the entry");
    let close = harness.get_by_role_and_label(Role::Button, crate::ui::about::activity::CLOSE);
    assert!(close.accesskit_node().is_focused(), "Close has the focus");
    press(&mut harness, Role::Button, "Copy all");
    harness.step();
    let copied = harness.output().platform_output.commands.iter().any(|command| {
        matches!(command, egui::OutputCommand::CopyText(text) if text.contains("did not answer"))
    });
    assert!(copied, "Copy all puts the log on the clipboard");
    press(&mut harness, Role::Button, crate::ui::about::activity::CLOSE);
    harness.run_settled();
    assert!(harness.query_by_role_and_label(Role::Heading, "Activity").is_none(), "Close");
    show_page(&mut harness, Page::General);
    super::open(&mut harness, crate::Section::Activity);
    assert_eq!(harness.state().which, Page::About);
    assert!(harness.query_by_role_and_label(Role::Heading, "Activity").is_some(), "opened");
    harness.key_press(Key::Escape);
    harness.run_settled();
    assert!(harness.query_by_role_and_label(Role::Heading, "Activity").is_none(), "Escape");
    // A click on the veil beside the dialog closes it too; a click inside it does not.
    press(&mut harness, Role::Button, "Open the activity log");
    harness.run_settled();
    let heading = harness.get_by_role_and_label(Role::Heading, "Activity").rect();
    click(&mut harness, heading.center());
    assert!(harness.query_by_role_and_label(Role::Heading, "Activity").is_some(), "inside");
    click(&mut harness, egui::pos2(4.0, 4.0));
    assert!(harness.query_by_role_and_label(Role::Heading, "Activity").is_none(), "the veil");
}

/// A primary click at `pos` and the frames that take it.
fn click(harness: &mut egui_kittest::Harness<'_, super::State>, pos: egui::Pos2) {
    harness.event(Event::PointerMoved(pos));
    for pressed in [true, false] {
        let (button, modifiers) = (PointerButton::Primary, Modifiers::NONE);
        harness.event(Event::PointerButton { pos, button, pressed, modifiers });
    }
    harness.run_settled();
}

#[test]
fn an_add_ons_switch_is_saved_at_once_and_switching_to_what_is_saved_writes_nothing() {
    let scratch = Scratch::new("pages-addon");
    let mut harness = harness(&scratch, Settings::default(), vec2(1212.0, 900.0));
    let id = bsp_model::addon::AddonId::cloud_s3();
    harness.state_mut().page_mut().set_addon(id.clone(), true, 1.0);
    settle(&mut harness);
    assert!(saved(&scratch).addons.enabled(id.as_str()), "on, in the file");
    assert!(harness.state().page().settings().addons.enabled(id.as_str()));
    let modified = std::fs::metadata(scratch.paths().settings_file()).unwrap().modified().unwrap();
    harness.state_mut().page_mut().set_addon(id.clone(), true, 2.0);
    settle(&mut harness);
    let again = std::fs::metadata(scratch.paths().settings_file()).unwrap().modified().unwrap();
    assert_eq!(modified, again, "the same switch again changes nothing");
    harness.state_mut().page_mut().set_addon(id.clone(), false, 3.0);
    settle(&mut harness);
    assert!(!saved(&scratch).addons.enabled(id.as_str()), "off again");
}

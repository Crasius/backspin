//! Walkthroughs of the settings page with kittest, on the app's theme, at the size the app gives
//! a settings page (the S3 page's). With `BSP_SHOTS` set each state is also shot
//! (`ui_theme::test_support::shots`) as `share-<state>`.

use bsp_addon_kit::uploads::overview::{Overview, State as Moves};
use bsp_cloud::settings::{AfterUpload, TargetCheck};
use bsp_cloud::target::share::ShareLogin;
use bsp_i18n::{LANGUAGES, set_language, text};
use bsp_model::settings::Theme;
use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;
use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::clip_audit::{WINDOWS, audit};
use ui_theme::theme;

use super::page::Page;
use super::{Ask, Found, Model, Test, overviews};
use crate::settings::{Access, SharePlace};

type State = (Page, Model, Vec<Ask>);

/// The page of `model`, its ask of coming to it taken.
fn harness(model: Model, theme: Theme) -> Harness<'static, State> {
    let mut harness = opened(model, theme);
    harness.run();
    let asks = std::mem::take(&mut harness.state_mut().2);
    assert!(matches!(asks.as_slice(), [Ask::Opened]), "it wants its figures once: {asks:?}");
    harness
}

fn opened(model: Model, theme: Theme) -> Harness<'static, State> {
    let egui_theme = if theme == Theme::Light { egui::Theme::Light } else { egui::Theme::Dark };
    Harness::builder()
        .with_size(vec2(1212.0, 868.0))
        .with_theme(egui_theme)
        .with_context_setup(move |ctx| {
            ui_theme::test_support::install_with(ctx, theme);
            ui_widgets::install(ctx);
        })
        .build_ui_state(
            |ui, (page, model, asks): &mut State| {
                let frame = theme::palette(ui.ctx()).frame;
                ui.painter().rect_filled(ui.max_rect(), 0, frame);
                asks.extend(page.show(ui, model));
            },
            (Page::default(), model, Vec::new()),
        )
}

/// Scrolls the control named `label` (of `role`, when given) into the page and clicks it.
fn click(harness: &mut Harness<'_, State>, label: &str, role: Option<Role>) {
    match role {
        Some(role) => harness.get_by_role_and_label(role, label).scroll_to_me(),
        None => harness.get_by_label(label).scroll_to_me(),
    }
    harness.run();
    match role {
        Some(role) => harness.get_by_role_and_label(role, label).click(),
        None => harness.get_by_label(label).click(),
    }
    harness.run();
}

/// Types `text` into the field of `role` named `label`.
fn type_into(harness: &mut Harness<'_, State>, role: Role, label: &str, text: &str) {
    harness.get_by_role_and_label(role, label).click();
    harness.run();
    harness.get_by_role_and_label(role, label).type_text(text);
    harness.run();
}

fn shot(harness: &mut Harness<'_, State>, name: &str) {
    ui_theme::test_support::shots::save(harness, &format!("share-{name}")).unwrap();
}

/// A NAS folder reached with a saved login, whose test passed with the delete right.
fn set_up() -> Model {
    let place = SharePlace {
        folder: r"\\nas\clips\backspin".to_owned(),
        access: Access::Saved,
        after_upload: AfterUpload::Keep,
        last_check: Some(TargetCheck {
            at: WallTime::from_unix_millis(1_794_000_000_000),
            can_delete: true,
            stores_crc64nvme: true,
        }),
    };
    let mut model =
        Model { stored_user: Some(r"nas\clips".to_owned()), revision: 1, ..Model::default() };
    model.settings.place = Some(place);
    model.overview = overviews::idle();
    model.test = Some(Test::Passed(Found {
        can_delete: true,
        free: Some(ByteSize::from_bytes(1_830_000_000_000)),
    }));
    model
}

/// Off: the user types the folder, keeps Windows' sign-in and saves; the save asks for the
/// folder as typed without a login, and nothing else shows before a place is saved.
#[test]
fn a_folder_is_set_up_with_windows_sign_in() {
    let mut harness = harness(Model::default(), Theme::Dark);
    harness.run();
    assert!(harness.query_by_label("What moves").is_none(), "the rules wait for a place");
    assert!(harness.query_by_label("Password").is_none(), "Windows' sign-in needs none");
    harness.get_by_label_contains("Nothing moves until the test passed");
    shot(&mut harness, "off");
    type_into(&mut harness, Role::TextInput, "Folder", r"\\nas\clips");
    click(&mut harness, "Save and test", None);
    let asks = std::mem::take(&mut harness.state_mut().2);
    let [Ask::Save { place, login }] = asks.as_slice() else { panic!("{asks:?}") };
    assert_eq!((place.folder.as_str(), place.access), (r"\\nas\clips", Access::Windows));
    assert!(login.is_none() && place.last_check.is_none());
}

/// A folder that is no path holds the save back; the saved login asks for the user and the
/// masked password, which leaves the form with the save.
#[test]
fn a_saved_login_goes_masked_and_leaves_the_form_with_the_save() {
    let mut harness = harness(Model::default(), Theme::Dark);
    harness.run();
    type_into(&mut harness, Role::TextInput, "Folder", "nas");
    click(&mut harness, "Save and test", None);
    assert!(harness.state().2.is_empty(), "no save of a folder that is no path");
    harness.state_mut().0.form.folder = r"\\nas\clips".to_owned();
    click(&mut harness, "Sign in with", Some(Role::ComboBox));
    click(&mut harness, "User name and password", None);
    type_into(&mut harness, Role::TextInput, "User name", "clips");
    type_into(&mut harness, Role::PasswordInput, "Password", "hush");
    assert!(harness.query_by_label_contains("hush").is_none(), "the password shows as dots");
    shot(&mut harness, "login-dark");
    click(&mut harness, "Save and test", None);
    let asks = std::mem::take(&mut harness.state_mut().2);
    let [Ask::Save { place, login }] = asks.as_slice() else { panic!("{asks:?}") };
    assert_eq!(place.access, Access::Saved);
    assert_eq!(login.as_ref().map(ShareLogin::user), Some("clips"));
    assert!(harness.state().0.form.password.is_empty(), "the password left the form");
    assert!(!format!("{asks:?}").contains("hush"), "never in a log line");
}

/// Set up: the passed test says reachable, writable and the free space; "Test again" asks for
/// a test; a failed test says why the user can act on; the status says what waits.
#[test]
fn the_test_says_reachable_writable_and_free_space_and_failures_say_why() {
    let mut harness = harness(set_up(), Theme::Dark);
    harness.run();
    harness.get_by_label("Reachable and writable. 1.8 TB free.");
    shot(&mut harness, "set-up");
    click(&mut harness, "Test again", None);
    assert!(matches!(harness.state().2.as_slice(), [Ask::Test]));
    harness.state_mut().2.clear();
    harness.state_mut().1.test = Some(Test::Testing);
    harness.run();
    harness.get_by_label("Testing the folder…");
    let unreachable = r"The share \\nas\clips cannot be reached".to_owned();
    harness.state_mut().1.test = Some(Test::Failed(unreachable.into()));
    harness.state_mut().1.overview = Overview {
        state: Moves::Held("A game is running.".to_owned()),
        queued: Some(3),
        failed: Some(overviews::failed(1)),
        ..overviews::idle()
    };
    harness.run();
    harness.get_by_label_contains("The test failed: The share");
    harness.get_by_label("A game is running. Clips wait.");
    harness.get_by_label("In queue: 3");
    harness.get_by_label("1 clip could not be copied: The file is open in another program.");
    shot(&mut harness, "failed");
}

/// Working: the status says how far the copy is; the switch pauses the moves; the rules' cards
/// change the age and, after the question, set Remove.
#[test]
fn the_moves_pause_and_the_rules_set_age_and_remove() {
    let mut model = set_up();
    model.overview = overviews::going(1, 2);
    let mut harness = harness(model, Theme::Light);
    harness.run();
    harness.get_by_label("Copying clips, about 2 min left.");
    harness.get_by_label("On the share: 1,461");
    shot(&mut harness, "working-light");
    click(&mut harness, "Move clips", Some(Role::Switch));
    assert!(matches!(harness.state().2.as_slice(), [Ask::Pause(true)]));
    harness.state_mut().2.clear();
    click(&mut harness, "The video on this PC", Some(Role::ComboBox));
    click(&mut harness, "Remove from this PC", None);
    harness.get_by_label("Remove videos after a checked copy?");
    click(&mut harness, "Remove after the copy", None);
    let asks = std::mem::take(&mut harness.state_mut().2);
    let [Ask::Rules(rules)] = asks.as_slice() else { panic!("{asks:?}") };
    let place = rules.place.as_ref().unwrap();
    assert_eq!(place.after_upload, AfterUpload::Remove);
    assert_eq!(place.folder, r"\\nas\clips\backspin", "the rest of the settings stays");
}

#[test]
#[ignore = "shots: only writes the page's boards; run with BSP_SHOTS set and --ignored"]
fn every_state_is_shot_in_both_palettes() {
    for (name, overview, paused) in overviews::all() {
        for (theme, palette) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
            let model = Model { overview: overview.clone(), paused, ..set_up() };
            let mut page = harness(model, theme);
            page.run();
            shot(&mut page, &format!("uploads-{name}-{palette}"));
        }
    }
}

/// The German words are longer: every state holds them in each window of the audit.
#[test]
fn the_page_holds_its_german_words() {
    let [english, german, ..] = &LANGUAGES;
    set_language(german);
    let mut failed = set_up();
    failed.test = Some(Test::Failed(text!("missing.folder").into()));
    failed.settings.place.as_mut().unwrap().after_upload = AfterUpload::Remove;
    let mut findings = Vec::new();
    for (name, model) in [("off", Model::default()), ("set up", set_up()), ("failed", failed)] {
        let mut page = harness(model, Theme::Dark);
        page.run();
        findings.extend(audit(&mut page, name, &WINDOWS));
    }
    set_language(english);
    assert!(findings.is_empty(), "{}", findings.join("\n"));
}

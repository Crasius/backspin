//! Walkthroughs of the settings page with kittest, on the app's theme, at the size the app gives
//! a settings page (a 1440 by 900 window less the 228 px sidebar and the 32 px head). With
//! `BSP_SHOTS` set each state is also shot (`ui_theme::test_support::shots`) as `s3-<state>`.

use bsp_addon::message::status::{Activity, InFlight};
use bsp_cloud::TargetId;
use bsp_cloud::gate::WaitReason;
use bsp_cloud::settings::{
    AfterUpload, CloudTarget, LineMeasurement, S3Provider, S3Target, TargetCheck, TargetKind,
};
use bsp_i18n::{LANGUAGES, set_language};
use bsp_model::settings::Theme;
use bsp_model::time::WallTime;
use bsp_model::units::Bitrate;
use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable};
use ui_theme::test_support::clip_audit::{WINDOWS, audit};
use ui_theme::theme;

use super::page::Page;
use super::{Ask, Model, Restore, Test, preset, words};

pub(super) type State = (Page, Model, Vec<Ask>);

fn harness(model: Model) -> Harness<'static, State> {
    harness_in(model, Theme::Dark)
}

fn harness_in(model: Model, theme: Theme) -> Harness<'static, State> {
    harness_sized(model, theme, vec2(1212.0, 868.0))
}

pub(super) fn harness_sized(
    model: Model,
    theme: Theme,
    size: egui::Vec2,
) -> Harness<'static, State> {
    let egui_theme = if theme == Theme::Light { egui::Theme::Light } else { egui::Theme::Dark };
    Harness::builder()
        .with_size(size)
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
pub(super) fn click(harness: &mut Harness<'_, State>, label: &str, role: Option<Role>) {
    let node = match role {
        Some(role) => harness.get_by_role_and_label(role, label),
        None => harness.get_by_label(label),
    };
    node.scroll_to_me();
    harness.run();
    let node = match role {
        Some(role) => harness.get_by_role_and_label(role, label),
        None => harness.get_by_label(label),
    };
    node.click();
    harness.run();
}

pub(super) fn shot(harness: &mut Harness<'_, State>, name: &str) {
    ui_theme::test_support::shots::save(harness, &format!("s3-{name}")).unwrap();
}

/// A target set up on Backblaze B2 whose test passed with delete rights.
pub(super) fn set_up() -> Model {
    let target = CloudTarget {
        id: TargetId::new("main").unwrap(),
        name: "Backblaze B2".to_owned(),
        kind: TargetKind::S3(S3Target {
            provider: S3Provider::BackblazeB2,
            endpoint: "https://s3.us-west-004.backblazeb2.com".to_owned(),
            region: "us-west-004".to_owned(),
            bucket: "backspin".to_owned(),
            ..S3Target::default()
        }),
        after_upload: AfterUpload::Keep,
        last_check: Some(TargetCheck {
            at: WallTime::from_unix_millis(1_794_000_000_000),
            can_delete: true,
            stores_crc64nvme: true,
        }),
    };
    let mut model = Model { keys_stored: true, revision: 1, ..Model::default() };
    model.cloud.targets.push(target);
    model.cloud.network.measured = Some(LineMeasurement {
        at: WallTime::from_unix_millis(1_794_000_000_000),
        interface: 7,
        upload: Bitrate::from_mbps(38),
        download: None,
    });
    model.status.activity = Activity::Waiting;
    model
}

/// Types `text` into the text field named `label`.
fn type_into(harness: &mut Harness<'_, State>, label: &str, text: &str) {
    harness.get_by_role_and_label(Role::TextInput, label).click();
    harness.run();
    harness.get_by_role_and_label(Role::TextInput, label).type_text(text);
    harness.run();
}

/// Off: the user picks B2 and pastes the endpoint as B2's console shows it, without a scheme;
/// there is no Region row, the keys go masked, and "Save and test" asks to save the target
/// with the endpoint's region, `https://` and the typed keys.
#[test]
fn a_target_is_set_up_from_a_provider_and_saved_with_its_keys() {
    let mut harness = harness(Model::default());
    harness.run();
    assert!(harness.query_by_label("Bucket").is_none(), "only the provider before a pick");
    shot(&mut harness, "off");
    click(&mut harness, "Provider", Some(Role::ComboBox));
    click(&mut harness, "Backblaze B2", None);
    assert!(harness.query_by_label("Region").is_none(), "B2's endpoint names the region");
    // An endpoint off B2's pattern names no region: the row's line says so (painted, not a
    // node) and nothing can be saved, so no wrong region is.
    "s3.backblazeb2.com".clone_into(&mut harness.state_mut().0.form.place.endpoint);
    harness.run();
    assert_eq!(harness.state().0.form.place.region(), Err(preset::NO_REGION));
    harness.state_mut().0.form.place.endpoint.clear();
    type_into(&mut harness, "Endpoint", "s3.us-west-004.backblazeb2.com");
    harness.get_by_role_and_label(Role::TextInput, "Bucket").click();
    harness.run();
    harness.get_by_role_and_label(Role::TextInput, "Bucket").type_text("backspin");
    harness.get_by_role_and_label(Role::TextInput, "Access key id").click();
    harness.run();
    harness.get_by_role_and_label(Role::TextInput, "Access key id").type_text("0042");
    harness.get_by_role_and_label(Role::PasswordInput, "Secret key").click();
    harness.run();
    harness.get_by_role_and_label(Role::PasswordInput, "Secret key").type_text("hush");
    harness.run();
    assert!(harness.query_by_label_contains("hush").is_none(), "the key shows as dots");
    click(&mut harness, "Save and test", None);
    let asks = std::mem::take(&mut harness.state_mut().2);
    let [Ask::Save { target, keys }] = asks.as_slice() else { panic!("{asks:?}") };
    let TargetKind::S3(s3) = &target.kind;
    assert_eq!(s3.endpoint, "https://s3.us-west-004.backblazeb2.com");
    assert_eq!(s3.region, "us-west-004", "read from the endpoint");
    assert_eq!((s3.bucket.as_str(), s3.provider), ("backspin", S3Provider::BackblazeB2));
    assert!(keys.is_some(), "both keys were typed");
    assert!(harness.state().0.form.secret_key.is_empty(), "the key left the form");
}

/// The place rows of B2 (no Region) and of MinIO and Other S3-compatible (an optional Region,
/// empty is us-east-1), in both themes; a typed region of MinIO is the one saved.
#[test]
fn only_a_provider_without_a_pattern_asks_for_the_region() {
    for theme in [Theme::Dark, Theme::Light] {
        let tone = if theme == Theme::Light { "light" } else { "dark" };
        let mut harness = harness_in(Model { keys_stored: true, ..Model::default() }, theme);
        harness.run();
        click(&mut harness, "Provider", Some(Role::ComboBox));
        click(&mut harness, "Backblaze B2", None);
        type_into(&mut harness, "Endpoint", "s3.eu-central-003.backblazeb2.com");
        type_into(&mut harness, "Bucket", "backspin");
        assert!(harness.query_by_label("Region").is_none());
        shot(&mut harness, &format!("place-b2-{tone}"));
        click(&mut harness, "Provider", Some(Role::ComboBox));
        click(&mut harness, "Other S3-compatible", None);
        harness.get_by_role_and_label(Role::TextInput, "Region");
        shot(&mut harness, &format!("place-other-{tone}"));
        click(&mut harness, "Provider", Some(Role::ComboBox));
        click(&mut harness, "MinIO", None);
        type_into(&mut harness, "Region", "eu-1");
        click(&mut harness, "Save and test", None);
        let asks = std::mem::take(&mut harness.state_mut().2);
        let [Ask::Save { target, keys }] = asks.as_slice() else { panic!("{asks:?}") };
        let TargetKind::S3(s3) = &target.kind;
        assert_eq!((s3.provider, s3.region.as_str()), (S3Provider::MinIo, "eu-1"));
        assert!(keys.is_none(), "the stored keys stay");
    }
}

/// Set up: the passed test says what the key may, "Test again" asks for a test, the testing
/// state disables the button, and a failed test says why.
#[test]
fn the_test_says_the_keys_rights_and_runs_again_on_ask() {
    let mut harness = harness(set_up());
    harness.run();
    harness.get_by_label_contains("The key may delete");
    shot(&mut harness, "set-up");
    click(&mut harness, "Test again", None);
    assert!(matches!(harness.state().2.as_slice(), [Ask::Test]));
    harness.state_mut().1.test = Some(Test::Testing);
    harness.run();
    harness.get_by_label_contains("Testing the connection");
    shot(&mut harness, "testing");
    harness.state_mut().1.test = Some(Test::Failed("The bucket refused the keys.".into()));
    harness.run();
    harness.get_by_label_contains("The test failed: The bucket refused the keys.");
    shot(&mut harness, "test-failed");
}

/// The clips of the bucket come into the library with one click once the connection test passed; the
/// card says how far they are, how many came and why not all.
#[test]
fn the_clips_in_the_bucket_are_added_to_the_library_on_a_click() {
    let mut untested = set_up();
    untested.cloud.targets[0].last_check = None;
    let mut page = harness(untested);
    page.run();
    assert!(page.query_by_label("Add to library").is_none(), "nothing before the test passed");

    let mut page = harness(set_up());
    page.run();
    click(&mut page, "Add to library", None);
    assert!(matches!(page.state().2.as_slice(), [Ask::AddClips]));
    for (restore, line, name) in [
        (Restore::Reading, "Reading the bucket…", "reading"),
        (Restore::Clips { done: 64, total: 812 }, "64 of 812", "adding"),
        (Restore::Ended { added: 0, why: None }, "No clip was missing in this library.", "none"),
        (
            Restore::Ended { added: 812, why: None },
            "812 clips were added to this library.",
            "added",
        ),
        (
            Restore::Ended { added: 3, why: Some("The bucket refused the keys.".into()) },
            "Not every clip was added: The bucket refused the keys.",
            "failed",
        ),
    ] {
        let running = matches!(restore, Restore::Reading | Restore::Clips { .. });
        page.state_mut().1.restore = Some(restore);
        page.state_mut().2.clear();
        page.run();
        if running {
            page.get_by_role_and_label(Role::ProgressIndicator, line);
        } else {
            page.get_by_label_contains(line);
        }
        let disabled = page.get_by_label("Add to library").accesskit_node().is_disabled();
        assert_eq!(disabled, running, "{name}");
        shot(&mut page, &format!("restore-{name}"));
    }
}

/// The rules: an older age asks at once; Remove first explains, and only "Remove after upload"
/// sets it.
#[test]
fn remove_after_upload_is_explained_before_it_is_set() {
    let mut harness = harness(set_up());
    harness.run();
    click(&mut harness, "Older", None);
    let asks = std::mem::take(&mut harness.state_mut().2);
    let [Ask::Rules(rules)] = asks.as_slice() else { panic!("{asks:?}") };
    assert_eq!(rules.upload_after.count, 2);
    click(&mut harness, "The video on this PC", Some(Role::ComboBox));
    click(&mut harness, "Remove from this PC", None);
    assert!(harness.state().2.is_empty(), "nothing is set yet");
    harness.get_by_label_contains("the video is deleted from this PC to free the disk");
    shot(&mut harness, "remove-asked");
    click(&mut harness, "Remove after upload", None);
    let asks = std::mem::take(&mut harness.state_mut().2);
    let [Ask::Rules(rules)] = asks.as_slice() else { panic!("{asks:?}") };
    assert_eq!(rules.targets[0].after_upload, AfterUpload::Remove);
}

/// Regression: the Network group had to be opened and its controls stood
/// as a staircase. Now it is open on first show, the speed limit is off by default and a
/// measurement does not show as one, the steppers and unit dropdowns share their edges and
/// every control ends at the card's padding; "Test speed" asks for a test, and a typed line
/// speed is taken in Mbit/s and uploads wait while other traffic uses 20 % of it.
#[test]
fn the_network_group_is_open_and_its_controls_stand_in_one_column() {
    let mut harness = harness(set_up());
    harness.run();
    harness.get_by_role_and_label(Role::Label, "Your upload speed");
    assert!(harness.query_by_label("Upload at most").is_none(), "the limit shows as off");
    let model = &harness.state().1;
    let measured = words::measured(model.cloud.network.measured, &model.speed);
    assert!(measured.starts_with("38 Mbit/s to your bucket"), "{measured}");
    click(&mut harness, "Test speed", None);
    assert!(matches!(harness.state().2.as_slice(), [Ask::Measure]));
    harness.state_mut().2.clear();

    click(&mut harness, "Limit upload speed", Some(Role::Switch));
    let asks = std::mem::take(&mut harness.state_mut().2);
    let [Ask::Rules(rules)] = asks.as_slice() else { panic!("{asks:?}") };
    assert_eq!(rules.network.rate_limit, Some(Bitrate::from_mbps(50)), "not from the measurement");
    assert!(rules.network.by_hand.rate_limit);
    harness.state_mut().1.cloud = (**rules).clone();
    harness.run();
    harness.run();

    let rect = |harness: &Harness<'_, State>, label: &str| harness.get_by_label(label).rect();
    let (slower, lower) = (rect(&harness, "Slower"), rect(&harness, "Lower"));
    let (faster, higher) = (rect(&harness, "Faster"), rect(&harness, "Higher"));
    assert_eq!(
        (slower.left(), faster.right()),
        (lower.left(), higher.right()),
        "one stepper width"
    );
    let limit_unit = rect(&harness, "Upload speed limit unit");
    let busy_unit = rect(&harness, "Line speed unit");
    assert_eq!((limit_unit.left(), limit_unit.right()), (busy_unit.left(), busy_unit.right()));
    let right = limit_unit.right();
    for label in ["Limit upload speed", "Upload on metered connections"] {
        let switch = harness.get_by_role_and_label(Role::Switch, label).rect();
        assert!((switch.right() - right).abs() < 0.5, "{label} ends at {}", switch.right());
    }
    // The click above left the button running ("Testing…"): no model took it here.
    assert!((rect(&harness, "Testing…").right() - right).abs() < 0.5);

    let line = harness.get_by_role_and_label(Role::TextInput, "Line speed");
    line.click();
    harness.run();
    harness.get_by_role_and_label(Role::TextInput, "Line speed").type_text("500");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    let asks = std::mem::take(&mut harness.state_mut().2);
    let [Ask::Rules(rules)] = asks.as_slice() else { panic!("{asks:?}") };
    assert_eq!(rules.network.line, Some(Bitrate::from_mbps(500)));
    assert_eq!(rules.network.quiet_line, Bitrate::from_mbps(100), "busy above 20 % of it");

    click(&mut harness, "Set hours", None);
    let asks = std::mem::take(&mut harness.state_mut().2);
    let [Ask::Rules(rules)] = asks.as_slice() else { panic!("{asks:?}") };
    assert_eq!(rules.network.hours.len(), 1);
    harness.state_mut().1.cloud = (**rules).clone();
    harness.run();
    shot(&mut harness, "network");
}

/// A wait reason reads as its words in the status line; working shows the share done.
#[test]
fn the_status_says_the_wait_reason_and_the_upload_in_flight() {
    let mut harness = harness(set_up());
    let reason = WaitReason::Game;
    harness.state_mut().1.status.waits_for = Some(reason.text().to_owned());
    harness.state_mut().1.status.waiting = 3;
    harness.run();
    harness.get_by_label_contains(reason.text());
    shot(&mut harness, "wait-game");
    let status = &mut harness.state_mut().1.status;
    status.activity = Activity::Working;
    status.in_flight = Some(InFlight { clip: "01".to_owned(), done: 41, total: 100 });
    harness.run();
    harness.get_by_label_contains("Uploading a clip, 41 % done. 3 clips wait.");
    shot(&mut harness, "working");
}

#[test]
fn the_words_of_the_rates_and_the_test() {
    assert_eq!(words::mbit(Bitrate::from_kbps(4200)), "4.2 Mbit/s");
    let mut model = set_up();
    model.cloud.targets[0].last_check.as_mut().unwrap().can_delete = false;
    let (line, _) = words::test(&model).unwrap();
    assert!(line.contains("may not delete"), "{line}");
}

/// Regression: the page sat in a 640 px column at the left of a wide window and cut a field's hint.
/// At the smallest window, 1280 and 1920 px (less the 228 px sidebar) the page reaches its right
/// padding and takes two columns once each gets 520 px; from 1280 px up the Endpoint hint shows
/// whole; shot in both palettes as `s3-width-<window>-<palette>`.
#[test]
fn the_page_fills_the_window_and_shows_the_endpoint_hint_whole() {
    let hint = preset::preset(S3Provider::BackblazeB2).endpoint_hint;
    for window in [720.0_f32, 1280.0, 1920.0] {
        for (theme, name) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
            let mut model = set_up();
            let target = model.cloud.targets.first_mut().expect("set_up has a target");
            let TargetKind::S3(s3) = &mut target.kind;
            s3.endpoint.clear();
            let width = window - ui_theme::theme::tokens::SIDEBAR_WIDTH;
            let mut harness = harness_sized(model, theme, vec2(width, 868.0));
            harness.run();
            let status = harness.get_by_role_and_label(Role::Label, "Status").rect();
            let rules = harness.get_by_role_and_label(Role::Label, "What uploads").rect();
            let right = status.right().max(rules.right());
            assert!((right - (width - 8.0 - 20.0)).abs() <= 1.0, "{window}: ends at {right}");
            let two = (status.top() - rules.top()).abs() < 0.5;
            assert_eq!(two, width - 16.0 - 40.0 >= 2.0 * 520.0 + 24.0, "{window}");
            let field = harness.get_by_role_and_label(Role::TextInput, "Endpoint").rect();
            let whole = harness.output().shapes.iter().any(|clipped| {
                matches!(&clipped.shape, egui::epaint::Shape::Text(text)
                    if text.galley.text() == hint && text.galley.rows.len() == 1
                        && !text.galley.elided && text.galley.size().x <= field.width() + 0.5)
            });
            assert!(whole || window < 1280.0, "{window}: the Endpoint hint whole in {field:?}");
            shot(&mut harness, &format!("width-{window}-{name}"));
        }
    }
}

/// The German words are longer and still fit wherever the English ones do (the line speed's hint is
/// cut in both beside its field at 1280).
#[test]
fn the_page_holds_its_german_words() {
    let mut removes = set_up();
    removes.cloud.targets[0].after_upload = AfterUpload::Remove;
    removes.test = Some(Test::Passed { can_delete: false });
    let states = [("off", Model::default()), ("set up", set_up()), ("removes", removes)];
    let found_in = |language| {
        set_language(language);
        let audited = states.iter().flat_map(|(name, model)| {
            let mut page = harness(model.clone());
            page.run();
            audit(&mut page, name, &WINDOWS)
        });
        audited.collect::<Vec<_>>()
    };
    let [english, german] = &LANGUAGES;
    let translated = found_in(german);
    let source = found_in(english);
    assert!(translated.len() <= source.len(), "{}", translated.join("\n"));
}

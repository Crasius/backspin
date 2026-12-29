//! The page of the user's own bucket. With `BSP_SHOTS` set each state is also shot
//! (`ui_theme::test_support::shots`) as `s3-<state>`.

use backspin_contract::clip::Time;
use backspin_contract::storage::{
    Age, AgeUnit, Bringing, Brought, Check, Found, Speed, StorageOp, StorageState, Target,
};
use bsp_cloud::secret::S3Keys;
use bsp_cloud::settings::{
    AfterUpload, CloudSettings, CloudTarget, S3Provider, S3Target, TargetId, TargetKind,
};
use bsp_i18n::{LANGUAGES, set_language};
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui::{Vec2, vec2};
use egui_kittest::kittest::Queryable as _;
use ui_theme::test_support::clip_audit::{WINDOWS, audit};

use crate::bench::{Bench, Had, PAGE, Page, clear, click, goes, is_disabled, painted, type_into};
use crate::states;

const ID: &str = "s3-storage";

pub fn page_of(had: &Had, theme: Theme, size: Vec2) -> Page {
    Bench::open::<s3_storage::TheAddon>(ID, had, theme, size)
}

pub fn page(had: &Had) -> Page {
    page_of(had, Theme::Dark, PAGE)
}

pub fn shot(page: &mut Page, name: &str) {
    crate::bench::shot(page, &format!("s3-{name}"));
}

/// The settings of the program before the add-on.
fn cloud() -> CloudSettings {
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
        last_check: None,
    };
    CloudSettings { targets: vec![target], ..CloudSettings::default() }
}

fn had(cloud: &CloudSettings) -> Had {
    let speed = Speed {
        found: Some(Found { at: Time(1_794_000_000_000), upload: 38_000_000 }),
        ..Speed::default()
    };
    Had {
        before: Some(("cloud-s3", serde_json::to_string(cloud).unwrap())),
        old_secrets: Some(|keys| {
            let own = S3Keys::new("an id".to_owned(), "a key".to_owned()).unwrap();
            keys.store(&TargetId::new("main").unwrap(), &own).unwrap();
        }),
        state: StorageState { check: passed(), has_passed: true, speed, ..states::idle() },
        ..Had::default()
    }
}

const fn passed() -> Check {
    Check::Passed { can_delete: true, free: None }
}

/// A target set up on Backblaze B2 whose test passed with delete rights.
pub fn set_up() -> Had {
    had(&cloud())
}

/// The bucket and the keys its place names.
fn target(page: &Page) -> backspin_contract::storage::S3 {
    let Target::S3(own) = page.state().storage().target else { panic!("a bucket") };
    own
}

/// Off: the user picks B2 and pastes the endpoint as B2's console shows it, without a scheme;
/// there is no Region row, the keys go masked, and "Save and test" asks to save the target
/// with the endpoint's region, `https://` and the typed keys.
#[test]
fn a_target_is_set_up_from_a_provider_and_saved_with_its_keys() {
    let mut page = page(&Had::default());
    assert!(page.query_by_label("Bucket").is_none(), "only the provider before a pick");
    shot(&mut page, "off");
    click(&mut page, "Provider", Some(Role::ComboBox));
    click(&mut page, "Backblaze B2", None);
    assert!(page.query_by_label("Region").is_none(), "B2's endpoint names the region");
    // An endpoint off B2's pattern names no region: the row's line says so (painted, not a
    // node) and nothing can be saved, so no wrong region is.
    type_into(&mut page, Role::TextInput, "Endpoint", "s3.backblazeb2.com");
    assert!(painted(&page, "This endpoint names no region"));
    assert!(is_disabled(&page, "Save and test"));
    clear(&mut page, "Endpoint");
    type_into(&mut page, Role::TextInput, "Endpoint", "s3.us-west-004.backblazeb2.com");
    type_into(&mut page, Role::TextInput, "Bucket", "backspin");
    type_into(&mut page, Role::TextInput, "Access key id", "0042");
    type_into(&mut page, Role::PasswordInput, "Secret key", "hush");
    assert!(page.query_by_label_contains("hush").is_none(), "the key shows as dots");
    assert!(!page.state().is_set_up(), "nothing is saved before the click");
    click(&mut page, "Save and test", None);
    assert_eq!(page.state().asked(), [StorageOp::Check]);
    let own = target(&page);
    assert_eq!(own.endpoint, "https://s3.us-west-004.backblazeb2.com");
    assert_eq!(own.region, "us-west-004", "read from the endpoint");
    assert_eq!(own.bucket, "backspin");
    assert_eq!(page.state().storage().name, "Backblaze B2");
    let stage = &page.state().stage;
    assert!(stage.has_secret(ID, &own.key_id) && stage.has_secret(ID, &own.key));
    let left = page.get_by_role_and_label(Role::PasswordInput, "Secret key");
    assert_eq!(left.value().unwrap_or_default(), "", "the key left the form");
}

/// Regression: before a place was set up the app had no reason to give, and the page showed the
/// sign of a warning without words.
#[test]
fn a_page_without_a_place_says_so() {
    let nothing = || Had { state: StorageState::default(), ..Had::default() };
    page(&nothing()).get_by_label("No cloud target is set up.");
    crate::share::page(&nothing(), Theme::Dark).get_by_label("Set up where clips go to start.");
}

/// The place rows of B2 (no Region) and of MinIO and Other S3-compatible (an optional Region,
/// empty is us-east-1), in both themes; a typed region of MinIO is the one saved.
#[test]
fn only_a_provider_without_a_pattern_asks_for_the_region() {
    let secrets = vec![("key_id", "an id"), ("key", "a key")];
    let stored = Had { secrets, ..Had::default() };
    for theme in [Theme::Dark, Theme::Light] {
        let tone = if theme == Theme::Light { "light" } else { "dark" };
        let mut page = page_of(&stored, theme, PAGE);
        click(&mut page, "Provider", Some(Role::ComboBox));
        click(&mut page, "Backblaze B2", None);
        let endpoint = "s3.eu-central-003.backblazeb2.com";
        type_into(&mut page, Role::TextInput, "Endpoint", endpoint);
        type_into(&mut page, Role::TextInput, "Bucket", "backspin");
        assert!(page.query_by_label("Region").is_none());
        shot(&mut page, &format!("place-b2-{tone}"));
        click(&mut page, "Provider", Some(Role::ComboBox));
        click(&mut page, "Other S3-compatible", None);
        page.get_by_role_and_label(Role::TextInput, "Region");
        shot(&mut page, &format!("place-other-{tone}"));
        click(&mut page, "Provider", Some(Role::ComboBox));
        click(&mut page, "MinIO", None);
        type_into(&mut page, Role::TextInput, "Region", "eu-1");
        click(&mut page, "Save and test", None);
        assert_eq!(page.state().asked(), [StorageOp::Check], "the stored keys stay");
        assert_eq!(target(&page).region, "eu-1");
        assert_eq!(page.state().storage().name, "MinIO");
    }
}

/// Set up: the passed test says what the key may, "Test again" asks for a test, the testing
/// state disables the button, and a failed test says why.
#[test]
fn the_test_says_the_keys_rights_and_runs_again_on_ask() {
    let had = set_up();
    let mut page = page(&had);
    page.get_by_label_contains("The key may delete");
    shot(&mut page, "set-up");
    click(&mut page, "Test again", None);
    assert_eq!(page.state().asked(), [StorageOp::Check]);
    goes(&mut page, StorageState { check: Check::Running, ..had.state.clone() });
    page.get_by_label_contains("Testing the connection");
    shot(&mut page, "testing");
    page.state().stage.end_storage(&Ok(backspin_contract::Blob::default()));
    let failed = Check::Failed("The bucket refused the keys.".to_owned());
    goes(&mut page, StorageState { check: failed, ..had.state });
    page.get_by_label_contains("The test failed: The bucket refused the keys.");
    shot(&mut page, "test-failed");
}

/// The clips of the bucket come into the library with one click once the connection test passed; the
/// card says how far they are, how many came and why not all.
#[test]
fn the_clips_in_the_bucket_are_added_to_the_library_on_a_click() {
    let had = set_up();
    let untested = StorageState { check: Check::None, has_passed: false, ..had.state.clone() };
    let page_before = page(&Had { state: untested, ..had.clone() });
    assert!(
        page_before.query_by_label("Add to library").is_none(),
        "nothing before the test passed"
    );

    let mut page = page(&had);
    click(&mut page, "Add to library", None);
    assert_eq!(page.state().asked(), [StorageOp::BringBack]);
    let bringing = |done, total| StorageState {
        bringing: Some(Bringing { done, total }),
        ..had.state.clone()
    };
    let brought = |clips, because: &str| StorageState {
        brought: Some(Brought { clips, because: because.to_owned() }),
        ..had.state.clone()
    };
    for (state, line, name) in [
        (bringing(0, 0), "Reading the bucket…", "reading"),
        (bringing(64, 812), "64 of 812", "adding"),
        (brought(0, ""), "No clip was missing in this library.", "none"),
        (brought(812, ""), "812 clips were added to this library.", "added"),
        (
            brought(3, "The bucket refused the keys."),
            "Not every clip was added: The bucket refused the keys.",
            "failed",
        ),
    ] {
        let running = state.bringing.is_some();
        goes(&mut page, state);
        if running {
            page.get_by_role_and_label(Role::ProgressIndicator, line);
        } else {
            page.get_by_label_contains(line);
        }
        assert_eq!(is_disabled(&page, "Add to library"), running, "{name}");
        shot(&mut page, &format!("restore-{name}"));
    }
}

/// The rules: an older age asks at once; Remove first explains, and only "Remove after upload"
/// sets it.
#[test]
fn remove_after_upload_is_explained_before_it_is_set() {
    let mut page = page(&set_up());
    click(&mut page, "Older", None);
    let after = Age { count: 2, unit: AgeUnit::Months };
    assert_eq!(page.state().storage().rules.after, after);
    click(&mut page, "Younger", None);
    click(&mut page, "The video on this PC", Some(Role::ComboBox));
    click(&mut page, "Remove from this PC", None);
    assert!(!page.state().storage().rules.frees_space, "nothing is set yet");
    page.get_by_label_contains("the video is deleted from this PC to free the disk");
    shot(&mut page, "remove-asked");
    click(&mut page, "Remove after upload", None);
    assert!(page.state().storage().rules.frees_space);
}

/// Regression: the Network group had to be opened and its controls stood
/// as a staircase. Now it is open on first show, the speed limit is off by default and a
/// measurement does not show as one, the steppers and unit dropdowns share their edges and
/// every control ends at the card's padding; "Test speed" asks for a test, and a typed line
/// speed is taken in Mbit/s and uploads wait while other traffic uses 20 % of it.
#[test]
fn the_network_group_is_open_and_its_controls_stand_in_one_column() {
    let mut page = page(&set_up());
    page.get_by_role_and_label(Role::Label, "Your upload speed");
    assert!(page.query_by_label("Upload at most").is_none(), "the limit shows as off");
    assert!(painted(&page, "38 Mbit/s to your bucket; tested"));
    click(&mut page, "Test speed", None);
    assert_eq!(page.state().asked(), [StorageOp::Measure]);

    let line = |page: &Page| page.state().storage().line.expect("the user's line");
    click(&mut page, "Limit upload speed", Some(Role::Switch));
    assert_eq!(line(&page).most, Some(50_000_000), "not from the measurement");

    let rect = |page: &Page, label: &str| page.get_by_label(label).rect();
    let (slower, lower) = (rect(&page, "Slower"), rect(&page, "Lower"));
    let (faster, higher) = (rect(&page, "Faster"), rect(&page, "Higher"));
    assert_eq!(
        (slower.left(), faster.right()),
        (lower.left(), higher.right()),
        "one stepper width"
    );
    let limit_unit = rect(&page, "Upload speed limit unit");
    let busy_unit = rect(&page, "Line speed unit");
    assert_eq!((limit_unit.left(), limit_unit.right()), (busy_unit.left(), busy_unit.right()));
    let right = limit_unit.right();
    for label in ["Limit upload speed", "Upload on metered connections"] {
        let switch = page.get_by_role_and_label(Role::Switch, label).rect();
        assert!((switch.right() - right).abs() < 0.5, "{label} ends at {}", switch.right());
    }
    // The click above left the button running ("Testing…"): no engine took it here.
    assert!((rect(&page, "Testing…").right() - right).abs() < 0.5);

    type_into(&mut page, Role::TextInput, "Line speed", "500");
    page.key_press(egui::Key::Enter);
    page.run();
    assert_eq!(line(&page).speed, Some(500_000_000));

    click(&mut page, "Set hours", None);
    assert_eq!(line(&page).hours.len(), 1);
    shot(&mut page, "network");
}

#[test]
fn the_words_of_the_test() {
    let had = set_up();
    let check = Check::Passed { can_delete: false, free: None };
    let page = page(&Had { state: StorageState { check, ..had.state.clone() }, ..had });
    page.get_by_label_contains("may not delete");
}

/// Regression: the page sat in a 640 px column at the left of a wide window and cut a field's hint.
/// At the smallest window, 1280 and 1920 px (less the 228 px sidebar) the page reaches its right
/// padding and takes two columns once each gets 520 px; from 1280 px up the Endpoint hint shows
/// whole; shot in both palettes as `s3-width-<window>-<palette>`.
#[test]
fn the_page_fills_the_window_and_shows_the_endpoint_hint_whole() {
    let hint = "s3.eu-central-003.backblazeb2.com";
    for window in [720.0_f32, 1280.0, 1920.0] {
        for (theme, name) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
            let width = window - ui_theme::theme::tokens::SIDEBAR_WIDTH;
            let mut page = page_of(&set_up(), theme, vec2(width, 868.0));
            clear(&mut page, "Endpoint");
            page.get_by_role_and_label(Role::TextInput, "Endpoint").scroll_to_me();
            page.ctx.memory_mut(egui::Memory::stop_text_input);
            page.remove_cursor();
            page.run();
            let status = page.get_by_role_and_label(Role::Label, "Uploads").rect();
            let rules = page.get_by_role_and_label(Role::Label, "What uploads").rect();
            let right = status.right().max(rules.right());
            assert!((right - (width - 8.0 - 20.0)).abs() <= 1.0, "{window}: ends at {right}");
            let two = (status.top() - rules.top()).abs() < 0.5;
            assert_eq!(two, width - 16.0 - 40.0 >= 2.0 * 520.0 + 24.0, "{window}");
            let field = page.get_by_role_and_label(Role::TextInput, "Endpoint").rect();
            let whole = page.output().shapes.iter().any(|clipped| {
                matches!(&clipped.shape, egui::epaint::Shape::Text(text)
                    if text.galley.text() == hint && text.galley.rows.len() == 1
                        && !text.galley.elided && text.galley.size().x <= field.width() + 0.5)
            });
            assert!(whole || window < 1280.0, "{window}: the Endpoint hint whole in {field:?}");
            shot(&mut page, &format!("width-{window}-{name}"));
        }
    }
}

/// The German words are longer and still fit wherever the English ones do (the line speed's hint is
/// cut in both beside its field at 1280).
#[test]
fn the_page_holds_its_german_words() {
    let mut removes = cloud();
    removes.targets[0].after_upload = AfterUpload::Remove;
    let mut removes = had(&removes);
    removes.state.check = Check::Passed { can_delete: false, free: None };
    let states = [("off", Had::default()), ("set up", set_up()), ("removes", removes)];
    let found_in = |language| {
        set_language(language);
        let audited = states.iter().flat_map(|(name, had)| {
            let mut page = page(had);
            audit(&mut page, name, &WINDOWS)
        });
        audited.collect::<Vec<_>>()
    };
    let [english, german, ..] = &LANGUAGES;
    let translated = found_in(german);
    let source = found_in(english);
    assert!(translated.len() <= source.len(), "{}", translated.join("\n"));
}

//! The page of a folder of the user's network. With `BSP_SHOTS` set each state is also shot
//! (`ui_theme::test_support::shots`) as `share-<state>`.

use backspin_contract::storage::{Check, Doing, Folder, StorageOp, StorageState, Target};
use bsp_cloud::secret::Secret;
use bsp_i18n::{LANGUAGES, set_language};
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable as _;
use ui_theme::test_support::clip_audit::{WINDOWS, audit};

use crate::bench::{Bench, Had, PAGE, Page, clear, click, goes, type_into};
use crate::states;

const ID: &str = "network-share";

pub fn page(had: &Had, theme: Theme) -> Page {
    Bench::open::<network_share::TheAddon>(ID, had, theme, PAGE)
}

fn shot(page: &mut Page, name: &str) {
    crate::bench::shot(page, &format!("share-{name}"));
}

/// The settings of the program before the add-on: a NAS folder reached with a saved login.
fn before(after_upload: &str) -> String {
    let place = serde_json::json!({
        "folder": r"\\nas\clips\backspin",
        "access": "saved",
        "after_upload": after_upload,
    });
    serde_json::json!({ "place": place }).to_string()
}

/// A NAS folder reached with a saved login, whose test passed with the delete right.
fn set_up() -> Had {
    let check = Check::Passed { can_delete: true, free: Some(1_830_000_000_000) };
    Had {
        before: Some(("share", before("keep"))),
        old_secrets: Some(|keys| {
            let login = Secret::new("nas\\clips\nhush".to_owned());
            keys.store_secret("share", &login).unwrap();
        }),
        state: StorageState { check, ..states::idle() },
        ..Had::default()
    }
}

/// The folder clips go to.
fn folder(page: &Page) -> Folder {
    let Target::Folder(own) = page.state().storage().target else { panic!("a folder") };
    own
}

/// Off: the user types the folder, keeps Windows' sign-in and saves; the save asks for the
/// folder as typed without a login, and nothing else shows before a place is saved.
#[test]
fn a_folder_is_set_up_with_windows_sign_in() {
    let mut page = page(&Had::default(), Theme::Dark);
    assert!(page.query_by_label("What moves").is_none(), "the rules wait for a place");
    assert!(page.query_by_label("Password").is_none(), "Windows' sign-in needs none");
    page.get_by_label_contains("Nothing moves until the test passed");
    shot(&mut page, "off");
    type_into(&mut page, Role::TextInput, "Folder", r"\\nas\clips");
    click(&mut page, "Save and test", None);
    assert_eq!(page.state().asked(), [StorageOp::Check]);
    assert_eq!(folder(&page), Folder { path: r"\\nas\clips".to_owned(), ..Folder::default() });
}

/// A folder that is no path holds the save back; the saved login asks for the user and the
/// masked password, which leaves the form with the save.
#[test]
fn a_saved_login_goes_masked_and_leaves_the_form_with_the_save() {
    let mut page = page(&Had::default(), Theme::Dark);
    type_into(&mut page, Role::TextInput, "Folder", "nas");
    click(&mut page, "Save and test", None);
    assert!(page.state().asked().is_empty(), "no save of a folder that is no path");
    clear(&mut page, "Folder");
    type_into(&mut page, Role::TextInput, "Folder", r"\\nas\clips");
    click(&mut page, "Sign in with", Some(Role::ComboBox));
    click(&mut page, "User name and password", None);
    type_into(&mut page, Role::TextInput, "User name", "clips");
    type_into(&mut page, Role::PasswordInput, "Password", "hush");
    assert!(page.query_by_label_contains("hush").is_none(), "the password shows as dots");
    shot(&mut page, "login-dark");
    click(&mut page, "Save and test", None);
    assert_eq!(page.state().asked(), [StorageOp::Check]);
    let own = folder(&page);
    assert_eq!(own.user, "clips");
    assert!(page.state().stage.has_secret(ID, &own.password), "the app has the password");
    let field = page.get_by_role_and_label(Role::PasswordInput, "Password");
    assert_eq!(field.value().unwrap_or_default(), "", "the password left the form");
    assert!(!format!("{own:?}").contains("hush"), "never in a log line");
}

/// Set up: the passed test says reachable, writable and the free space; "Test again" asks for
/// a test; a failed test says why the user can act on; the status says what waits.
#[test]
fn the_test_says_reachable_writable_and_free_space_and_failures_say_why() {
    let had = set_up();
    let mut page = page(&had, Theme::Dark);
    page.get_by_label("Reachable and writable. 1.8 TB free.");
    shot(&mut page, "set-up");
    click(&mut page, "Test again", None);
    assert_eq!(page.state().asked(), [StorageOp::Check]);
    goes(&mut page, StorageState { check: Check::Running, ..had.state });
    page.get_by_label("Testing the folder…");
    page.state().stage.end_storage(&Ok(backspin_contract::Blob::default()));
    let failed = StorageState {
        check: Check::Failed(r"The share \\nas\clips cannot be reached".to_owned()),
        doing: Doing::Held,
        because: "A game is running.".to_owned(),
        waiting: Some(3),
        failed: Some(states::failed(1)),
        ..states::idle()
    };
    goes(&mut page, failed);
    page.get_by_label_contains("The test failed: The share");
    page.get_by_label("A game is running. Clips wait.");
    page.get_by_label("In queue: 3");
    page.get_by_label("1 clip could not be copied: The file is open in another program.");
    shot(&mut page, "failed");
}

/// Working: the status says how far the copy is; the switch pauses the moves; the rules' cards
/// change the age and, after the question, set Remove.
#[test]
fn the_moves_pause_and_the_rules_set_age_and_remove() {
    let had = set_up();
    let state = StorageState { check: had.state.check.clone(), ..states::going(1, 2) };
    let mut page = page(&Had { state, ..had }, Theme::Light);
    page.get_by_label("Copying clips, about 2 min left.");
    page.get_by_label("On the share: 1,461");
    shot(&mut page, "working-light");
    click(&mut page, "Move clips", Some(Role::Switch));
    assert_eq!(page.state().asked(), [StorageOp::Pause(true)]);
    click(&mut page, "The video on this PC", Some(Role::ComboBox));
    click(&mut page, "Remove from this PC", None);
    page.get_by_label("Remove videos after a checked copy?");
    click(&mut page, "Remove after the copy", None);
    assert!(page.state().storage().rules.frees_space);
    let kept = folder(&page).path;
    assert_eq!(kept, r"\\nas\clips\backspin", "the rest of the settings stays");
}

#[test]
#[ignore = "shots: only writes the page's boards; run with BSP_SHOTS set and --ignored"]
fn every_state_is_shot_in_both_palettes() {
    for (name, state) in states::all() {
        for (theme, palette) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
            let had = set_up();
            let state = StorageState { check: had.state.check.clone(), ..state.clone() };
            let mut page = page(&Had { state, ..had }, theme);
            shot(&mut page, &format!("uploads-{name}-{palette}"));
        }
    }
}

/// The German words are longer: every state holds them in each window of the audit.
#[test]
fn the_page_holds_its_german_words() {
    let [english, german, ..] = &LANGUAGES;
    set_language(german);
    let mut failed = Had { before: Some(("share", before("remove"))), ..set_up() };
    failed.state.check = Check::Failed("Gib den Ordner ein.".to_owned());
    let mut findings = Vec::new();
    for (name, had) in [("off", Had::default()), ("set up", set_up()), ("failed", failed)] {
        let mut page = page(&had, Theme::Dark);
        findings.extend(audit(&mut page, name, &WINDOWS));
    }
    set_language(english);
    assert!(findings.is_empty(), "{}", findings.join("\n"));
}

//! Walkthroughs of the Uploads card on the S3 page. With `BSP_SHOTS` set each state is also shot in
//! both palettes, and in one column in German, as `s3-uploads-<state>-<look>`.

use backspin_contract::storage::{StorageOp, StorageState};
use bsp_i18n::{LANGUAGES, set_language};
use bsp_model::settings::Theme;
use egui::accesskit::{Role, Toggled};
use egui::vec2;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use ui_theme::test_support::clip_audit::{WINDOWS, audit};

use crate::bench::{Had, PAGE, Page, click, goes};
use crate::s3::{page_of, set_up, shot};
use crate::states;

/// The page set up, while the clips go like `state`.
fn had(state: StorageState) -> Had {
    let own = set_up();
    let StorageState { check, has_passed, speed, .. } = own.state;
    Had { state: StorageState { check, has_passed, speed, ..state }, ..own }
}

fn page(state: StorageState) -> Page {
    page_of(&had(state), Theme::Dark, PAGE)
}

fn figures(page: &Page, said: [&str; 3]) {
    for label in said {
        page.get_by_label(label);
    }
}

/// What goes on reads from top to bottom: the line, the figures, how far all of it is in one bar, the
/// files beside videos; a figure nobody knows is no zero.
#[test]
fn the_card_says_what_goes_on() {
    let page_of = |name: &str| {
        let all = states::all().into_iter().find(|(state, _)| *state == name);
        page(all.expect("a state of the list").1)
    };
    let eight = page_of("eight");
    eight.get_by_label("Uploading clips, about 2 min left.");
    figures(&eight, ["Uploading: 8", "In queue: 1,240", "In your bucket: 1,461"]);
    eight.get_by_role_and_label(Role::ProgressIndicator, "3.2 of 12 GB, 740 Mbit/s");

    figures(
        &page_of("looking"),
        ["Uploading: 0", "In queue: \u{2013}", "In your bucket: \u{2013}"],
    );
    page_of("idle").get_by_label("Up to date.");
    assert!(page_of("idle").query_by_role(Role::ProgressIndicator).is_none(), "and small");
    page_of("by-hand")
        .get_by_label("Uploading clips, about 2 min left. The rest waits: A game is running.");
    let held = page_of("details-held");
    held.get_by_label("A game is running. Uploads wait.");
    let far = "Input data, titles and pictures: 135 of 1,461 clips";
    held.get_by_role_and_label(Role::ProgressIndicator, far);
    let paused = page_of("paused");
    paused.get_by_label("Uploads are paused.");
    paused.get_by_role_and_label(Role::ProgressIndicator, far);
    page_of("stopped").get_by_label("The bucket refused the keys.");

    let because = "No cloud target.".to_owned();
    let unset = page(StorageState { because, ..StorageState::default() });
    assert!(unset.query_by_label("Uploading: 0").is_none(), "nothing to count before a target");
}

/// A click shows in the same moment, before the control thread took it, and asks once.
#[test]
fn a_click_answers_at_once() {
    let had = had(StorageState { failed: Some(states::failed(2)), ..states::idle() });
    let state = had.state.clone();
    let mut page = page_of(&had, Theme::Dark, PAGE);
    page.get_by_label("2 clips could not be uploaded: The file is open in another program.");
    click(&mut page, "Try the clips again", Some(Role::Button));
    let button = page.get_by_label("Try the clips again");
    assert!(button.accesskit_node().is_disabled(), "it is taken");
    button.click();
    page.run();
    assert_eq!(page.state().asked(), [StorageOp::TryAgain]);
    goes(&mut page, StorageState { tries: 1, ..state.clone() });
    assert!(
        !page.get_by_label("Try the clips again").accesskit_node().is_disabled(),
        "it failed again"
    );

    let is_on = |page: &Page| {
        let switch = page.get_by_role_and_label(Role::Switch, "Upload clips");
        switch.accesskit_node().toggled() == Some(Toggled::True)
    };
    assert!(is_on(&page));
    click(&mut page, "Upload clips", Some(Role::Switch));
    page.run();
    assert!(!is_on(&page), "off before the model says so");
    assert_eq!(page.state().asked(), [StorageOp::Pause(true)]);
    goes(&mut page, StorageState { is_paused: true, ..state.clone() });
    goes(&mut page, state);
    assert!(is_on(&page), "the app can switch it too");
}

#[test]
#[ignore = "shots: only writes the card's pictures; run with BSP_SHOTS set and --ignored"]
fn every_state_is_shot_in_both_palettes() {
    let [english, german, ..] = &LANGUAGES;
    let looks = [
        (english, Theme::Dark, 1212.0, "dark"),
        (english, Theme::Light, 1212.0, "light"),
        (german, Theme::Dark, 492.0, "narrow-german"),
    ];
    for (language, theme, width, look) in looks {
        set_language(language);
        for (name, state) in states::all() {
            let mut page = page_of(&had(state), theme, vec2(width, 868.0));
            shot(&mut page, &format!("uploads-{name}-{look}"));
        }
    }
    set_language(english);
}

/// The German words are longer: every state holds them in each window of the audit. The line speed's
/// hint is cut in both languages (`s3`), so what counts is what the card adds to it.
#[test]
fn the_card_holds_its_german_words() {
    let [english, german, ..] = &LANGUAGES;
    set_language(german);
    let mut audited = states::all().into_iter().map(|(name, state)| {
        let found = audit(&mut page(state), "", &WINDOWS);
        (name, found)
    });
    let (_, idle) = audited.next().expect("the first is idle");
    let findings: Vec<_> = audited.filter(|(_, found)| *found != idle).collect();
    set_language(english);
    assert!(findings.is_empty(), "{findings:#?} beside {idle:#?}");
}

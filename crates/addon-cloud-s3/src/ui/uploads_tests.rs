//! Walkthroughs of the Uploads card on the S3 page. With `BSP_SHOTS` set each state is also shot in
//! both palettes, and in one column in German, as `s3-uploads-<state>-<look>`.

use bsp_addon_kit::uploads::overview::{Overview, State};
use bsp_i18n::{LANGUAGES, set_language};
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable};
use ui_theme::test_support::clip_audit::{WINDOWS, audit};

use super::overviews;
use super::tests::{State as Shown, click, harness_sized, set_up, shot};
use super::{Ask, Model};

fn page(overview: Overview, paused: bool) -> Harness<'static, Shown> {
    let model = Model { overview, paused, ..set_up() };
    let mut page = harness_sized(model, Theme::Dark, vec2(1212.0, 868.0));
    page.run();
    page
}

fn figures(page: &Harness<'_, Shown>, said: [&str; 3]) {
    for label in said {
        page.get_by_label(label);
    }
}

/// What goes on reads from top to bottom: the line, the figures, how far all of it is and each clip
/// in the order they started, the files beside videos; a figure nobody knows is no zero.
#[test]
fn the_card_says_what_goes_on() {
    let page_of = |name: &str| {
        let all = overviews::all().into_iter().find(|(state, ..)| *state == name);
        let (_, overview, paused) = all.expect("a state of the list");
        page(overview, paused)
    };
    let eight = page_of("eight");
    eight.get_by_label("Uploading clips, about 2 min left.");
    figures(&eight, ["Uploading: 8", "In queue: 1,240", "In your bucket: 1,461"]);
    eight.get_by_role_and_label(Role::ProgressIndicator, "3.2 of 12 GB, 740 Mbit/s");
    let tops = ["Ace on Mirage", "Triple kill", "Clip", "Match point"]
        .map(|title| eight.get_by_role_and_label(Role::ProgressIndicator, title).rect().top());
    assert!(tops.is_sorted(), "{tops:?}");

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

    let unset =
        Overview { state: State::NotReady("No cloud target.".to_owned()), ..Overview::default() };
    let unset = page(unset, false);
    assert!(unset.query_by_label("Uploading: 0").is_none(), "nothing to count before a target");
}

/// A click shows in the same moment, before the control thread took it, and asks once.
#[test]
fn a_click_answers_at_once() {
    let mut page =
        page(Overview { failed: Some(overviews::failed(2)), ..overviews::idle() }, false);
    page.get_by_label("2 clips could not be uploaded: The file is open in another program.");
    click(&mut page, "Try the clips again", Some(Role::Button));
    let button = page.get_by_label("Try the clips again");
    assert!(button.accesskit_node().is_disabled(), "it is taken");
    button.click();
    page.run();
    assert!(matches!(page.state().2.as_slice(), [Ask::TryAgain]), "{:?}", page.state().2);
    page.state_mut().1.overview.tries = 1;
    page.run();
    assert!(
        !page.get_by_label("Try the clips again").accesskit_node().is_disabled(),
        "it failed again"
    );

    page.state_mut().2.clear();
    let is_on = |page: &Harness<'_, Shown>| {
        let switch = page.get_by_role_and_label(Role::Switch, "Upload clips");
        switch.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
    };
    assert!(is_on(&page));
    click(&mut page, "Upload clips", Some(Role::Switch));
    page.run();
    assert!(!is_on(&page), "off before the model says so");
    assert!(matches!(page.state().2.as_slice(), [Ask::Pause(true)]));
    page.state_mut().1.paused = true;
    page.run();
    page.state_mut().1.paused = false;
    page.run();
    assert!(is_on(&page), "the app can switch it too");
}

#[test]
#[ignore = "shots: only writes the card's pictures; run with BSP_SHOTS set and --ignored"]
fn every_state_is_shot_in_both_palettes() {
    let [english, german] = &LANGUAGES;
    let looks = [
        (english, Theme::Dark, 1212.0, "dark"),
        (english, Theme::Light, 1212.0, "light"),
        (german, Theme::Dark, 492.0, "narrow-german"),
    ];
    for (language, theme, width, look) in looks {
        set_language(language);
        for (name, overview, paused) in overviews::all() {
            let model = Model { overview, paused, ..set_up() };
            let mut page = harness_sized(model, theme, vec2(width, 868.0));
            page.run();
            shot(&mut page, &format!("uploads-{name}-{look}"));
        }
    }
    set_language(english);
}

/// The German words are longer: every state holds them in each window of the audit. The line speed's
/// hint is cut in both languages (`tests`), so what counts is what the card adds to it.
#[test]
fn the_card_holds_its_german_words() {
    let [english, german] = &LANGUAGES;
    set_language(german);
    let mut audited = overviews::all().into_iter().map(|(name, overview, paused)| {
        let found = audit(&mut page(overview, paused), "", &WINDOWS);
        (name, found)
    });
    let (_, idle) = audited.next().expect("the first is idle");
    let findings: Vec<_> = audited.filter(|(_, found)| *found != idle).collect();
    set_language(english);
    assert!(findings.is_empty(), "{findings:#?} beside {idle:#?}");
}

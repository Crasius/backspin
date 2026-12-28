//! Walkthroughs of the settings page with kittest, on the app's theme, at the size the app gives
//! a settings page (the S3 page's). With `BSP_SHOTS` set each state is also shot in both palettes
//! (`ui_theme::test_support::shots`) as `cloud-<state>-<palette>`.

use bsp_addon_kit::uploads::measure::Run;
use bsp_addon_kit::uploads::overview::{Overview, State as Uploads};
use bsp_cloud::settings::{AfterUpload, TimeWindow, Weekdays};
use bsp_i18n::{LANGUAGES, set_language};
use bsp_model::settings::Theme;
use bsp_model::units::Bitrate;
use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable};
use ui_theme::test_support::clip_audit::{WINDOWS, audit};
use ui_theme::test_support::shots;
use ui_theme::theme;

use super::network_tests::MEASURED;
use super::page::Page;
use super::{Ask, Model, Room, Stand, overviews};
use crate::share::Quality;

pub(super) type State = (Page, Model, Vec<Ask>);

const GB: u64 = 1_000_000_000;

fn harness(model: Model, theme: Theme) -> Harness<'static, State> {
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

/// The page of `model` in the dark palette, its ask of coming to it taken.
pub(super) fn shown(model: &Model) -> Harness<'static, State> {
    let mut harness = harness(model.clone(), Theme::Dark);
    harness.run();
    assert_eq!(std::mem::take(&mut harness.state_mut().2), [Ask::Opened]);
    harness
}

/// What a click on the button `label` asks for, past the pointer's coming to the page.
pub(super) fn asked(harness: &mut Harness<'_, State>, label: &str) -> Vec<Ask> {
    harness.get_by_role_and_label(Role::Button, label).click();
    harness.run();
    let mut asks = std::mem::take(&mut harness.state_mut().2);
    asks.retain(|ask| *ask != Ask::Back);
    asks
}

/// What a click on the list entry `label` asks for.
fn asked_of(harness: &mut Harness<'_, State>, label: &str) -> Vec<Ask> {
    harness.get_by_label(label).click();
    harness.run();
    let mut asks = std::mem::take(&mut harness.state_mut().2);
    asks.retain(|ask| *ask != Ask::Back);
    asks
}

fn signed_in(stand: Stand) -> Model {
    Model { stand, email: Some("ada@example.com".to_owned()), ..Model::default() }
}

/// A plan of 250 GB with `used` of it.
fn running(used: u64, room: Room) -> Model {
    let mut model =
        signed_in(Stand::Running { payment_failed: false, used, limit: 250 * GB, room });
    model.overview = overviews::idle();
    model
}

/// Every state the page knows, by its name.
fn states() -> Vec<(&'static str, Model)> {
    let mut working = running(120 * GB, Room::Fits);
    working.overview = overviews::going(1, 3);
    let mut several = running(120 * GB, Room::Fits);
    several.overview = overviews::going(8, 12);
    several.settings.network.measured = Some(MEASURED);
    several.speed.local_now = MEASURED.at;
    let mut limited = several.clone();
    let network = &mut limited.settings.network;
    network.rate_limit = Some(Bitrate::from_mbps(50));
    network.line = Some(Bitrate::from_mbps(500));
    network.metered = true;
    network.hours = vec![TimeWindow { days: Weekdays::ALL, start: 22 * 60, end: 6 * 60 }];
    let mut testing = running(120 * GB, Room::Fits);
    testing.speed.run = Some(Run::Uploading { left: 6, rate: Some(Bitrate::from_mbps(84)) });
    let stopped = |room, queued| Model {
        overview: Overview {
            state: Uploads::Stopped("There is no room.".to_owned()),
            queued: Some(queued),
            ..overviews::idle()
        },
        ..running(249 * GB, room)
    };
    let (full, held) = (stopped(Room::Full, 4), stopped(Room::Held, 1));
    let mut unpaid = running(40 * GB, Room::Fits);
    if let Stand::Running { payment_failed, .. } = &mut unpaid.stand {
        *payment_failed = true;
    }
    let until = Some("Jan 18, 2027".to_owned());
    let ended = Some("Your sign-in ended. Sign in again to go on.".to_owned());
    let trouble = Some("no connection".to_owned());
    vec![
        ("signed-out", Model::default()),
        ("browser", Model { stand: Stand::Browser, ..Model::default() }),
        ("sign-in-ended", Model { note: ended, ..Model::default() }),
        ("unread", signed_in(Stand::Unread)),
        ("no-answer", Model { stand: Stand::Unread, trouble, ..Model::default() }),
        ("no-plan", signed_in(Stand::NoPlan)),
        ("running", working),
        ("several", several),
        ("limited", limited),
        ("testing", testing),
        ("links", Model { can_share: true, ..running(120 * GB, Room::Fits) }),
        ("almost-full", running(231 * GB, Room::Fits)),
        ("full", full),
        ("held", held),
        ("payment-failed", unpaid),
        ("plan-ended", signed_in(Stand::Ended { until, is_due: false })),
        ("adding", Model { adding: Some((250, 812)), ..running(120 * GB, Room::Fits) }),
        ("searching", Model { missing: 3, is_searching: true, ..running(120 * GB, Room::Fits) }),
        ("added", Model { added: Some(3), ..running(120 * GB, Room::Fits) }),
        ("missing", Model { missing: 3, ..running(120 * GB, Room::Fits) }),
        ("sign-out", Model { leaving: Some(12), ..running(120 * GB, Room::Fits) }),
    ]
}

/// The state `name` of [`states`].
pub(super) fn state(name: &str) -> Model {
    let found = states().into_iter().find(|(state, _)| *state == name);
    found.expect("a state of the list").1
}

/// Signed out there is one button and nothing else; while the browser is open one line says
/// that the page follows, and an ended sign-in says so above the same button.
#[test]
fn signed_out_one_button_starts_and_the_browser_finishes() {
    let mut page = shown(&Model::default());
    assert!(page.query_by_label("What uploads").is_none(), "nothing else yet");
    assert!(page.query_by_label("Sign out").is_none());
    assert_eq!(asked(&mut page, "Get started"), [Ask::Start]);

    let mut page = shown(&state("browser"));
    page.get_by_label("Finish in your browser. This page follows by itself.");
    assert_eq!(asked(&mut page, "Open again"), [Ask::OpenAgain]);

    let mut page = shown(&state("sign-in-ended"));
    page.get_by_label("Your sign-in ended. Sign in again to go on.");
    assert_eq!(asked(&mut page, "Get started"), [Ask::Start]);
}

/// Signed in without a plan the one thing to do is to choose one; a service that does not answer
/// is named, and the page says that it tries again.
#[test]
fn without_a_plan_the_page_leads_to_one() {
    let mut page = shown(&state("no-plan"));
    assert_eq!(asked(&mut page, "Open account page"), [Ask::AccountPage]);
    assert!(page.query_by_label("What uploads").is_none());

    let page = shown(&state("no-answer"));
    page.get_by_label(
        "Backspin Cloud did not answer: no connection. Backspin tries again by itself.",
    );
}

/// With a plan: the switch pauses, the space reads as text, the account's buttons lead to its
/// page, the rules set the age and, after the question, Remove.
#[test]
fn running_it_shows_the_space_and_takes_the_rules() {
    let mut page = shown(&state("running"));
    page.get_by_label("Uploading clips, about 2 min left.");
    page.get_by_label("In the cloud: 1,461");
    page.get_by_role_and_label(Role::ProgressIndicator, "120 GB of 250 GB used");
    assert_eq!(asked(&mut page, "Change plan"), [Ask::AccountPage]);
    assert_eq!(asked(&mut page, "Open account"), [Ask::AccountPage]);
    assert_eq!(asked(&mut page, "Sign out"), [Ask::SignOut]);
    page.get_by_role_and_label(Role::Switch, "Upload clips").click();
    page.run();
    assert_eq!(std::mem::take(&mut page.state_mut().2), [Ask::Pause(true)]);

    page.get_by_role_and_label(Role::ComboBox, "The video on this PC").click();
    page.run();
    page.get_by_label("Remove from this PC").click();
    page.run();
    page.get_by_label("Remove videos after a checked upload?");
    let asks = asked(&mut page, "Remove after upload");
    let [Ask::Rules(rules)] = asks.as_slice() else { panic!("{asks:?}") };
    assert_eq!(rules.after_upload, AfterUpload::Remove);
}

/// A plan with links has the choice of what they play; one without shows nothing of them.
#[test]
fn what_a_link_plays_is_picked_while_the_plan_includes_links() {
    let mut page = shown(&state("links"));
    page.get_by_label(super::words::plays(Quality::Original));
    page.get_by_role_and_label(Role::ComboBox, "Default quality").click();
    page.run();
    let asks = asked_of(&mut page, "Balanced");
    let [Ask::Rules(rules)] = asks.as_slice() else { panic!("{asks:?}") };
    assert_eq!(rules.link_quality, Quality::Balanced);
    assert!(shown(&state("running")).query_by_label("Default quality").is_none());
}

/// The one thing that is wrong with the space or the plan stands under the bar with the button
/// that helps; space held by unfinished uploads offers nothing to buy.
#[test]
fn what_is_wrong_is_said_once_with_what_helps() {
    let mut page = shown(&state("almost-full"));
    page.get_by_label("Almost full: 231 GB of 250 GB used.");
    assert_eq!(asked(&mut page, "Get more space"), [Ask::AccountPage]);

    let mut page = shown(&state("full"));
    page.get_by_label("Your storage is full. New clips stay on this PC.");
    page.get_by_label("Uploads wait for space.");
    page.get_by_label("In queue: 4");
    assert_eq!(asked(&mut page, "Get more space"), [Ask::AccountPage]);

    let page = shown(&state("held"));
    page.get_by_label(crate::target::HELD.source());
    assert!(page.query_by_label("Get more space").is_none(), "nothing to buy");

    let mut page = shown(&state("payment-failed"));
    page.get_by_label("Your last payment failed. Check it on your account page.");
    assert_eq!(asked(&mut page, "Check payment"), [Ask::AccountPage]);
}

/// An ended plan names the day until which the clips play and the way to keep them, and signing out asks first when clips
/// are only in the cloud.
#[test]
fn an_ended_plan_names_the_day_and_signing_out_asks() {
    let mut page = shown(&state("plan-ended"));
    page.get_by_label(
        "Your plan ended. Your clips play until Jan 18, 2027, then they are deleted from Backspin \
         Cloud. To keep them, use \u{201c}Move clips\u{2026}\u{201d} above.",
    );
    assert_eq!(asked(&mut page, "Open account page"), [Ask::AccountPage]);
    assert!(page.query_by_label("What uploads").is_none());

    let mut page = shown(&state("sign-out"));
    page.get_by_label("12 clips are only in Backspin Cloud. They play again after you sign in.");
    assert_eq!(asked(&mut page, "Stay signed in"), [Ask::Stay]);
    assert_eq!(asked(&mut page, "Sign out"), [Ask::SignOutNow]);
}

/// Clips this library does not have can be added with one click; while they come the page says how
/// far they are, and why some did not come.
#[test]
fn clips_missing_in_the_library_are_offered_and_counted_while_they_come() {
    let mut page = shown(&state("missing"));
    page.get_by_label("3 clips are not in this library");
    assert_eq!(asked(&mut page, "Add to library"), [Ask::AddClips]);
    let page = shown(&Model { not_added: Some("no connection".to_owned()), ..state("missing") });
    page.get_by_label("Not every clip was added: no connection. Backspin tries again by itself.");

    let page = shown(&state("adding"));
    page.get_by_label("Adding your clips to this library");
    page.get_by_role_and_label(Role::ProgressIndicator, "250 of 812");
    assert!(page.query_by_label("Add to library").is_none());
    // A click shows at once and takes no second one.
    let page = shown(&state("searching"));
    page.get_by_role_and_label(Role::ProgressIndicator, "Looking for clips in Backspin Cloud…");
    assert!(page.get_by_label("Add to library").accesskit_node().is_disabled());
    shown(&state("added")).get_by_label("3 clips were added to this library.");
    assert!(shown(&state("running")).query_by_label("Add to library").is_none());
}

/// The page tells when the pointer comes back to it, once for each time.
#[test]
fn the_pointer_that_comes_back_is_told_once() {
    let mut page = shown(&state("unread"));
    page.event(egui::Event::PointerMoved(egui::pos2(300.0, 300.0)));
    page.run();
    page.event(egui::Event::PointerMoved(egui::pos2(310.0, 300.0)));
    page.run();
    page.event(egui::Event::PointerGone);
    page.run();
    page.event(egui::Event::PointerMoved(egui::pos2(300.0, 300.0)));
    page.run();
    assert_eq!(page.state().2, [Ask::Back, Ask::Back]);
}

#[test]
#[ignore = "shots: only writes the page's boards; run with BSP_SHOTS set and --ignored"]
fn every_state_is_shot_in_both_palettes() {
    let uploads = overviews::all().into_iter().map(|(name, overview, is_paused)| {
        let model = Model { overview, is_paused, ..running(120 * GB, Room::Fits) };
        (format!("uploads-{name}"), model)
    });
    let states = states().into_iter().map(|(name, model)| (name.to_owned(), model));
    for (name, model) in states.chain(uploads) {
        for (theme, palette) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
            let mut page = harness(model.clone(), theme);
            page.run();
            shots::save(&mut page, &format!("cloud-{name}-{palette}")).unwrap();
        }
    }
}

/// The German words are longer: every state holds them in each window of the audit.
#[test]
fn the_page_holds_its_german_words() {
    let [english, german, ..] = &LANGUAGES;
    set_language(german);
    let mut findings = Vec::new();
    for (name, model) in states() {
        let mut page = shown(&model);
        findings.extend(audit(&mut page, name, &WINDOWS));
    }
    set_language(english);
    assert!(findings.is_empty(), "{}", findings.join("\n"));
}

//! The page of Backspin Cloud. The service is the test's: what it answers is what the page shows.
//! With `BSP_SHOTS` set each state is also shot in both palettes
//! (`ui_theme::test_support::shots`) as `cloud-<state>-<palette>`.

use std::cell::RefCell;
use std::rc::Rc;

use backspin_contract::op::{Fault, FaultKind, HttpReply, HttpRequest, Op, Target as Opens};
use backspin_contract::storage::{
    Begin, Bringing, Brought, Doing, Found, Quality, Rules, Speed, SpeedTest, StorageOp,
    StorageState,
};
use backspin_contract::{Blob, encode};
use bsp_cloud::secret::Secret;
use bsp_i18n::{LANGUAGES, set_language};
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::{Value, json};
use ui_theme::test_support::clip_audit::{WINDOWS, audit};

use crate::bench::{AT, Bench, Had, PAGE, Page, goes};
use crate::states;

pub const ID: &str = "backspin-cloud";
const GB: u64 = 1_000_000_000;
const ACCOUNT_PAGE: &str = "https://cloud.backspin-clips.com/account";

/// What the service says, which a test may change while the page stands.
#[derive(Clone)]
struct CloudAnswers(Rc<RefCell<Said>>);

struct Said {
    /// Why nothing gets through.
    trouble: Option<&'static str>,
    /// No call is answered.
    is_silent: bool,
    account: Value,
    room: Value,
    /// The bytes of uploads that ran out of time.
    ended: u64,
}

impl CloudAnswers {
    fn answer(&self, request: &HttpRequest) -> Option<Result<Blob, Fault>> {
        let said = self.0.borrow();
        if said.is_silent {
            return None;
        }
        if let Some(why) = said.trouble {
            let (kind, text) = (FaultKind::Unreachable, why.to_owned());
            return Some(Err(Fault { kind, text }));
        }
        let path = request.url.split("/api/v1/").nth(1)?;
        let (status, body) = match (request.method.as_str(), path) {
            (_, "account") => (200, said.account.clone()),
            (_, "storage") => (200, said.room.clone()),
            (_, "shares") => (200, json!({ "shares": [] })),
            ("POST", "storage/uploads") => {
                let problem = "tag:northbyte.sh,2026:storage/not-enough-space";
                let room = &said.room;
                let (used, limit) = (&room["usedBytes"], &room["limitBytes"]);
                (409, json!({ "type": problem, "usedBytes": used, "limitBytes": limit }))
            }
            ("GET", "storage/uploads") => {
                let id = "0197f0aa-0000-7000-8000-000000000001";
                (200, json!({ "uploads": [{ "id": id, "size": said.ended, "ended": true }] }))
            }
            other => panic!("the service has no {other:?}"),
        };
        let body = Blob(serde_json::to_vec(&body).unwrap());
        Some(Ok(Blob(encode(&HttpReply { status, headers: Vec::new(), body }))))
    }
}

/// How the page starts, and what happened before the picture.
#[derive(Clone)]
pub struct Stands {
    account: Value,
    room: Value,
    is_signed_in: bool,
    trouble: Option<&'static str>,
    is_silent: bool,
    /// The settings of the program before the add-on, beside its account.
    settings: Value,
    pub state: StorageState,
    then: Then,
}

/// What happens once the page stands.
#[derive(Clone, Copy, PartialEq)]
enum Then {
    Nothing,
    /// The user signs in; the browser is open.
    SignsIn,
    /// The service ends the sign-in.
    Ends,
    /// A clip does not fit; so many bytes of the space are held by uploads that ran out of time.
    IsFull(u64),
    /// The user wants the missing clips.
    Adds,
    /// They are all here.
    Added,
    /// The user signs out, and so many clips are only in the cloud.
    SignsOut(u32),
}

fn account(plan: &Value) -> Value {
    json!({ "email": "ada@example.com", "accountPage": ACCOUNT_PAGE, "plan": plan })
}

fn plan(status: &str, can_share: bool) -> Value {
    json!({ "gigabytes": 250, "status": status, "canShare": can_share })
}

fn signed_in(plan: &Value) -> Stands {
    Stands {
        account: account(plan),
        room: json!({ "usedBytes": 0, "limitBytes": null, "deletionAt": null }),
        is_signed_in: true,
        trouble: None,
        is_silent: false,
        settings: json!({}),
        state: StorageState::default(),
        then: Then::Nothing,
    }
}

fn signed_out() -> Stands {
    Stands { is_signed_in: false, ..signed_in(&Value::Null) }
}

/// A plan of 250 GB with `used` of it.
fn running(used: u64) -> Stands {
    Stands {
        room: json!({ "usedBytes": used, "limitBytes": 250 * GB, "deletionAt": null }),
        state: states::idle(),
        ..signed_in(&plan("Active", false))
    }
}

fn speed() -> Speed {
    Speed { found: Some(Found { at: AT, upload: 121_000_000 }), ..Speed::default() }
}

/// Every state the page knows, by its name.
fn all() -> Vec<(&'static str, Stands)> {
    let of = |state: StorageState| Stands { state, ..running(120 * GB) };
    let several = StorageState { speed: speed(), ..states::going(8, 12) };
    let network = json!({
        "rate_limit": 50_000_000, "by_hand": { "rate_limit": true },
        "line": 500_000_000, "metered": true,
        "hours": [{ "days": 127, "start": 22 * 60, "end": 6 * 60 }],
    });
    let test = Some(SpeedTest::Uploading { left: 6, rate: Some(84_000_000) });
    let testing = StorageState { speed: Speed { test, ..Speed::default() }, ..states::idle() };
    let stopped = |then, waiting| Stands {
        state: StorageState {
            doing: Doing::Stopped,
            because: "There is no room.".to_owned(),
            waiting: Some(waiting),
            ..states::idle()
        },
        then,
        ..running(249 * GB)
    };
    let ended = Stands {
        room: json!({ "usedBytes": GB, "limitBytes": null, "deletionAt": "2027-01-18T12:00:00Z" }),
        ..signed_in(&plan("Ended", false))
    };
    let missing = StorageState { missing: 3, ..states::idle() };
    let bringing = Some(Bringing { done: 250, total: 812 });
    let brought = Some(Brought { clips: 3, because: String::new() });
    vec![
        ("signed-out", signed_out()),
        ("browser", Stands { then: Then::SignsIn, ..signed_out() }),
        ("sign-in-ended", Stands { then: Then::Ends, ..signed_in(&Value::Null) }),
        ("unread", Stands { is_silent: true, ..signed_in(&Value::Null) }),
        ("no-answer", Stands { trouble: Some("no connection"), ..signed_in(&Value::Null) }),
        ("no-plan", signed_in(&Value::Null)),
        ("running", of(states::going(1, 3))),
        ("several", of(several.clone())),
        ("limited", Stands { settings: json!({ "network": network }), ..of(several) }),
        ("testing", of(testing)),
        ("links", Stands { account: account(&plan("Active", true)), ..running(120 * GB) }),
        ("almost-full", running(231 * GB)),
        ("full", stopped(Then::IsFull(0), 4)),
        ("held", stopped(Then::IsFull(9 * GB), 1)),
        (
            "payment-failed",
            Stands { account: account(&plan("PaymentFailed", false)), ..running(40 * GB) },
        ),
        ("plan-ended", ended),
        ("adding", of(StorageState { bringing, ..states::idle() })),
        ("searching", Stands { then: Then::Adds, ..of(missing.clone()) }),
        ("added", Stands { then: Then::Added, ..of(StorageState { brought, ..states::idle() }) }),
        ("missing", of(missing)),
        ("sign-out", Stands { then: Then::SignsOut(12), ..running(120 * GB) }),
    ]
}

/// The state `name` of [`all`].
pub fn state(name: &str) -> Stands {
    all().into_iter().find(|(own, _)| *own == name).expect("a state of the list").1
}

/// The page of `is` in the dark palette.
pub fn shown(is: &Stands) -> Page {
    let mut page = opened(is, Theme::Dark).0;
    let _before = asked_of(&mut page);
    page
}

fn opened(is: &Stands, theme: Theme) -> (Page, CloudAnswers) {
    let ended = if let Then::IsFull(ended) = is.then { ended } else { 0 };
    let said = Said {
        trouble: is.trouble,
        is_silent: is.is_silent,
        account: is.account.clone(),
        room: is.room.clone(),
        ended,
    };
    let service = CloudAnswers(Rc::new(RefCell::new(said)));
    let (own, waits) = (service.clone(), is.then == Then::SignsIn);
    let outside = move |op: &Op| match op {
        Op::Http(request) => own.answer(request),
        Op::SignIn(_) if waits => None,
        Op::SignIn(_) | Op::SignOut { .. } | Op::LeadOn { .. } => Some(Ok(Blob::default())),
        _ => None,
    };
    let mut settings = is.settings.clone();
    settings["account"] = json!("account-b5fc85e55755f9e0d030a10ab4429b6b");
    let had = Had {
        before: is.is_signed_in.then(|| ("backspin-cloud", settings.to_string())),
        old_secrets: is.is_signed_in.then_some(|keys| {
            let token = Secret::new("a token".to_owned());
            keys.store_secret("backspin-cloud.sign-in", &token).unwrap();
        }),
        outside: Some(Rc::new(outside)),
        state: is.state.clone(),
        ..Had::default()
    };
    let mut page = Bench::open::<backspin_cloud::TheAddon>(ID, &had, theme, PAGE);
    happens(&mut page, is.then);
    (page, service)
}

fn happens(page: &mut Page, then: Then) {
    match then {
        Then::Nothing => return,
        Then::SignsIn => press(page, "Get started"),
        Then::Ends => page.state().stage.set_secret(ID, "account", ""),
        Then::IsFull(_) => {
            let file = Begin {
                name: "a.mp4".to_owned(),
                bytes: 2 * GB,
                part_bytes: 8 << 20,
                is_test: false,
            };
            let args = Blob(encode(&(file,)));
            let begun = page.state().stage.call(ID, ("backspin.signs/1", "begin"), args);
            assert!(begun.unwrap().is_err(), "it does not fit");
        }
        Then::Adds => press(page, "Add to library"),
        Then::Added => {
            // Asked for while some were missing; by now none is.
            let is = page.state().stage.state_of(ID);
            goes(page, StorageState { missing: 3, brought: None, ..is.clone() });
            press(page, "Add to library");
            page.state().stage.end_storage(&Ok(Blob(encode(&3_u32))));
            goes(page, is);
        }
        Then::SignsOut(only) => {
            press(page, "Sign out");
            page.state().stage.end_storage(&Ok(Blob(encode(&only))));
        }
    }
    page.run();
}

/// What the user asked for on the page.
#[derive(Debug, PartialEq)]
enum Ask {
    Start,
    OpenAgain,
    AccountPage,
    SignOut,
    /// How many clips are nowhere else.
    OnlyThere,
    AddClips,
    Pause(bool),
    Measure,
    /// The service is asked for the account.
    Read,
}

/// What the page asked for since the last look.
fn asked_of(page: &mut Page) -> Vec<Ask> {
    page.run();
    let stage = &page.state().stage;
    let mut asks: Vec<_> = stage
        .went_out()
        .iter()
        .filter_map(|op| match op {
            Op::SignIn(_) => Some(Ask::Start),
            Op::OpenAgain { .. } => Some(Ask::OpenAgain),
            Op::SignOut { .. } => Some(Ask::SignOut),
            Op::Http(own) if own.url.ends_with("/account") => Some(Ask::Read),
            _ => None,
        })
        .collect();
    let opened = page.state().opened();
    asks.extend(opened.iter().filter_map(|target| match target {
        Opens::Url(address) if address == ACCOUNT_PAGE => Some(Ask::AccountPage),
        _ => None,
    }));
    asks.extend(page.state().asked().into_iter().filter_map(|op| match op {
        StorageOp::Pause(is_paused) => Some(Ask::Pause(is_paused)),
        StorageOp::OnlyThere => Some(Ask::OnlyThere),
        StorageOp::BringBack => Some(Ask::AddClips),
        StorageOp::Measure => Some(Ask::Measure),
        _ => None,
    }));
    asks
}

fn press(page: &mut Page, label: &str) {
    page.get_by_role_and_label(Role::Button, label).click();
    page.run();
}

/// What a click on the button `label` asks for.
fn asked(page: &mut Page, label: &str) -> Vec<Ask> {
    press(page, label);
    asked_of(page)
}

/// Signed out there is one button and nothing else; while the browser is open one line says
/// that the page follows, and an ended sign-in says so above the same button.
#[test]
fn signed_out_one_button_starts_and_the_browser_finishes() {
    let mut page = shown(&signed_out());
    assert!(page.query_by_label("What uploads").is_none(), "nothing else yet");
    assert!(page.query_by_label("Sign out").is_none());
    assert_eq!(asked(&mut page, "Get started")[0], Ask::Start);

    let mut page = shown(&state("browser"));
    page.get_by_label("Finish in your browser. This page follows by itself.");
    assert_eq!(asked(&mut page, "Open again"), [Ask::OpenAgain]);

    let mut page = shown(&state("sign-in-ended"));
    page.get_by_label("Your sign-in ended. Sign in again to go on.");
    assert_eq!(asked(&mut page, "Get started")[0], Ask::Start);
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
        "Backspin Cloud is not available right now: Reading the account: no connection. Backspin \
         tries again by itself.",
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
    assert_eq!(asked(&mut page, "Sign out"), [Ask::OnlyThere]);
    page.get_by_role_and_label(Role::Switch, "Upload clips").click();
    assert_eq!(asked_of(&mut page), [Ask::Pause(true)]);

    page.get_by_role_and_label(Role::ComboBox, "The video on this PC").click();
    page.run();
    page.get_by_label("Remove from this PC").click();
    page.run();
    page.get_by_label("Remove videos after a checked upload?");
    assert!(!page.state().storage().rules.frees_space);
    press(&mut page, "Remove after upload");
    assert_eq!(page.state().storage().rules, Rules { frees_space: true, ..Rules::default() });
}

/// A plan with links has the choice of what they play; one without shows nothing of them.
#[test]
fn what_a_link_plays_is_picked_while_the_plan_includes_links() {
    let mut page = shown(&state("links"));
    page.get_by_label(
        "Links play your clip as recorded, with your input overlay if it is on. Some older devices \
         may not play it.",
    );
    page.get_by_role_and_label(Role::ComboBox, "Default quality").click();
    page.run();
    page.get_by_label("Balanced").click();
    page.run();
    let kept = page.state().stage.saved(ID, "Sharing").unwrap();
    let kept: Value = backspin_contract::decode(&kept.0).unwrap();
    assert_eq!(kept["quality"], json!(Quality::Balanced));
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
    page.get_by_label(
        "Uploads that never finished hold the space this clip needs. Backspin clears them and \
         tries again within the hour.",
    );
    assert!(page.query_by_label("Get more space").is_none(), "nothing to buy");

    let mut page = shown(&state("payment-failed"));
    page.get_by_label("Your last payment failed. Check it on your account page.");
    assert_eq!(asked(&mut page, "Check payment"), [Ask::AccountPage]);
}

/// An ended plan names the day until which the clips play and the way to keep them, and signing out
/// asks first when clips are only in the cloud.
#[test]
fn an_ended_plan_names_the_day_and_signing_out_asks() {
    let mut page = shown(&state("plan-ended"));
    page.get_by_label(
        "Your plan ended. Your clips play until 2027-01-18 12:00, then they are deleted from \
         Backspin Cloud. To keep them, use \u{201c}Move clips\u{2026}\u{201d} above.",
    );
    assert_eq!(asked(&mut page, "Open account page"), [Ask::AccountPage]);
    assert!(page.query_by_label("What uploads").is_none());

    let mut page = shown(&state("sign-out"));
    page.get_by_label("12 clips are only in Backspin Cloud. They play again after you sign in.");
    assert_eq!(asked(&mut page, "Stay signed in"), []);
    page.get_by_role_and_label(Role::Button, "Open account");
    happens(&mut page, Then::SignsOut(12));
    assert!(asked(&mut page, "Sign out").contains(&Ask::SignOut));
    page.get_by_role_and_label(Role::Button, "Get started");
}

/// Clips this library does not have can be added with one click; while they come the page says how
/// far they are, and why some did not come.
#[test]
fn clips_missing_in_the_library_are_offered_and_counted_while_they_come() {
    let mut page = shown(&state("missing"));
    page.get_by_label("3 clips are not in this library");
    assert_eq!(asked(&mut page, "Add to library"), [Ask::AddClips]);
    let mut is = state("missing");
    is.state.brought = Some(Brought { clips: 0, because: "no connection".to_owned() });
    let page = shown(&is);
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

/// The page tells when the pointer comes back to it, once for each time: from the account's own
/// page the user may come back with another plan.
#[test]
fn the_pointer_that_comes_back_is_told_once() {
    let mut page = shown(&state("no-plan"));
    assert_eq!(asked(&mut page, "Open account page"), [Ask::AccountPage]);
    page.event(egui::Event::PointerGone);
    page.run();
    let _before = asked_of(&mut page);
    page.event(egui::Event::PointerMoved(egui::pos2(300.0, 300.0)));
    page.run();
    page.event(egui::Event::PointerMoved(egui::pos2(310.0, 300.0)));
    page.run();
    page.event(egui::Event::PointerGone);
    page.run();
    page.event(egui::Event::PointerMoved(egui::pos2(300.0, 300.0)));
    page.run();
    assert_eq!(asked_of(&mut page), [Ask::Read, Ask::Read]);
}

#[test]
#[ignore = "shots: only writes the page's boards; run with BSP_SHOTS set and --ignored"]
fn every_state_is_shot_in_both_palettes() {
    let uploads = states::all()
        .into_iter()
        .map(|(name, state)| (format!("uploads-{name}"), Stands { state, ..running(120 * GB) }));
    let all = all().into_iter().map(|(name, is)| (name.to_owned(), is));
    for (name, is) in all.chain(uploads) {
        for (theme, palette) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
            let mut page = opened(&is, theme).0;
            // Past the pointer that a click left there.
            page.event(egui::Event::PointerGone);
            page.run();
            crate::bench::shot(&mut page, &format!("cloud-{name}-{palette}"));
        }
    }
}

/// The German words are longer: every state holds them in each window of the audit.
#[test]
fn the_page_holds_its_german_words() {
    let [english, german, ..] = &LANGUAGES;
    let mut findings = Vec::new();
    for (name, is) in all().into_iter().filter(|(_, is)| is.then == Then::Nothing) {
        set_language(german);
        let mut page = opened(&is, Theme::Dark).0;
        findings.extend(audit(&mut page, name, &WINDOWS));
    }
    set_language(english);
    assert!(findings.is_empty(), "{}", findings.join("\n"));
}

use backspin::contract::op::{HttpRequest, Op};
use backspin::contract::place::{Place, Subject};
use backspin::contract::storage::{Plays, StorageOp, Target};
use backspin::test::{TestApp, clip};

use super::*;

const ACCOUNT: &str = r#"{"email":"Ada@Example.com ","accountPage":"https://cloud.backspin-clips.com/account",
    "plan":{"gigabytes":250,"status":"Active","canShare":true}}"#;
const ACCOUNT_PAGE: &str = "https://cloud.backspin-clips.com/account";
const ROOM: &str = r#"{"usedBytes":5000000000,"limitBytes":250000000000,"deletionAt":null}"#;
const NO_LINKS: &str = r#"{"shares":[]}"#;
const UPLOAD: &str = "0197f0aa-0000-7000-8000-000000000001";

/// One look at the account: the plan, its links and its space.
fn looks(app: &mut TestApp<Cloud>, links: &str) {
    app.answer_http(200, ACCOUNT);
    app.answer_http(200, links);
    app.answer_http(200, ROOM);
}

/// Signed in with a plan that runs.
fn signed_in() -> TestApp<Cloud> {
    TestApp::before(|app| {
        app.secret("account", "the token");
        looks(app, NO_LINKS);
    })
}

#[test]
fn the_sign_in_is_the_apps_and_opens_the_place() {
    let mut app = TestApp::<Cloud>::new();
    let own = app.storage().expect("it says what to do");
    assert_eq!(own.closed.as_deref(), Some("Sign in to Backspin Cloud to upload."));
    assert_eq!(own.target, Signed::default().into(), "nobody is signed in");
    // While the browser waits for the plan, and the look that follows.
    app.answer_http(200, ACCOUNT);
    looks(&mut app, NO_LINKS);
    let mut page = app.place(&Place::Settings, Subject::None);
    page.click("Get started");
    assert!(app.did().iter().any(|op| matches!(op, Op::SignIn(own) if own.secret == "account")));
    // The add-on names the token, the app puts it in.
    let bearer = ("Authorization".to_owned(), "Bearer {account}".to_owned());
    assert!(app.requests().iter().all(|own| own.headers.contains(&bearer)));
    assert_eq!(leads(&app), [None], "the plan runs: the browser stays where it is");
    assert_eq!(app.storage().unwrap().closed, None);
}

/// Where the browser went on to after a sign-in.
fn leads(app: &TestApp<Cloud>) -> Vec<Option<String>> {
    let leads = app.did().iter().filter_map(|op| match op {
        Op::LeadOn { page, .. } => Some(page.clone()),
        _ => None,
    });
    leads.collect()
}

/// While no plan runs the browser goes on to the account's page, which has the plans.
#[test]
fn without_a_plan_the_browser_goes_on_to_the_accounts_page() {
    let mut app = TestApp::<Cloud>::new();
    let account = format!(r#"{{"email":"ada@example.com","accountPage":"{ACCOUNT_PAGE}"}}"#);
    for answer in [&account, &account, r#"{"usedBytes":0}"#] {
        app.answer_http(200, answer);
    }
    app.place(&Place::Settings, Subject::None).click("Get started");
    assert_eq!(leads(&app), [Some(ACCOUNT_PAGE.to_owned())]);
}

#[test]
fn the_place_is_the_account_and_no_address_is_in_its_name() {
    let mut app = signed_in();
    let own = app.storage().unwrap();
    assert_eq!((own.closed, own.space.unwrap().used), (None, 5_000_000_000));
    let Target::Signed(signed) = own.target else { panic!() };
    assert_eq!(signed.account, name_of("ada@example.com"), "however it is typed");
    assert!(!signed.account.contains("ada"));
    let page = app.place(&Place::Settings, Subject::None);
    page.node("5 GB of 250 GB used");
    page.node("Ada@Example.com ");
}

/// What the app asks for one clip, as the service hears it.
#[test]
fn a_clip_goes_through_the_service() {
    let mut app = signed_in();
    app.answer_http(200, format!(r#"{{"id":"{UPLOAD}","partCount":2}}"#));
    let file =
        Begin { name: "CS2/Ace.mp4".into(), bytes: 9_000_000, part_bytes: 1, ..Begin::default() };
    let begun = app.other(Signs.begin(file)).unwrap();
    assert_eq!((begun.upload.as_str(), begun.parts), (UPLOAD, 2));
    assert_eq!(asked(&app).last().unwrap(), "POST storage/uploads");

    app.answer_http(200, r#"{"parts":[{"partNumber":2,"length":7,"url":"https://store/2"}]}"#);
    let which = WhichParts { upload: UPLOAD.into(), numbers: vec![2] };
    let parts = app.other(Signs.parts(which)).unwrap();
    assert_eq!((parts[0].number, parts[0].bytes), (2, 7));
    assert_eq!(asked(&app).last().unwrap(), &format!("POST storage/uploads/{UPLOAD}/part-urls"));

    let object = format!(r#"{{"id":"{UPLOAD}","name":"CS2/Ace.mp4","size":9000000,"etag":"e-2"}}"#);
    app.answer_http(200, object);
    app.answer_http(200, ROOM.replace("5000000000", "5009000000"));
    assert_eq!(app.other(Signs.finish(UPLOAD.into())).unwrap().etag, "e-2");
    let used = app.storage().unwrap().space.unwrap().used;
    assert_eq!(used, 5_009_000_000, "the service is asked what is used now");

    app.answer_http(404, "");
    let gone = app.other(Signs.read(UPLOAD.into())).unwrap_err();
    assert_eq!(gone.kind(), Some(FaultKind::Missing));
}

/// Thousands of clips that leave one after another do not each ask what is used now.
#[test]
fn files_that_go_one_after_another_share_the_reads_of_the_space() {
    let mut app = signed_in();
    let before = asked(&app).len();
    app.answer_http(204, "");
    app.answer_http(200, ROOM.replace("5000000000", "4000000000"));
    app.other(Signs.delete(UPLOAD.into())).unwrap();
    assert_eq!(app.storage().unwrap().space.unwrap().used, 4_000_000_000, "at once");
    for _ in 0..3 {
        app.answer_http(204, "");
        app.other(Signs.delete(UPLOAD.into())).unwrap();
    }
    app.answer_http(200, ROOM.replace("5000000000", "1000000000"));
    app.passes(secs(5));
    assert_eq!(app.storage().unwrap().space.unwrap().used, 1_000_000_000, "the last one counts");
    app.passes(secs(60));
    let asked = asked(&app).split_off(before);
    let reads = asked.iter().filter(|own| *own == "GET storage").count();
    assert_eq!((asked.len(), reads), (6, 2), "{asked:?}");
}

#[test]
fn without_a_plan_the_place_says_what_to_do() {
    let mut app = TestApp::<Cloud>::before(|app| {
        app.secret("account", "the token");
        let ended = ACCOUNT.replace("Active", "Ended");
        app.answer_http(200, ended);
        app.answer_http(200, r#"{"usedBytes":5,"deletionAt":"2027-01-18T12:00:00+00:00"}"#);
    });
    let own = app.storage().unwrap();
    assert_eq!(own.closed.as_deref(), Some("Choose a plan to upload."));
    assert_eq!(own.waits, "Waits: no plan");
    let page = app.place(&Place::Settings, Subject::None);
    assert!(page.sees("Your plan ended. Your clips play until 2027-01-18 12:00"));
}

fn copied(app: &TestApp<Cloud>) -> Vec<String> {
    let copied = app.did().iter().filter_map(|op| match op {
        Op::Copy(text) => Some(text.clone()),
        _ => None,
    });
    copied.collect()
}

fn asked(app: &TestApp<Cloud>) -> Vec<String> {
    let path = |url: &str| url.split("/api/v1/").nth(1).unwrap().to_owned();
    app.requests().iter().map(|own| format!("{} {}", own.method, path(&own.url))).collect()
}

const PAGE: &str = "https://cloud.backspin-clips.com/c/abc";

fn made(id: u8) -> String {
    format!(r#"{{"id":"0197f0aa-0000-7000-8000-00000000000{id}","url":"{PAGE}{id}"}}"#)
}

/// The links of the account: the one [`made`] with this number, for the file `video`.
fn list(id: u8, video: &str) -> String {
    let own = made(id).replace('}', &format!(r#","objectId":"{video}"}}"#));
    format!(r#"{{"shares":[{own}]}}"#)
}

/// What a link to a clip called `title` plays; its video can be read.
fn plays(title: &str) -> Plays {
    let in_english = Clip { title: title.into(), ..Clip::default() };
    Plays { is_reached: true, in_english, ..Plays::default() }
}

/// A link from its first copy to its end: a rename reaches the page with the next copy, an edited
/// clip is shared anew, and the place holds the files as long as the link lives.
#[test]
fn a_clip_has_one_link_and_the_place_holds_its_files() {
    let mut app = signed_in();
    let clip = app.clip(Clip { title: "Ace".into(), bytes: 9, ..clip("cs2") });
    let video = format!("video-{}", clip.0);
    app.links_play(clip, plays("Ace"));
    assert_eq!(app.entries([clip]), ["Share link"]);
    app.answer_http(200, made(1));
    looks(&mut app, &list(1, &video));
    app.pick_entry("Balanced", [clip]);
    assert_eq!(copied(&app), [format!("{PAGE}1")]);
    assert_eq!(app.storage().unwrap().keeps, std::slice::from_ref(&video));
    let hint = "Shared: anyone with the link can watch it";
    assert_eq!(app.card(clip).unwrap().badges[0].hint, hint);
    assert_eq!(app.entries([clip]), ["Copy link", "Stop sharing"]);

    let calls = asked(&app).len();
    app.pick_entry("Copy link", [clip]);
    assert_eq!(asked(&app).len(), calls, "the page has the words already");
    app.links_play(clip, plays("Another"));
    app.answer_http(200, made(1));
    app.pick_entry("Copy link", [clip]);
    assert_eq!(copied(&app).len(), 3);
    assert_eq!(asked(&app).last().unwrap(), "POST shares");

    // Another add-on draws over the clip now: the link still plays, and a new one is offered last.
    app.links_play(clip, Plays { layers: "keys".into(), ..plays("Another") });
    assert_eq!(app.entries([clip]), ["Copy link", "Stop sharing", "Share again"]);

    app.changes(clip, |clip| clip.bytes = 5);
    assert_eq!(app.entries([clip]), ["Share link", "Stop sharing"], "it is another video now");

    // Deleting the clip there ends its link first.
    app.answer_http(204, "");
    app.answer_http(404, "");
    let gone = app.other(Signs.delete(video)).unwrap_err();
    assert_eq!(gone.kind(), Some(FaultKind::Missing));
    let ended = "DELETE shares/0197f0aa-0000-7000-8000-000000000001".to_owned();
    assert!(asked(&app).contains(&ended), "{:?}", asked(&app));
    assert_eq!(app.storage().unwrap().keeps, Vec::<String>::new());
    assert_eq!(app.entries([clip]), ["Share link"]);
}

/// Regression (a deleted clip stayed public): a link that plays a file of its own is found by its
/// clip. One the service cannot end stays known, and the app hears that the copy has to stay.
#[test]
fn a_clips_link_ends_before_its_copy_whatever_it_plays() {
    let mut app = signed_in();
    let clip = app.clip(clip("cs2"));
    app.links_play(clip, plays("Ace"));
    app.answer_http(200, made(1));
    looks(&mut app, &list(1, &format!("video-{}", clip.0)));
    app.pick_entry("Balanced", [clip]);

    app.answer_http(503, "");
    let why = app.other(Signs.unshare(clip, "its copy".into())).unwrap_err();
    assert!(why.to_string().starts_with("The link still works"), "{why}");
    assert_eq!(app.entries([clip]), ["Copy link", "Stop sharing"]);
    app.answer_http(204, "");
    app.other(Signs.unshare(clip, "its copy".into())).unwrap();
    assert_eq!(asked(&app).last().unwrap(), "DELETE shares/0197f0aa-0000-7000-8000-000000000001");
    assert_eq!(app.entries([clip]), ["Share link"]);
    let calls = asked(&app).len();
    app.other(Signs.unshare(clip, "its copy".into())).unwrap();
    assert_eq!(asked(&app).len(), calls, "a clip without a link asks nothing");
}

/// Signed in with a clip that is shared by the link [`made`] with the number 1.
fn with_a_link() -> (TestApp<Cloud>, ClipId) {
    let mut app = signed_in();
    let clip = app.clip(clip("cs2"));
    app.links_play(clip, plays("Ace"));
    app.answer_http(200, made(1));
    looks(&mut app, &list(1, &format!("video-{}", clip.0)));
    app.pick_entry("Balanced", [clip]);
    (app, clip)
}

/// Holds up the calls of the service that ask `method` for `path`.
fn holds_up(app: &mut TestApp<Cloud>, method: &'static str, path: &'static str) {
    let is_it = move |own: &HttpRequest| own.method == method && own.url.ends_with(path);
    app.holds_up(move |op| matches!(op, Op::Http(own) if is_it(own)));
}

/// Regression ("Copy link" after "Stop sharing"): the service's list of links was asked for before the
/// link ended and came after it, and the clip was shared again until the next list.
#[test]
fn a_list_from_before_a_link_ended_does_not_bring_it_back() {
    let (mut app, clip) = with_a_link();
    holds_up(&mut app, "GET", "/shares");
    app.answer_http(200, ACCOUNT);
    // The next round.
    app.passes(mins(15));
    app.answer_http(204, "");
    app.pick_entry("Stop sharing", [clip]);
    assert_eq!(app.entries([clip]), ["Share link"]);

    app.answer_http(200, list(1, &format!("video-{}", clip.0)));
    app.goes_on();
    assert_eq!(app.storage().unwrap().keeps, Vec::<String>::new(), "no link plays the file");
    assert_eq!(app.entries([clip]), ["Share link"]);
}

/// The same with the answer to a rename, which "Copy link" tells the service first.
#[test]
fn an_answer_from_before_a_link_ended_does_not_bring_it_back() {
    let (mut app, clip) = with_a_link();
    holds_up(&mut app, "POST", "/shares");
    app.links_play(clip, plays("Another"));
    app.pick_entry("Copy link", [clip]);
    app.answer_http(204, "");
    looks(&mut app, NO_LINKS);
    app.pick_entry("Stop sharing", [clip]);

    let before = copied(&app).len();
    app.answer_http(200, made(1));
    app.goes_on();
    assert_eq!(app.entries([clip]), ["Share link"]);
    assert_eq!(app.failed(), ["This clip has no link."]);
    assert_eq!(copied(&app).len(), before, "nobody gets an address that plays nothing");
}

/// Regression: a read of the account that was on its way brought back what the sign-out took, the
/// user's address among it.
#[test]
fn an_answer_from_before_the_sign_out_brings_nothing_back() {
    let mut app = signed_in();
    holds_up(&mut app, "GET", "/storage");
    app.answer_http(200, ACCOUNT);
    app.answer_http(200, NO_LINKS);
    app.passes(mins(15));
    // The service hears of the sign-out after it.
    app.holds_up(|op| matches!(op, Op::SignOut { .. }));
    app.place(&Place::Settings, Subject::None).click("Sign out");

    app.answer_http(200, ROOM);
    app.goes_on();
    let known = app.saved::<Known>("Known").expect("it is kept");
    assert_eq!((known.account, known.seen), (name_of("ada@example.com"), None));
}

/// A link the service refuses leaves nothing behind, and the app hears that its files can go.
#[test]
fn a_link_that_does_not_come_to_be_gives_its_files_up() {
    let mut app = signed_in();
    let clip = app.clip(clip("cs2"));
    app.links_play(clip, plays("Ace"));
    app.answer_http(403, r#"{"type":"tag:northbyte.sh,2026:sharing-not-allowed"}"#);
    app.answer_http(200, ACCOUNT.replace("true", "false"));
    app.answer_http(200, ROOM);
    app.pick_entry("Small", [clip]);
    let said = "Your plan does not include sharing links. No link was made.";
    assert!(app.failed()[0].contains(said), "{:?}", app.failed());
    let discarded =
        |op: &Op| matches!(op, Op::Storage(StorageOp::Discard(files)) if files.len() == 1);
    assert!(app.did().iter().any(discarded));
    assert_eq!((copied(&app), app.storage().unwrap().keeps), (Vec::new(), Vec::new()));
    assert_eq!(app.entries([clip]), Vec::<String>::new(), "the plan has no links");
}

/// While a link is made the clip's card names the step and its menu stops it.
#[test]
fn a_link_that_is_being_made_shows_its_step_and_can_be_stopped() {
    let mut app = signed_in();
    let clip = app.clip(clip("cs2"));
    app.links_play(clip, plays("Ace"));
    app.holds_up(|op| matches!(op, Op::Storage(StorageOp::Publish { .. })));
    app.pick_entry("Share link", [clip]);
    assert_eq!(app.card(clip).unwrap().badges[0].text, "Sharing");
    assert_eq!(app.entries([clip]), ["Stop making the link"]);
    app.pick_entry("Stop making the link", [clip]);
    assert_eq!(app.entries([clip]), ["Share link"]);
    assert!(app.card(clip).is_none_or(|card| card.badges.is_empty()));
    app.assert_no_failure();
}

/// Regression ("No link was made." while it worked): the user stops the link when the service was
/// asked for it already. Its answer decides, and where that was lost the service's list.
#[test]
fn a_link_the_service_may_have_made_is_ended_before_anybody_says_so() {
    let is_said = |app: &TestApp<Cloud>| {
        app.did()
            .iter()
            .any(|op| matches!(op, Op::Tell { text, .. } if text == "No link was made."))
    };
    for is_lost in [false, true] {
        let mut app = signed_in();
        let clip = app.clip(clip("cs2"));
        app.links_play(clip, plays("Ace"));
        app.holds_up(|op| matches!(op, Op::Http(own) if own.url.ends_with("/shares")));
        app.pick_entry("Share link", [clip]);
        app.pick_entry("Stop making the link", [clip]);
        assert_eq!(app.entries([clip]), Vec::<String>::new());
        assert!(!is_said(&app), "nobody knows yet");
        let is_busy = app.other(Signs.unshare(clip, "its copy".into())).unwrap_err();
        assert_eq!(is_busy.kind(), Some(FaultKind::Busy), "the copy waits for it too");

        let video = format!("video-{}", clip.0);
        if is_lost {
            app.answer_http(503, "");
            app.answer_http(200, list(1, &video));
        } else {
            app.answer_http(200, made(1));
        }
        app.answer_http(204, "");
        looks(&mut app, NO_LINKS);
        app.goes_on();
        let ended = "DELETE shares/0197f0aa-0000-7000-8000-000000000001".to_owned();
        assert!(asked(&app).contains(&ended) && is_said(&app), "{:?}", asked(&app));
        let discarded =
            |op: &Op| matches!(op, Op::Storage(StorageOp::Discard(own)) if own.contains(&video));
        assert!(app.did().iter().any(discarded));
        assert_eq!(app.entries([clip]), ["Share link"]);
        assert_eq!(copied(&app), Vec::<String>::new());
    }
}

/// Neither the answer nor the list came: the user reads that nobody knows.
#[test]
fn a_stopped_link_nobody_can_ask_about_is_not_called_unmade() {
    let mut app = signed_in();
    let clip = app.clip(clip("cs2"));
    app.links_play(clip, plays("Ace"));
    app.holds_up(|op| matches!(op, Op::Http(own) if own.url.ends_with("/shares")));
    app.pick_entry("Share link", [clip]);
    app.pick_entry("Stop making the link", [clip]);
    app.answer_http(503, "");
    app.answer_http(503, "");
    looks(&mut app, NO_LINKS);
    app.goes_on();
    let said = "Backspin could not find out whether the link was made";
    assert!(app.failed()[0].contains(said), "{:?}", app.failed());
}

/// Regression (Backspin Cloud stood twice in the quick settings): the app draws every storage's
/// space there itself.
#[test]
fn the_quick_settings_have_no_row_of_the_add_ons() {
    let setup = signed_in().setup();
    assert!(setup.contributions.iter().all(|own| own.place != Place::Quick));
}

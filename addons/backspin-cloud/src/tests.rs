use backspin::contract::op::Op;
use backspin::contract::place::{Place, Subject};
use backspin::contract::storage::{StorageOp, Target};
use backspin::test::{TestApp, clip};

use super::*;

const ACCOUNT: &str = r#"{"email":"Ada@Example.com ","accountPage":"https://cloud.backspin-clips.com/account",
    "plan":{"gigabytes":250,"status":"Active","canShare":true}}"#;
const ROOM: &str = r#"{"usedBytes":5000000000,"limitBytes":250000000000,"deletionAt":null}"#;
const UPLOAD: &str = "0197f0aa-0000-7000-8000-000000000001";

/// Signed in with a plan that runs.
fn signed_in() -> TestApp<Cloud> {
    TestApp::before(|app| {
        app.secret("account", "the token");
        app.answer_http(200, ACCOUNT);
        app.answer_http(200, ROOM);
        app.answer_http(200, r#"{"shares":[]}"#);
    })
}

#[test]
fn the_sign_in_is_the_apps_and_opens_the_place() {
    let mut app = TestApp::<Cloud>::new();
    assert_eq!(app.storage(), None, "nobody is signed in");
    app.answer_http(200, ACCOUNT);
    app.answer_http(200, ROOM);
    app.answer_http(200, r#"{"shares":[]}"#);
    let mut page = app.place(&Place::Settings, Subject::None);
    page.click("Sign in");
    assert!(app.did().iter().any(|op| matches!(op, Op::SignIn(own) if own.secret == "account")));
    // The add-on names the token, the app puts it in.
    let bearer = ("Authorization".to_owned(), "Bearer {account}".to_owned());
    assert!(app.requests().iter().all(|own| own.headers.contains(&bearer)));
    assert!(app.storage().is_some());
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
    assert!(
        page.sees("250 GB in Backspin Cloud") && page.sees("5.0\u{a0}GB of 250.0\u{a0}GB used")
    );
}

/// What the app asks for one clip, as the service hears it.
#[test]
fn a_clip_goes_through_the_service() {
    let mut app = signed_in();
    let asked = |app: &TestApp<Cloud>| {
        let last = app.requests().pop().unwrap().clone();
        let path = last.url.split("/api/v1/").nth(1).unwrap().to_owned();
        format!("{} {path}", last.method)
    };
    app.answer_http(200, format!(r#"{{"id":"{UPLOAD}","partCount":2}}"#));
    let file = Begin { name: "CS2/Ace.mp4".into(), bytes: 9_000_000, part_bytes: 1 };
    let begun = app.other(Signs.begin(file)).unwrap();
    assert_eq!((begun.upload.as_str(), begun.parts), (UPLOAD, 2));
    assert_eq!(asked(&app), "POST storage/uploads");

    app.answer_http(200, r#"{"parts":[{"partNumber":2,"length":7,"url":"https://store/2"}]}"#);
    let which = WhichParts { upload: UPLOAD.into(), numbers: vec![2] };
    let parts = app.other(Signs.parts(which)).unwrap();
    assert_eq!((parts[0].number, parts[0].bytes), (2, 7));
    assert_eq!(asked(&app), format!("POST storage/uploads/{UPLOAD}/part-urls"));

    let object = format!(r#"{{"id":"{UPLOAD}","name":"CS2/Ace.mp4","size":9000000,"etag":"e-2"}}"#);
    app.answer_http(200, object);
    assert_eq!(app.other(Signs.finish(UPLOAD.into())).unwrap().etag, "e-2");
    assert_eq!(app.storage().unwrap().space.unwrap().used, 5_009_000_000);

    app.answer_http(404, "");
    let gone = app.other(Signs.read(UPLOAD.into())).unwrap_err();
    assert_eq!(gone.kind(), Some(FaultKind::Missing));
}

#[test]
fn without_a_plan_the_place_says_what_to_do() {
    let mut app = TestApp::<Cloud>::before(|app| {
        app.secret("account", "the token");
        let ended = ACCOUNT.replace("Active", "Ended");
        app.answer_http(200, ended);
        app.answer_http(200, r#"{"usedBytes":5,"deletionAt":"2027-01-18T12:00:00+00:00"}"#);
    });
    assert_eq!(app.storage().unwrap().closed.as_deref(), Some("Choose a plan first"));
    let page = app.place(&Place::Settings, Subject::None);
    assert!(page.sees("Your clips play until 2027-01-18"));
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

/// The look at the account and its room, which follows what takes space.
fn has_room(app: &mut TestApp<Cloud>) {
    app.answer_http(200, ACCOUNT);
    app.answer_http(200, ROOM);
}

/// A link from its first copy to its end: a rename reaches the page with the next copy, an edited
/// clip is shared anew, and the place holds the files as long as the link lives.
#[test]
fn a_clip_has_one_link_and_the_place_holds_its_files() {
    let mut app = signed_in();
    let clip = app.clip(Clip { title: "Ace".into(), bytes: 9, ..clip("cs2") });
    assert_eq!(app.entries([clip]), ["Share link"]);
    app.answer_http(200, made(1));
    has_room(&mut app);
    app.pick_entry("Balanced", [clip]);
    assert_eq!(copied(&app), [format!("{PAGE}1")]);
    let video = format!("video-{}", clip.0);
    assert_eq!(app.storage().unwrap().keeps, std::slice::from_ref(&video));
    assert_eq!(app.card(clip).unwrap().badges[0].hint, "Anyone with its link can watch it");
    assert_eq!(app.entries([clip]), ["Copy link", "Stop sharing", "Share again"]);

    let calls = asked(&app).len();
    app.pick_entry("Copy link", [clip]);
    assert_eq!(asked(&app).len(), calls, "the page has the words already");
    app.changes(clip, |clip| clip.title = "Another".into());
    app.answer_http(200, made(1));
    app.pick_entry("Copy link", [clip]);
    assert_eq!(copied(&app).len(), 3);
    assert_eq!(asked(&app).last().unwrap(), "POST shares");

    app.changes(clip, |clip| clip.bytes = 5);
    assert_eq!(app.entries([clip]), ["Share link", "Stop sharing"], "it is another video now");
    app.answer_http(200, made(2));
    app.answer_http(204, "");
    has_room(&mut app);
    app.pick_entry("Original quality", [clip]);
    let ended = "DELETE shares/0197f0aa-0000-7000-8000-000000000001".to_owned();
    assert!(asked(&app).contains(&ended), "{:?}", asked(&app));

    // Deleting the clip there ends its link first.
    app.answer_http(204, "");
    app.answer_http(404, "");
    let gone = app.other(Signs.delete(video)).unwrap_err();
    assert_eq!(gone.kind(), Some(FaultKind::Missing));
    assert_eq!(app.storage().unwrap().keeps, Vec::<String>::new());
    assert_eq!(app.entries([clip]), ["Share link"]);
}

/// A link the service refuses leaves nothing behind, and the app hears that its files can go.
#[test]
fn a_link_that_does_not_come_to_be_gives_its_files_up() {
    let mut app = signed_in();
    let clip = app.clip(clip("cs2"));
    app.answer_http(403, r#"{"type":"tag:northbyte.sh,2026:sharing-not-allowed"}"#);
    app.answer_http(200, ACCOUNT.replace("true", "false"));
    app.answer_http(200, ROOM);
    app.pick_entry("Small", [clip]);
    assert!(app.failed()[0].contains("does not include sharing"), "{:?}", app.failed());
    let discarded =
        |op: &Op| matches!(op, Op::Storage(StorageOp::Discard(files)) if files.len() == 1);
    assert!(app.did().iter().any(discarded));
    assert_eq!((copied(&app), app.storage().unwrap().keeps), (Vec::new(), Vec::new()));
    assert_eq!(app.entries([clip]), Vec::<String>::new(), "the plan has no links");
}

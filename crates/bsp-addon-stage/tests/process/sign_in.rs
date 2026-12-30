//! The browser's part of the sign-in, the tokens and the end of a sign-in.

use std::io::{Read as _, Write as _};
use std::net::TcpStream;

use bsp_ipc::storage::message::action::DELETE_REMOTE;
use bsp_model::stats::RecorderState;

use super::moves::upload;
use super::page::Stand;
use super::rig::{Ask, OWN, Rig, Running, in_game};
use super::service::problem;
use super::uploads::{files_with, ready};

const GB: u64 = 1_000_000_000;

/// Sends the browser to `address` on this PC; the whole answer, or `None` when nobody listens.
fn visit(address: &str) -> Option<String> {
    let (host, path) = address.strip_prefix("http://")?.split_once('/')?;
    let mut stream = TcpStream::connect(host).ok()?;
    let request = format!("GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n");
    stream.write_all(request.as_bytes()).ok()?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).ok()?;
    Some(answer)
}

/// Presses "Get started"; the address the browser is sent back to.
fn start(running: &Running<'_>, rig: &Rig) -> String {
    starts(running, rig).1
}

/// The same, with the page of the sign-in.
fn starts(running: &Running<'_>, rig: &Rig) -> (String, String) {
    running.ask(&Ask::Start);
    let address = running.browses();
    let back = rig.service.connect(&address);
    (address, back)
}

/// One trip: signed out, the browser, back without a plan and on to the account page, a plan
/// chosen there, and the page follows as the pointer comes back. A game runs all the while: it
/// is the user's own doing. What is not this sign-in's redirect changes nothing.
#[test]
fn net_one_trip_to_the_browser_signs_in_and_the_page_follows() {
    let rig = Rig::new(250 * GB);
    rig.service.set(|state| state.plan = None);
    let running = rig.run(Some(in_game()));
    assert_eq!(running.page().stand, Stand::Out);
    let (address, back) = starts(&running, &rig);
    running.until(|page| page.stand == Stand::Browser);
    running.ask(&Ask::OpenAgain);
    assert_eq!(running.browses(), address, "the same sign-in opens again");

    let (other, _) = back.split_once("&state=").expect(OWN);
    for stray in [format!("{other}&state=forged"), back.replace("/callback", "/favicon.ico")] {
        assert!(visit(&stray).expect("it listens on").starts_with("HTTP/1.1 404"), "{stray}");
    }
    assert_eq!(rig.service.calls("/connect/token"), 0, "a forged redirect asks for nothing");

    let answer = visit(&back).expect("the redirect is taken");
    let page = "Location: https://cloud.backspin-clips.com/account\r\n";
    assert!(answer.starts_with("HTTP/1.1 302") && answer.contains(page), "{answer}");
    let shown = running.until(|page| page.stand == Stand::NoPlan);
    assert_eq!(shown.email.as_deref(), Some("ada@example.com"));
    assert!(visit(&back).is_none(), "nothing listens any more");
    assert_eq!(rig.stored_token().as_deref(), Some("hush-refresh-1"));

    running.ask(&Ask::AccountPage);
    assert!(running.browses().ends_with("/account"));
    rig.service.set(|state| state.plan = Some("Active"));
    running.ask(&Ask::Back);
    running.until(|page| matches!(page.stand, Stand::Running { .. }));
    running.stop();
}

/// Regression: after each start the page said "Your plan shows here within a minute, or after your
/// game ends", and no clip could be shared. What was read last holds from the first round, also
/// while the service does not answer, and goes with the sign-out.
#[test]
fn net_the_plan_stands_on_the_page_from_the_start() {
    let rig = Rig::signed_in(250 * GB);
    rig.service.set(|state| state.can_share = Some(true));
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    let read = running.page();
    // The look for unfinished uploads at the start is over first.
    rig.service.until("the start is over", |state| {
        state.called("GET /api/v1/storage/uploads") && state.open == 0
    });
    running.stop();

    rig.service.set(|state| {
        state.refuses = Some(("GET", "/api/v1/account", 502, problem("store-refused")));
    });
    let running = rig.run(Some(in_game()));
    let page = running.until(|page| page.trouble.is_some());
    assert_eq!((page.stand, page.email), (read.stand, read.email));
    assert!(page.can_share, "the first word on the links");
    let kept = || files_with(rig.paths.local_dir(), b"ada@example.com");
    assert_ne!(kept(), Vec::<String>::new());
    running.ask(&Ask::SignOut);
    running.until(|page| page.stand == Stand::Out && rig.stored_token().is_none());
    running.settle();
    assert_eq!(kept(), Vec::<String>::new(), "no address stays behind");
    running.stop();
}

/// A read that failed is tried again after a minute, or later when the service names a longer wait.
#[test]
fn net_the_account_is_read_again_when_the_service_says() {
    let rig = Rig::signed_in(250 * GB);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.settle();
    rig.service.set(|state| {
        state.refuses = Some(("GET", "/api/v1/account", 503, problem("unavailable")));
        state.retry_after = 120;
    });
    running.ask(&Ask::Opened);
    running.until(|page| page.trouble.is_some());
    rig.service.set(|state| state.refuses = None);
    running.settle();
    running.pass(100);
    running.settle();
    assert!(running.page().trouble.is_some(), "a read would have cleared it");
    running.pass(21);
    running.until(|page| page.trouble.is_none());
    running.stop();
}

/// With a plan the browser says to go back; Cancel and nobody coming back leave the user signed
/// out with a word on why, and nothing listens after.
#[test]
fn net_a_sign_in_ends_with_a_page_with_cancel_or_after_half_an_hour() {
    let rig = Rig::new(250 * GB);
    let running = rig.run(Some(in_game()));
    let back = start(&running, &rig);
    let (redirect, query) = back.split_once('?').expect(OWN);
    let state = query.split_once("&state=").expect(OWN).1;
    let answer = visit(&format!("{redirect}?error=access_denied&state={state}")).expect("taken");
    assert!(answer.contains("You did not sign in"), "{answer}");
    let page = running.until(|page| page.note.is_some());
    assert_eq!(
        (page.stand, page.note.as_deref()),
        (Stand::Out, Some("The sign-in was cancelled."))
    );

    let back = start(&running, &rig);
    running.until(|page| page.stand == Stand::Browser);
    running.pass(1801);
    let page = running.until(|page| page.stand == Stand::Out && page.note.is_some());
    assert!(page.note.expect("a word on why").starts_with("Nobody came back"));
    assert!(visit(&back).is_none(), "nothing listens any more");

    let back = start(&running, &rig);
    let answer = visit(&back).expect("the redirect is taken");
    assert!(answer.contains("You are signed in"), "{answer}");
    running.until(|page| matches!(page.stand, Stand::Running { .. }));
    running.stop();
}

/// Another account signs in and cannot be read at once: the copies of the one before stay, whatever
/// the user asks of them and whatever the new one's list holds.
#[test]
fn net_another_account_never_takes_the_copies_of_the_one_before() {
    let rig = Rig::by_hand(250 * GB);
    let video = rig.clip(1, 300_000);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    running.open_the_gate();
    running.until(|page| matches!(page.stand, Stand::Running { .. }));
    upload(&running);
    running.ask(&Ask::SignOut);
    running.until(|page| page.stand == Stand::Out);

    rig.service.set(|state| {
        state.email = "bob@example.org";
        state.objects.clear();
        state.refuses = Some(("GET", "/api/v1/account", 502, problem("store-refused")));
    });
    let back = start(&running, &rig);
    assert!(visit(&back).expect("the redirect is taken").contains("You are signed in"));
    running.until(|page| page.stand == Stand::Unread && page.trouble.is_some());
    // Whose clip it is, is unknown: nothing can be done with its copy.
    assert!(running.done(running.invoke(DELETE_REMOTE, 1)).is_err());
    assert!(Rig::copy(&video).is_some());
    rig.service.set(|state| state.refuses = None);
    running.pass(61);
    let page = running.until(|page| matches!(page.stand, Stand::Running { .. }));
    assert_eq!(page.email.as_deref(), Some("bob@example.org"));
    assert!(running.done(running.invoke(DELETE_REMOTE, 1)).is_err(), "it is the other account's");
    running.stop();

    assert!(Rig::copy(&video).is_some(), "the copy waits for its own account");
}

/// An access token that ran out is renewed once and the new refresh token stored; a sign-in the
/// service ended signs out here, says so, and nothing asks again by itself.
#[test]
fn net_a_token_is_renewed_and_an_ended_sign_in_signs_out() {
    let rig = Rig::signed_in(250 * GB);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    // The look for unfinished uploads at the start uses the same tokens: it is over first.
    rig.service.until("the start is over", |state| {
        state.called("GET /api/v1/storage/uploads") && state.open == 0
    });
    let first = rig.stored_token();
    assert_ne!(first.as_deref(), Some("hush-refresh-1"), "the first refresh spent it");
    // Who comes back from the account's page has the account read and nothing else. A page that
    // opens looks at the clips too, and that look may still be on its way when the sign-in ended.
    running.ask(&Ask::Presses("Open account"));
    assert!(running.browses().ends_with("/account"));
    rig.service.end_access();
    rig.service.set(|state| state.limit = GB);
    running.ask(&Ask::Back);
    running.pass(1);
    // Only a read made with a new token brings the new limit.
    running.until(|page| matches!(page.stand, Stand::Running { limit: GB, .. }));
    assert_ne!(rig.stored_token(), first, "the new one is kept");

    rig.service.end_sign_ins();
    running.ask(&Ask::Back);
    running.pass(1);
    // The tokens go a moment before the word on why comes.
    let page = running.until(|page| page.stand == Stand::Out && page.note.is_some());
    let note = "Your sign-in ended. Sign in again to go on.";
    assert_eq!(page.note.as_deref(), Some(note));
    // The note that stands follows the app's language.
    let german = "Deine Anmeldung ist abgelaufen. Melde dich erneut an, um weiterzumachen.";
    for (tag, told) in [("de", german), ("en", note)] {
        running.speaks(tag);
        running.until(|page| page.note.as_deref() == Some(told));
    }
    assert_eq!(rig.stored_token(), None);
    let opened = rig.service.now().opened;
    running.pass(1000);
    assert_eq!(rig.service.now().opened, opened, "nothing asks by itself");
    running.stop();
}

/// Regression: the answer to a refresh that got lost ended the sign-in in the stand-in, and every
/// test that a suspension met there hung. The spent token is asked with once more.
#[test]
fn net_a_lost_answer_to_a_refresh_keeps_the_sign_in() {
    let rig = Rig::signed_in(250 * GB);
    rig.service.set(|state| state.loses_refreshes = 1);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    running.open_the_gate();
    running.until(|page| matches!(page.stand, Stand::Running { .. }));
    assert_eq!(rig.service.calls("/connect/token"), 2, "the lost one and the one after it");
    assert_eq!(rig.stored_token().as_deref(), Some("hush-refresh-3"), "the last one is kept");
    running.stop();
}

/// A sign-in asked for while the sign-out still speaks to the service starts after it, so the end
/// of the one takes neither the line nor the tokens of the other.
#[test]
fn net_a_sign_in_starts_after_the_sign_out_before_it() {
    let rig = Rig::signed_in(250 * GB);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    running.open_the_gate();
    running.until(|page| matches!(page.stand, Stand::Running { .. }));
    rig.service.set(|state| state.holds_sign_outs = true);
    running.ask(&Ask::SignOut);
    rig.service.until("the sign-out asks", |state| state.called("POST /connect/revoke"));
    running.ask(&Ask::Start);
    running.pass(1);
    assert_eq!(running.page().stand, Stand::Out, "no sign-in beside the sign-out");

    rig.service.set(|state| {
        state.holds_sign_outs = false;
        state.email = "bob@example.org";
    });
    let address = running.browses();
    let back = rig.service.connect(&address);
    assert!(visit(&back).expect("the redirect is taken").contains("You are signed in"));
    let page = running.until(|page| matches!(page.stand, Stand::Running { .. }));
    assert_eq!(page.email.as_deref(), Some("bob@example.org"));
    assert!(rig.stored_token().is_some(), "the new sign-in is kept");
    running.stop();
}

/// Signing out ends the refresh token at the service and deletes it here.
#[test]
fn net_signing_out_ends_the_sign_in_on_both_sides() {
    let rig = Rig::signed_in(250 * GB);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    running.open_the_gate();
    running.until(|page| matches!(page.stand, Stand::Running { .. }));
    running.ask(&Ask::SignOut);
    rig.service.until("the token is revoked", |state| state.revoked == 1);
    running.until(|page| page.stand == Stand::Out && rig.stored_token().is_none());
    running.stop();
}

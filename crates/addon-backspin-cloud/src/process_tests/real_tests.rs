//! The one run against the real service, on this PC's loopback only: a developer starts the service
//! and names two things in the environment, and the test drives the add-on's own code through
//! a whole trip on it. The stand-in (`super::service`) is written from the contract; this run
//! shows whether the contract is what the service does.
//!
//! - `BSP_CLOUD_E2E_PORT`: the service's port on 127.0.0.1.
//! - `BSP_CLOUD_E2E_BROWSER`: a program that plays the user's browser. It reads the sign-in's
//!   address from its standard input, signs up, comes back to the add-on and buys a plan.

use std::fs;
use std::io::Write as _;
use std::process::{Command, Stdio};
use std::time::Duration;

use bsp_addon::block::BLOCK_LEN;
use bsp_addon::message::ToAddon;
use bsp_addon::message::action::DELETE_REMOTE;
use bsp_model::stats::RecorderState;
use bsp_testkit::Watchdog;

use super::rig::{OWN, Rig, SOON};
use super::upload_tests::blocks;
use crate::ui::{Ask, Stand};

/// Plays the browser's part from `address` on.
fn browse(address: &str) {
    let program =
        std::env::var("BSP_CLOUD_E2E_BROWSER").expect("the program that plays the browser");
    let mut browser =
        Command::new(program).stdin(Stdio::piped()).spawn().expect("the program starts");
    let mut stdin = browser.stdin.take().expect(OWN);
    writeln!(stdin, "{address}").expect(OWN);
    drop(stdin);
    assert!(browser.wait().expect(OWN).success(), "the browser's part went through");
}

/// Signs in and buys a plan, uploads a clip of two parts, reads it back whole as the player does,
/// deletes it, and signs out.
#[test]
#[ignore = "needs the service on this PC (module doc)"]
fn net_a_whole_trip_on_the_real_service() {
    let _watchdog = Watchdog::new("the real service", Duration::from_mins(3));
    let port = std::env::var("BSP_CLOUD_E2E_PORT").expect("the service's port");
    let mut rig = Rig::new(0);
    rig.port = port.parse().expect("a port");
    let video = rig.clip(1, 20_000_000);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    running.open_the_gate();
    running.ask(Ask::Start);
    browse(&running.browser.recv_timeout(SOON).expect("the browser opens"));
    running.until(|page| matches!(page.stand, Stand::NoPlan | Stand::Running { .. }));
    running.ask(Ask::Back);
    let page = running.until(|page| matches!(page.stand, Stand::Running { .. }));
    println!("signed in: {:?}", page.stand);

    running.pass(130);
    running.changed(1);
    let copy = Rig::copy(&video).expect("the copy is recorded");
    println!("uploaded, verified: {}, beside it: {}", copy.verified, copy.beside.len());
    let bytes = fs::read(&video).expect("the video stays on this PC");
    let count = u64::try_from(bytes.len().div_ceil(BLOCK_LEN)).expect(OWN);
    assert!(blocks(&running, 1, 1, count) == bytes, "every byte came back");
    running.send(&ToAddon::CloseStream { stream: 1 });
    let used = |stand: &Stand| {
        if let Stand::Running { used, .. } = stand { *used } else { u64::MAX }
    };
    running.pass(1);
    let page = running.until(|page| (20_000_000..u64::MAX).contains(&used(&page.stand)));
    println!("the space counts: {:?}", page.stand);

    let job = running.invoke(DELETE_REMOTE, 1);
    println!("deleted: {:?}", running.done(job).expect("the clip is deleted"));
    assert!(Rig::copy(&video).is_none());
    running.pass(1);
    running.until(|page| used(&page.stand) == 0);

    running.ask(Ask::SignOut);
    running.until(|page| page.stand == Stand::Out && rig.stored_token().is_none());
    running.stop();
}

//! The states of the Uploads card (`bsp_addon_kit::view::uploads`) for the page tests of the add-ons
//! that show it: each add-on draws them on its own page, so they are written once here.

use bsp_addon_kit::uploads::overview::{Details, Failed, Going, Left, Overview, Run, Share, State};
use bsp_cloud::gate::WaitReason;
use bsp_model::units::Bitrate;

const GB: u64 = 1_000_000_000;

const TITLES: [&str; 8] = [
    "Ace on Mirage",
    "Triple kill",
    "The clutch that nobody in the whole lobby saw coming, with the last bullet of the last round",
    "Clip",
    "Match point",
    "Quad kill",
    "Double kill",
    "Defuse with 0.2 s left",
];

/// Everything is up.
pub fn idle() -> Overview {
    Overview { state: State::UpToDate, queued: Some(0), stored: Some(1_461), ..Overview::default() }
}

/// `clips` on their way and `queued` behind them.
pub fn going(clips: usize, queued: usize) -> Overview {
    let of = |(at, title): (usize, &&str)| Going {
        clip: at.to_string(),
        title: (*title).to_owned(),
        done: 125 * (at as u64 + 1),
        total: 1_000,
    };
    Overview {
        state: State::Going(None),
        going: TITLES.iter().enumerate().map(of).take(clips).collect(),
        queued: Some(queued),
        run: Some(Run {
            share: Share::of(32, 120),
            sent: 3_260_000_000,
            total: 12 * GB,
            rate: Some(Bitrate::from_mbps(740)),
            left: Some(Left::Minutes(2)),
        }),
        ..idle()
    }
}

/// The files beside `done` of `total` videos went.
pub fn details(done: usize, total: usize) -> Details {
    Details { share: Share::of(done as u64, total as u64), done, total }
}

/// `clips` of the queue failed.
pub fn failed(clips: usize) -> Failed {
    Failed { clips, details: 0, why: "The file is open in another program.".to_owned() }
}

/// Every state by its name, each with whether the uploads are paused.
pub fn all() -> Vec<(&'static str, Overview, bool)> {
    let game = WaitReason::Game.text().to_owned();
    let waiting = Overview { state: State::Held(game.clone()), queued: Some(12), ..idle() };
    let behind = Overview { details: Some(details(135, 1_461)), ..idle() };
    let trouble = Some("The storage does not answer.".to_owned());
    vec![
        ("idle", idle(), false),
        ("looking", Overview::default(), false),
        ("one", going(1, 0), false),
        ("eight", going(8, 1_240), false),
        ("trouble", Overview { trouble, details: behind.details, ..going(3, 4) }, false),
        ("by-hand", Overview { state: State::Going(Some(game.clone())), ..going(1, 12) }, false),
        ("details", Overview { state: State::Details, ..behind.clone() }, false),
        ("details-held", Overview { state: State::Held(game), ..behind.clone() }, false),
        ("game", waiting.clone(), false),
        ("paused", Overview { state: State::Paused, queued: Some(12), ..behind }, true),
        (
            "stopped",
            Overview {
                state: State::Stopped("The bucket refused the keys.".to_owned()),
                ..waiting
            },
            false,
        ),
        ("failed", Overview { failed: Some(failed(2)), ..going(2, 4) }, false),
        ("partly", Overview { state: State::Partly, failed: Some(failed(2)), ..idle() }, false),
    ]
}

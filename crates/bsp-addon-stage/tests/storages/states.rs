//! The states of the Uploads card for the page tests of the add-ons that show it: each add-on draws
//! them on its own page, so they are written once here.

use backspin_contract::clip::{ClipId, Span};
use backspin_contract::storage::{Details, Doing, Failed, StorageState, Upload};
use bsp_i18n::language;

const GB: u64 = 1_000_000_000;

/// What holds the clips while a game runs, as the app says it.
fn game() -> String {
    let is_german = language().tag == "de";
    if is_german { "Ein Spiel läuft." } else { "A game is running." }.to_owned()
}

/// Everything is up.
pub fn idle() -> StorageState {
    StorageState {
        doing: Doing::UpToDate,
        waiting: Some(0),
        stored: Some(1_461),
        ..StorageState::default()
    }
}

/// `clips` on their way and `queued` behind them.
pub fn going(clips: u32, queued: u32) -> StorageState {
    StorageState {
        doing: Doing::Uploading,
        going: (0..clips).map(|at| ClipId(at.into())).collect(),
        waiting: Some(queued),
        run: Some(Upload {
            part: 32.0 / 120.0,
            sent: 3_260_000_000,
            total: 12 * GB,
            rate: Some(740_000_000),
            left: Some(Span(2 * 60_000)),
        }),
        ..idle()
    }
}

/// The files beside `done` of `total` videos went.
#[expect(clippy::cast_precision_loss, reason = "a share")]
pub fn details(done: u32, total: u32) -> Details {
    Details { done, total, part: done as f32 / total as f32 }
}

/// `clips` of the queue failed.
pub fn failed(clips: u32) -> Failed {
    let because = "The file is open in another program.".to_owned();
    Failed { clips, details: 0, because }
}

/// Every state by its name.
pub fn all() -> Vec<(&'static str, StorageState)> {
    let waiting = StorageState { doing: Doing::Held, because: game(), waiting: Some(12), ..idle() };
    let behind = StorageState { details: Some(details(135, 1_461)), ..idle() };
    let trouble = "The storage does not answer.".to_owned();
    let looking = StorageState { doing: Doing::Looking, ..StorageState::default() };
    vec![
        ("idle", idle()),
        ("looking", looking),
        ("one", going(1, 0)),
        ("eight", going(8, 1_240)),
        ("trouble", StorageState { trouble, details: behind.details, ..going(3, 4) }),
        ("by-hand", StorageState { because: game(), ..going(1, 12) }),
        ("details", StorageState { doing: Doing::Details, ..behind.clone() }),
        ("details-held", StorageState { doing: Doing::Held, because: game(), ..behind.clone() }),
        ("game", waiting.clone()),
        (
            "paused",
            StorageState { doing: Doing::Paused, waiting: Some(12), is_paused: true, ..behind },
        ),
        (
            "stopped",
            StorageState {
                doing: Doing::Stopped,
                because: "The bucket refused the keys.".to_owned(),
                ..waiting
            },
        ),
        ("failed", StorageState { failed: Some(failed(2)), ..going(2, 4) }),
        ("partly", StorageState { doing: Doing::Partly, failed: Some(failed(2)), ..idle() }),
    ]
}

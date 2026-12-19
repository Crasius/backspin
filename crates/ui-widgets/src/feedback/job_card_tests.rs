use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

use egui::{Rect, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::{
    Act, Batch, CARD_WIDTH, Done, Failed, Failure, JobCard, Mark, QueueRow, RowState, Running,
    Waiting, lines, show,
};

const QUEUE: [QueueRow<'static>; 4] = [
    QueueRow { clip: "Ace, round won", state: RowState::Done("18.9 MB") },
    QueueRow { clip: "Clutch 1v3, 3 kills", state: RowState::Waiting },
    QueueRow { clip: "Headshot", state: RowState::Failed },
    QueueRow { clip: "Clip 21-52-08", state: RowState::Waiting },
];
const TOO_LONG: &str = "12:40 does not fit into 20 MB. Shorten it in Trim or use a larger preset.";
const DISK_FULL: &str = "The drive of the Exports folder is full. Nothing was left behind.";
const NO_CODEC: &str =
    "This graphics card does not encode AV1. Choose H.264 or HEVC in the preset.";
const FAILURES: [Failure<'static>; 1] = [Failure {
    clip: "Recording 20-05-11",
    sentence: TOO_LONG,
    ways: &[Act::OpenInTrim, Act::EditPreset],
}];

/// Every state of the card, in its order, with its name.
pub(crate) fn board_states() -> [(&'static str, JobCard<'static>); 9] {
    let running = Running {
        at: 2,
        of: 5,
        clip: "Triple kill",
        preset: "Discord",
        step: "Encoding 720p60 at 3.1 Mbit/s",
        fraction: 0.634,
        left: Some("0:18"),
        queue: &QUEUE,
        is_open: false,
    };
    [
        ("Running", JobCard::Running(running)),
        ("Opened: the queue", JobCard::Running(Running { is_open: true, ..running })),
        (
            "A second pass",
            JobCard::Running(Running {
                at: 1,
                of: 1,
                clip: "Clutch 1v3, 3 kills",
                step: "Encoding again to fit 20 MB",
                fraction: 0.22,
                left: Some("0:31"),
                queue: &[],
                ..running
            }),
        ),
        (
            "A game is in front",
            JobCard::Waiting(Waiting {
                clip: "Triple kill",
                preset: "Discord",
                game: "THE FINALS",
                fraction: 0.41,
            }),
        ),
        (
            "Done: one clip",
            JobCard::Done(Done {
                file: "THE FINALS 2026-11-15 21-30-15 Triple kill - Discord.mp4",
                result: "720p60, 18.9 MB",
                took: "0:41",
            }),
        ),
        (
            "Done: a batch",
            JobCard::Batch(Batch {
                count: 5,
                preset: "Discord",
                total: "93 MB",
                took: "3:52",
                failures: &[],
            }),
        ),
        (
            "Done, with one that failed",
            JobCard::Batch(Batch {
                count: 5,
                preset: "Discord",
                total: "74 MB",
                took: "3:10",
                failures: &FAILURES,
            }),
        ),
        (
            "Failed: the drive is full",
            JobCard::Failed(Failed {
                sentence: DISK_FULL,
                ways: &[Act::TryAgain, Act::OpenFolder],
            }),
        ),
        (
            "Failed: the graphics card lacks the codec",
            JobCard::Failed(Failed { sentence: NO_CODEC, ways: &[Act::EditPreset] }),
        ),
    ]
}

/// The rows of every state.
#[test]
fn every_state_draws_the_boards_lines() {
    let [running, opened, second, waiting, done, batch, failed_one, disk, codec] =
        board_states().map(|(_, card)| lines(&card));
    assert_eq!(running.title, "Exporting 2 of 5");
    assert_eq!(running.what, Some(("Triple kill", "Discord")));
    assert_eq!(running.bar, Some((0.634, false)));
    let meta =
        (Cow::from("Encoding 720p60 at 3.1 Mbit/s"), Cow::from("63\u{a0}%, about 0:18 left"));
    assert_eq!(running.meta, Some(meta));
    assert_eq!((running.chevron, running.close), (Some(false), Act::Cancel));
    assert!(running.rows.is_empty() && running.ways.is_empty(), "closed: no queue, no buttons");
    assert_eq!(opened.chevron, Some(true));
    assert_eq!(
        opened.rows,
        [
            (Some(Mark::Done), "Ace, round won", "18.9 MB"),
            (None, "Clutch 1v3, 3 kills", "Waiting"),
            (Some(Mark::Error), "Headshot", "Failed"),
            (None, "Clip 21-52-08", "Waiting"),
        ]
    );
    assert_eq!(opened.ways, [Act::CancelAll]);
    assert_eq!((second.title.as_ref(), second.chevron), ("Exporting", None), "one alone");
    assert_eq!(second.meta.unwrap().0, "Encoding again to fit 20 MB");
    assert_eq!(
        (waiting.mark, waiting.title.as_ref()),
        (Some(Mark::Paused), "Waits while you play")
    );
    assert_eq!(waiting.bar, Some((0.41, true)), "the bar rests");
    let meta = (Cow::from("Goes on when THE FINALS is not in front"), Cow::from("41\u{a0}%"));
    assert_eq!(waiting.meta, Some(meta));
    assert_eq!(
        (done.mark, done.title.as_ref(), done.close),
        (Some(Mark::Done), "Exported", Act::Close)
    );
    assert_eq!(done.meta, Some((Cow::from("720p60, 18.9 MB"), Cow::from("took 0:41"))));
    assert_eq!(done.ways, [Act::ShowInFolder, Act::CopyFile]);
    assert_eq!(batch.title, "5 clips exported");
    assert_eq!(batch.meta, Some((Cow::from("Discord, 93 MB together"), Cow::from("took 3:52"))));
    assert_eq!(batch.ways, [Act::ShowInFolder, Act::CopyFiles]);
    assert_eq!(
        (failed_one.mark, failed_one.title.as_ref()),
        (Some(Mark::Warning), "4 of 5 clips exported")
    );
    let sentence = format!("Recording 20-05-11: {TOO_LONG}");
    assert_eq!(failed_one.notes, [(Some(Mark::Error), Cow::from(sentence))]);
    assert_eq!(failed_one.ways, [Act::ShowInFolder, Act::OpenInTrim, Act::EditPreset]);
    assert_eq!((disk.mark, disk.title.as_ref()), (Some(Mark::Error), "Not exported"));
    assert_eq!(disk.notes, [(None, Cow::from(DISK_FULL))]);
    assert_eq!(disk.ways, [Act::TryAgain, Act::OpenFolder]);
    assert_eq!(codec.ways, [Act::EditPreset]);
}

#[test]
fn the_percent_never_shows_done_early_and_the_foot_holds_three_ways() {
    let almost = Waiting { clip: "a", preset: "b", game: "c", fraction: 0.999 };
    assert_eq!(lines(&JobCard::Waiting(almost)).meta.unwrap().1, "99\u{a0}%");
    let over = Waiting { fraction: 1.7, ..almost };
    assert_eq!(lines(&JobCard::Waiting(over)).meta.unwrap().1, "100\u{a0}%");
    let many = [
        Failure { clip: "a", sentence: "x", ways: &[Act::OpenInTrim, Act::EditPreset] },
        Failure { clip: "b", sentence: "y", ways: &[Act::TryAgain, Act::EditPreset] },
    ];
    let batch = Batch { count: 3, preset: "p", total: "1 MB", took: "0:01", failures: &many };
    let shown = lines(&JobCard::Batch(batch));
    assert_eq!(shown.title, "1 of 3 clips exported");
    assert_eq!(shown.ways, [Act::ShowInFolder, Act::OpenInTrim, Act::EditPreset], "once, three");
    assert_eq!(shown.notes.len(), 2, "every failure keeps its sentence");
}

fn harness(card: JobCard<'static>, took: Rc<Cell<Option<Act>>>) -> Harness<'static> {
    let free = Rect::from_min_max(pos2(0.0, 40.0), pos2(600.0, 560.0));
    Harness::builder()
        .with_size(vec2(600.0, 600.0))
        .with_context_setup(|ctx| {
            ui_theme::test_support::install(ctx);
            crate::install(ctx);
        })
        .build_ui(move |ui| {
            let shown = show(ui.ctx(), &card, free);
            assert!(free.contains_rect(shown.rect), "in the free rect: {:?}", shown.rect);
            assert!((shown.rect.width() - CARD_WIDTH).abs() < 0.5, "360 wide");
            if shown.act.is_some() {
                took.set(shown.act);
            }
        })
}

/// Each state stands in the free rect with every line named and nothing cut or overlapping; its
/// buttons report what the user took.
#[test]
fn every_state_stands_whole_and_its_buttons_report() {
    for (name, card) in board_states() {
        let took = Rc::new(Cell::new(None));
        let mut harness = harness(card, Rc::clone(&took));
        harness.run();
        let shown = lines(&card);
        assert!(harness.query_by_label(&shown.title).is_some(), "{name}: the title");
        for (_, clip, right) in &shown.rows {
            assert!(harness.query_by_label(clip).is_some(), "{name}: {clip}");
            assert!(!harness.query_all_by_label(right).collect::<Vec<_>>().is_empty());
        }
        for (_, words) in &shown.notes {
            assert!(harness.query_by_label(words).is_some(), "{name}: {words}");
        }
        let found = ui_theme::test_support::clip_check::inspect(&mut harness);
        assert!(found.is_empty(), "{name}: {found:#?}");
        let untold = ui_theme::test_support::clip_check::untold_elisions(&mut harness);
        assert!(untold.is_empty(), "{name}: {untold:#?}");
        harness.get_by_label(shown.close.label()).click();
        harness.run();
        assert_eq!(took.get(), Some(shown.close), "{name}: the X");
        if let Some(way) = shown.ways.first() {
            harness.get_by_label(way.label()).click();
            harness.run();
            assert_eq!(took.get(), Some(*way), "{name}: the first way");
        }
    }
}

#[test]
fn the_chevron_asks_to_open_the_queue() {
    let [(_, running), ..] = board_states();
    let took = Rc::new(Cell::new(None));
    let mut harness = harness(running, Rc::clone(&took));
    harness.run();
    assert!(harness.query_by_label("Headshot").is_none(), "closed: the queue is folded");
    harness.get_by_label("Show the queue").click();
    harness.run();
    assert_eq!(took.get(), Some(Act::ToggleQueue));
}

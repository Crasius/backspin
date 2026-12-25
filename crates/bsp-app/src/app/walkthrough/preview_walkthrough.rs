//! The hover preview in the app (UM-02): the clip it plays closes in the frame its overlay is no
//! longer painted, whatever took the overlay away while the pointer stayed where it was: the tile's
//! menu, Settings over the library, the clip stage over the library. With the library not drawn no
//! rest is followed, so only the shell's end of the frame (`PlayerPreview::end_frame`) can close it
//! there.
//!
//! A clip only on a copy streams its cut ([`on_a_copy`]): through a gate that lets a piece play
//! only once the copy holds it, under a plate that says how far the wait came, and with the
//! copy's sentence when it does not open.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use bsp_addon::message::{FromAddon, ToAddon};
use bsp_media::{ByteSource, SourceIdentity};
use bsp_model::addon::AddonId;
use bsp_model::clip::ClipCopy;
use bsp_model::ids::ClipId;
use bsp_model::settings::{Settings, Theme};
use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::shots;
use ui_theme::test_support::wait::Wake;

use crate::app::addons::fake::{self, FakeDial};
use crate::app::addons::link::LinkState;
use crate::app::parts::AddonParts;
use crate::app::preview::Remote;

use super::viewer_walkthrough::viewer_shown;
use super::{Clip, Stage, World};
use crate::app::nav::Page;

/// Presses and lets go of `button` at `at`, where the pointer already stands.
fn press(stage: &Stage, at: Pos2, button: PointerButton) {
    for pressed in [true, false] {
        let modifiers = Modifiers::NONE;
        stage.harness.event(Event::PointerButton { pos: at, button, pressed, modifiers });
    }
}

/// Waits until the overlay of `clip` plays it.
fn previewed(stage: &mut Stage, clip: ClipId) {
    stage.until("the hover preview", |app| {
        let is_shown = app.library.overlay().is_some_and(|(on, _, at)| on == clip && at.is_some());
        app.preview.clip() == Some(clip) && is_shown
    });
}

#[test]
fn the_preview_closes_when_its_overlay_is_not_painted() {
    let world = World::new("preview-closes");
    world.write_clips(&[Clip::new(1).real(), Clip::new(2).real()]);
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    let first = ClipId::from_u128(1);
    let card = stage.cards().into_iter().find(|(clip, _)| *clip == first).expect("card 1").1;
    let pointer = card.center();
    let open = |stage: &Stage| stage.harness.state().preview.clip();
    stage.move_to(pointer);
    previewed(&mut stage, first);
    assert_eq!(stage.harness.state().preview.said(), None, "a clip on this PC has no plate");

    // The tile's menu, opened where the pointer stands: no overlay covers the tile meanwhile.
    press(&stage, pointer, PointerButton::Secondary);
    stage.harness.run();
    assert!(stage.harness.query_by_role_and_label(Role::MenuItem, "Play").is_some(), "the menu");
    assert_eq!(open(&stage), None, "the menu took the overlay away");
    stage.harness.key_press(Key::Escape);
    previewed(&mut stage, first);

    // Settings over the library (Ctrl+,): the library is not drawn, the pointer did not move.
    stage.harness.key_press_modifiers(Modifiers::COMMAND, Key::Comma);
    stage.settle();
    assert!(matches!(stage.page(), Page::Settings(_)), "Settings show");
    assert_eq!(open(&stage), None, "Settings stand over the library");
    stage.harness.key_press_modifiers(Modifiers::COMMAND, Key::Num1);
    previewed(&mut stage, first);

    // The Viewer over the library: a click on the overlay plays the clip there.
    press(&stage, pointer, PointerButton::Primary);
    viewer_shown(&mut stage);
    let app = stage.harness.state();
    assert_eq!(app.stage.editor().clip().map(|clip| clip.id), Some(first), "the Viewer plays it");
    assert_eq!(open(&stage), None, "the stage stands over the library");
    stage.check_frame();
}

/// The copy's stream of the walkthrough: it fares well and says when it was closed.
struct Stream(Arc<AtomicBool>);

impl ui_editor::RemoteStream for Stream {
    fn fare(&self) -> ui_editor::Fare {
        ui_editor::Fare::Ready
    }

    fn close(self: Box<Self>) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// A library whose one clip is only on a copy, its add-on ready.
struct OnACopy {
    stage: Stage,
    clip: ClipId,
    /// The clip's tile.
    card: egui::Rect,
    /// Where the video went: the walkthroughs' streams read it from there.
    away: PathBuf,
    /// The app's clock, which the walkthrough moves to let the preview play.
    clock: Arc<ManualClock>,
}

fn on_a_copy(name: &str) -> OnACopy {
    const ID: &str = "cloud-s3";
    let world = World::new(name);
    let paths = world.scratch.paths();
    let entry = Clip::new(2).real().write(&paths);
    let copy = ClipCopy {
        addon: AddonId::cloud_s3(),
        label: "Backblaze B2 \u{b7} backspin".to_owned(),
        target: "main".to_owned(),
        size: entry.size,
        file_modified: entry.modified,
        recorded: entry.modified,
        stands_for_video: true,
        plays: true,
        detail: serde_json::Value::Null,
    };
    bsp_store::library::update_sidecar(&entry, |sidecar| sidecar.copies.push(copy)).unwrap();
    // The video left this PC: the stream of the walkthrough reads it from where it went.
    let away = world.scratch.root.join("in-the-bucket.mp4");
    std::fs::rename(&entry.video_path, &away).unwrap();
    let mut settings = Settings::default();
    settings.addons.set_enabled(AddonId::cloud_s3(), true);
    world.write_settings(&settings);
    let dial = FakeDial::new(Arc::new(|message: &ToAddon| match message {
        ToAddon::Hello { .. } => vec![FromAddon::Welcome {
            contract: bsp_addon::CONTRACT,
            manifest: Box::new(fake::manifest(ID)),
        }],
        _ => Vec::new(),
    }));
    let mut parts = world.parts();
    let found = vec![super::addons_walkthrough::found(ID, "Cloud S3", bsp_addon::CONTRACT)];
    parts.addons = AddonParts { found, dial: Arc::clone(&dial) as _ };
    let start = WallTime::from_unix_millis(super::clips::NOW_MS);
    let clock = Arc::new(ManualClock::new(Timestamp::from_hns(0), start));
    parts.clock = Arc::clone(&clock) as _;
    let mut stage = world.start_with(parts);
    dial.set_wake(stage.wakes.wake());
    stage.until("the add-on to be ready", |app| {
        app.addons.link(ID).is_some_and(|link| link.state() == LinkState::Ready)
    });
    stage.settle();
    let clip = entry.id;
    assert!(!stage.harness.state().library.is_here(clip), "its video is not on this PC");
    let card = stage.cards().into_iter().find(|(on, _)| *on == clip).expect("the card").1;
    OnACopy { stage, clip, card, away, clock }
}

/// Regression: a cloud clip had no hover preview. A rest on the tile of a clip only on its copy
/// opens the copy's stream and the overlay goes from the stored picture to the stream's frames; the
/// pointer leaving closes the stream.
#[test]
fn a_rest_on_a_clip_only_on_a_copy_streams_its_cut_and_leaving_closes_the_stream() {
    let OnACopy { mut stage, clip: id, card, away, .. } = on_a_copy("preview-streams");
    let (opens, closed) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)));
    let (opened, ended) = (Arc::clone(&opens), Arc::clone(&closed));
    stage.harness.state_mut().preview.set_remote(Arc::new(move |_| {
        opened.fetch_add(1, Ordering::SeqCst);
        let stream = Box::new(Stream(Arc::clone(&ended)));
        Ok(Remote { clip: ui_player::ClipSource::File(away.clone()), feed: None, stream })
    }));

    stage.move_to(card.center());
    stage.until("the stream's frames in the overlay", |app| {
        let plays = app.library.overlay().is_some_and(|(on, _, at)| on == id && at.is_some());
        app.preview.clip() == Some(id) && app.preview.streams() && plays
    });
    assert_eq!(opens.load(Ordering::SeqCst), 1, "one stream for the rest");
    assert!(!closed.load(Ordering::SeqCst), "open while the pointer rests");
    assert_eq!(stage.harness.state().preview.said(), None, "frames play: no plate");
    for (theme, name) in [(Theme::Dark, "Hover-cloud-dark"), (Theme::Light, "Hover-cloud-light")] {
        ui_theme::theme::activate(&stage.harness.ctx, theme);
        stage.harness.run();
        shots::save(&mut stage.harness, name).unwrap();
    }

    // The pointer leaves the tile: the player lets go and the stream closes.
    stage.move_to(egui::pos2(card.right() + 300.0, card.bottom() + 200.0));
    stage.until("the preview to let go", |app| app.preview.clip().is_none());
    assert!(closed.load(Ordering::SeqCst), "the stream closed with the preview");
    assert_eq!(opens.load(Ordering::SeqCst), 1);
}

/// What the add-on of the walkthrough holds of a copy: the part from the file's start that a
/// reader asked for and the walkthrough let through.
struct Held {
    len: u64,
    /// The byte up to which a reader asked.
    asked: AtomicU64,
    /// Thousandths of the file the add-on may hold.
    let_through: AtomicU64,
    /// Wakes the app when either changed, as the watcher of a held map does.
    wake: Wake,
    closed: AtomicBool,
    identity: SourceIdentity,
    path: PathBuf,
}

impl Held {
    fn let_through(&self, thousandths: u64) {
        self.let_through.store(thousandths, Ordering::SeqCst);
        (self.wake)();
    }
}

/// The second reader of the copy (`preview::feed`): a read asks the add-on for its block.
struct Reads(Arc<Held>);

impl ByteSource for Reads {
    fn len(&self) -> u64 {
        self.0.len
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        let block = bsp_addon::block::BLOCK;
        let end = (offset / block + 1).saturating_mul(block).min(self.0.len);
        self.0.asked.fetch_max(end, Ordering::SeqCst);
        (self.0.wake)();
        Ok(buf.len().min(1))
    }

    fn identity(&self) -> &SourceIdentity {
        &self.0.identity
    }

    fn path(&self) -> &Path {
        &self.0.path
    }
}

/// The copy's stream: it says what the add-on holds.
struct Gated(Arc<Held>);

impl ui_editor::RemoteStream for Gated {
    fn fare(&self) -> ui_editor::Fare {
        ui_editor::Fare::Ready
    }

    fn buffered(&self) -> Option<ui_editor::Buffered> {
        let held = &self.0;
        let let_through = held.len * held.let_through.load(Ordering::SeqCst) / 1000;
        let reach = held.asked.load(Ordering::SeqCst).min(let_through);
        #[expect(clippy::cast_precision_loss, reason = "a share of a file of a few megabytes")]
        let share = reach as f32 / held.len as f32;
        let spans = if reach == 0 { Vec::new() } else { vec![(0.0, share)] };
        Some(ui_editor::Buffered { version: reach + 1, spans: spans.into() })
    }

    fn close(self: Box<Self>) {
        self.0.closed.store(true, Ordering::SeqCst);
    }
}

/// The percent the plate counts, while it counts.
fn buffering(stage: &Stage) -> Option<u32> {
    let said = stage.harness.state().preview.said()?;
    said.strip_prefix("Buffering ")?.strip_suffix('%')?.parse().ok()
}

/// Moves `clock` on by 100 ms `steps` times while the hover preview of `id` plays: the times
/// its cut came round to its start. Each step waits for the play to run on its picture first (a
/// piece's start holds for its first one, and a step made in that hold is not played), then for
/// the overlay to show the moment; no plate shows meanwhile.
fn play_on(stage: &mut Stage, clock: &ManualClock, id: ClipId, steps: usize) -> u32 {
    let shown = |stage: &Stage| {
        let overlay = stage.harness.state().library.overlay();
        overlay.filter(|(on, _, _)| *on == id).and_then(|(_, _, at)| at)
    };
    let (mut before, mut rounds) = (shown(stage), 0);
    for _step in 0..steps {
        stage.until("the play to run on its picture", |app| app.preview.runs());
        clock.advance(TimeSpan::from_millis(100));
        stage.until("the overlay at the clock's moment", |app| {
            let at = app.library.overlay().filter(|(on, _, _)| *on == id).and_then(|(.., at)| at);
            at != before
        });
        assert_eq!(stage.harness.state().preview.said(), None, "no plate while the loop plays");
        let at = shown(stage);
        assert!(at.is_some(), "the picture stays");
        rounds += u32::from(at < before);
        before = at;
    }
    rounds
}

/// Regression: the hover preview of a cloud clip showed no buffering and played frames as they
/// came. Now the overlay says how far the wait came, its first frame shows only once the piece is
/// held, and the loop after that never waits again.
#[test]
fn a_cloud_preview_waits_under_its_plate_until_the_piece_is_held_and_then_loops_without_a_wait() {
    let OnACopy { mut stage, clip: id, card, away, clock } = on_a_copy("preview-buffers");
    let held = Arc::new(Held {
        len: std::fs::metadata(&away).unwrap().len(),
        asked: AtomicU64::new(0),
        let_through: AtomicU64::new(0),
        wake: stage.wakes.wake(),
        closed: AtomicBool::new(false),
        identity: SourceIdentity::new(b"the copy").unwrap(),
        path: away.clone(),
    });
    let copy = Arc::clone(&held);
    stage.harness.state_mut().preview.set_remote(Arc::new(move |_| {
        let feed: Box<dyn ByteSource> = Box::new(Reads(Arc::clone(&copy)));
        let stream = Box::new(Gated(Arc::clone(&copy)));
        Ok(Remote { clip: ui_player::ClipSource::File(away.clone()), feed: Some(feed), stream })
    }));
    let shown = |stage: &Stage| {
        let overlay = stage.harness.state().library.overlay();
        overlay.filter(|(on, _, _)| *on == id).and_then(|(_, _, at)| at)
    };

    // Nothing is held: the plate counts from nothing, and no frame of the stream shows.
    stage.move_to(card.center());
    stage.until("the wait to be counted", |app| app.preview.said() == Some("Buffering 0%"));
    assert_eq!(shown(&stage), None, "no frame before the piece is held");
    stage.until("the reader to ask for the piece", |_| {
        held.asked.load(Ordering::SeqCst) == held.len
    });
    assert!(stage.harness.query_by_label("Buffering 0%").is_some(), "the plate is on screen");

    // The add-on holds more and more: the count rises, the picture still waits.
    let mut last = 0;
    for let_through in [300, 600, 900] {
        held.let_through(let_through);
        stage.until("the count to rise", |app| {
            let said = app.preview.said().and_then(|said| said.strip_prefix("Buffering "));
            said.is_some_and(|count| count != format!("{last}%"))
        });
        let count = buffering(&stage).expect("the plate counts");
        assert!(count > last && count < 100, "{last}% then {count}% at {let_through}");
        assert_eq!(shown(&stage), None, "no frame at {count}%");
        last = count;
        if let_through == 600 {
            for (theme, name) in
                [(Theme::Dark, "Hover-buffering-dark"), (Theme::Light, "Hover-buffering-light")]
            {
                ui_theme::theme::activate(&stage.harness.ctx, theme);
                stage.harness.run();
                shots::save(&mut stage.harness, name).unwrap();
            }
        }
    }
    assert_eq!(stage.harness.state().preview.holds(), 1, "one wait: the first fill");

    // The piece is held whole: the plate goes and the stream's frames play.
    held.let_through(1000);
    stage.until("the piece to play", |app| app.preview.said().is_none());
    stage.until("its frame in the overlay", |app| {
        let at = app.library.overlay().is_some_and(|(on, _, at)| on == id && at.is_some());
        at && app.preview.runs()
    });
    assert!(stage.harness.query_by_label_contains("Buffering").is_none(), "no plate on a play");
    for (theme, name) in
        [(Theme::Dark, "Hover-buffered-dark"), (Theme::Light, "Hover-buffered-light")]
    {
        ui_theme::theme::activate(&stage.harness.ctx, theme);
        stage.harness.run();
        shots::save(&mut stage.harness, name).unwrap();
    }

    let rounds = play_on(&mut stage, &clock, id, 80);
    assert!(rounds >= 2, "the cut came round {rounds} times in eight seconds");
    assert_eq!(stage.harness.state().preview.holds(), 1, "no wait after the first fill");

    stage.move_to(egui::pos2(card.right() + 300.0, card.bottom() + 200.0));
    stage.until("the preview to let go", |app| app.preview.clip().is_none());
    assert!(held.closed.load(Ordering::SeqCst), "the stream closed with the preview");
}

/// A copy that does not open (the storage refused the key): the overlay stays on the stored
/// picture and says why in one line; nothing plays and nothing counts.
#[test]
fn a_copy_that_is_refused_leaves_the_picture_under_one_quiet_line() {
    const REFUSED: &str = "Backblaze B2 refused the key (403). Check it in Settings.";
    let OnACopy { mut stage, clip: id, card, .. } = on_a_copy("preview-refused");
    let opens = Arc::new(AtomicU32::new(0));
    let opened = Arc::clone(&opens);
    stage.harness.state_mut().preview.set_remote(Arc::new(move |_| {
        opened.fetch_add(1, Ordering::SeqCst);
        Err(REFUSED.to_owned())
    }));
    stage.move_to(card.center());
    stage.until("the copy's sentence", |app| app.preview.said() == Some(REFUSED));
    stage.settle();
    let app = stage.harness.state();
    assert_eq!(app.preview.said(), Some(REFUSED), "the line stays");
    assert!(!app.preview.streams(), "nothing plays");
    let overlay = app.library.overlay().expect("the overlay stays open");
    assert_eq!((overlay.0, overlay.2), (id, None), "on the stored picture");
    assert_eq!(opens.load(Ordering::SeqCst), 1, "one try for the rest, no loop of them");
    assert!(stage.harness.query_by_label(REFUSED).is_some(), "the line is on screen");
    for (theme, name) in
        [(Theme::Dark, "Hover-refused-dark"), (Theme::Light, "Hover-refused-light")]
    {
        ui_theme::theme::activate(&stage.harness.ctx, theme);
        stage.harness.run();
        shots::save(&mut stage.harness, name).unwrap();
    }
    stage.check_frame();
}

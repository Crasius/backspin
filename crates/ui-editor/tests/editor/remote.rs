//! A clip only on a copy (`ui_editor::RemoteClip`): the stage opens it through the app's opener on
//! a thread of its own and says "Connecting to …" meanwhile, plays what the opener brought, says
//! "Buffering…" while the stream waits, shows a lost stream's or a failed open's sentence with "Try
//! again", and in Trim works as on a file: its two saves go to the app as plans, and the app's job
//! shows as one line over the picture's foot.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use bsp_model::time::TimeSpan;
use egui::Key;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_editor::{
    Buffered, CopyJob, CopySave, EditorAction, Fare, JobState, Labels, Mode, Neighbour, OpenClip,
    Opened, Opener, RemoteClip, RemoteStream,
};
use ui_player::{ClipSource, PlayerState};
use ui_theme::test_support::shots;

use crate::rig::{BOARD, Rig, Setup};

const PLACE: &str = "Backblaze B2";

/// The stream's handle: how it fares is the test's to say.
struct Stream(Arc<Mutex<Fare>>);

impl RemoteStream for Stream {
    fn fare(&self) -> Fare {
        self.0.lock().unwrap().clone()
    }

    fn close(self: Box<Self>) {}
}

/// What the opener does and how often it ran.
struct Copy {
    fare: Arc<Mutex<Fare>>,
    opens: Arc<AtomicU32>,
    /// Each open waits for one message here (the test lets it through).
    gate: Option<Arc<Mutex<mpsc::Receiver<()>>>>,
    /// The open fails with this sentence instead.
    fails: Option<&'static str>,
}

impl Copy {
    fn opener(&self, rig: &Rig) -> Opener {
        let video = rig.entry.video_path.clone();
        let (fare, opens, gate, fails) =
            (Arc::clone(&self.fare), Arc::clone(&self.opens), self.gate.clone(), self.fails);
        Arc::new(move || -> Opened {
            opens.fetch_add(1, Ordering::SeqCst);
            if let Some(gate) = &gate {
                gate.lock().unwrap().recv().map_err(|_| "the test ended".to_owned())?;
            }
            if let Some(sentence) = fails {
                return Err(sentence.into());
            }
            let stream: Box<dyn RemoteStream> = Box::new(Stream(Arc::clone(&fare)));
            Ok((ClipSource::File(video.clone()), stream))
        })
    }
}

fn copy() -> Copy {
    Copy {
        fare: Arc::new(Mutex::new(Fare::Ready)),
        opens: Arc::new(AtomicU32::new(0)),
        gate: None,
        fails: None,
    }
}

fn open(rig: &mut Rig, copy: &Copy) {
    let open = copy.opener(rig);
    let entry = rig.entry.clone();
    let clip =
        OpenClip { title: "Mirage".to_owned(), entry, previous: None, next: None, place: None };
    rig.editor().open_remote(clip, RemoteClip { label: PLACE.into(), open, strip: None });
}

fn shows(rig: &Rig, text: &str) -> bool {
    rig.harness.query_by_label(text).is_some()
}

#[test]
fn a_copy_connects_plays_and_says_when_it_buffers_or_is_lost() {
    let mut rig = Rig::new("remote-plays", BOARD, Setup::labels(Labels::Off));
    let (let_through, gate) = mpsc::channel();
    let copy = Copy { gate: Some(Arc::new(Mutex::new(gate))), ..copy() };
    open(&mut rig, &copy);
    rig.settle_on_label(&format!("Connecting to {PLACE}\u{2026}"));
    let_through.send(()).unwrap();
    rig.settle("the copy's first frame", |shell| shell.editor().player().shown().is_some());
    rig.harness.step();
    assert!(!shows(&rig, &format!("Connecting to {PLACE}\u{2026}")), "it plays");
    *copy.fare.lock().unwrap() = Fare::Buffering;
    rig.settle_on_label("Buffering\u{2026}");
    let lost = "The connection to the copy was lost.";
    *copy.fare.lock().unwrap() = Fare::Lost(lost.into());
    rig.settle_on_label(lost);
    rig.harness.get_by_role_and_label(Role::Button, "Try again").click();
    rig.harness.step();
    *copy.fare.lock().unwrap() = Fare::Ready;
    let_through.send(()).unwrap();
    let opens = Arc::clone(&copy.opens);
    rig.settle("Try again to open the copy anew", move |shell| {
        opens.load(Ordering::SeqCst) == 2 && shell.editor().player().shown().is_some()
    });
}

#[test]
fn a_failed_open_says_why_and_try_again_opens_anew() {
    let mut rig = Rig::new("remote-fails", BOARD, Setup::labels(Labels::Off));
    let why = "Private Cloud is switched off.";
    let copy = Copy { fails: Some(why), ..copy() };
    open(&mut rig, &copy);
    rig.settle_on_label(why);
    assert_eq!(copy.opens.load(Ordering::SeqCst), 1, "one open said why");
    rig.harness.get_by_role_and_label(Role::Button, "Try again").click();
    rig.harness.step();
    rig.settle("a second open", |_| copy.opens.load(Ordering::SeqCst) == 2);
}

/// Regression: "Try again" left a clip standing that was to play when its copy failed, or played when that was
/// lost.
#[test]
fn a_copy_that_was_to_play_or_played_plays_on_after_try_again() {
    let mut rig = Rig::new("remote-plays-on", BOARD, Setup::labels(Labels::Off));
    let entry = crate::fixture::clip_entry(rig.dir.path(), "Round 4", 8);
    let next = Neighbour { entry: entry.clone(), here: false, title: "Round 4".to_owned() };
    let (first, title) = (rig.entry.clone(), "Mirage".to_owned());
    rig.open_clip(OpenClip { entry: first, title, previous: None, next: Some(next), place: None });
    rig.press(Key::Space);
    rig.press(Key::ArrowRight);
    let fare = Arc::new(Mutex::new(Fare::Ready));
    let opens = Arc::new(AtomicU32::new(0));
    let (told, counted, video) = (Arc::clone(&fare), Arc::clone(&opens), entry.video_path.clone());
    let why = "The storage does not answer.";
    let open: Opener = Arc::new(move || -> Opened {
        if counted.fetch_add(1, Ordering::SeqCst) == 0 {
            return Err(why.into());
        }
        let stream: Box<dyn RemoteStream> = Box::new(Stream(Arc::clone(&told)));
        Ok((ClipSource::File(video.clone()), stream))
    });
    let title = "Round 4".to_owned();
    let clip = OpenClip { title, entry, previous: None, next: None, place: None };
    rig.editor().open_remote(clip, RemoteClip { label: PLACE.into(), open, strip: None });
    let mut tries_again = |why: &str, times: u32, state: PlayerState| {
        rig.settle_on_label(why);
        rig.harness.get_by_role_and_label(Role::Button, "Try again").click();
        rig.harness.step();
        *fare.lock().unwrap() = Fare::Ready;
        let opened = Arc::clone(&opens);
        rig.settle("the copy opened anew", move |shell| {
            let player = shell.editor().player();
            opened.load(Ordering::SeqCst) == times && player.shown().is_some()
        });
        rig.harness.run_steps(2);
        assert_eq!(rig.shell().editor().player().state(), state, "open {times}");
        if times == 3 {
            rig.press(Key::Space);
        }
        *fare.lock().unwrap() = Fare::Lost(why.into());
    };
    tries_again(why, 2, PlayerState::Playing);
    tries_again(why, 3, PlayerState::Playing);
    tries_again(why, 4, PlayerState::Ready);
}

/// An add-on's `open_clip_at` on a clip that is only on a copy: it is asked for long before the copy
/// is open.
#[test]
fn a_time_said_while_the_copy_connects_is_where_the_clip_stands() {
    let mut rig = Rig::new("remote-at", BOARD, Setup::labels(Labels::Off));
    let (let_through, gate) = mpsc::channel();
    let copy = Copy { gate: Some(Arc::new(Mutex::new(gate))), ..copy() };
    open(&mut rig, &copy);
    rig.settle_on_label(&format!("Connecting to {PLACE}\u{2026}"));
    let at = TimeSpan::from_millis(400);
    rig.editor().seek(at);
    let_through.send(()).unwrap();
    rig.settle("the copy's frame", |shell| shell.editor().player().shown().is_some());
    assert_eq!(rig.editor().player().position(), at);
}

fn click(rig: &mut Rig, label: &str) {
    rig.harness.get_by_role_and_label(Role::Button, label).click();
    rig.harness.run_steps(3);
}

/// Trim on a copy fetches the clip quietly, trims and uploads it again, with its progress shown.
/// Trim on a copy has live handles and no "Bring back"; each save goes to the app as the plan it
/// would have run on a file, the copy plays on, and the app's job shows as one line with its step,
/// its numbers, Stop, and a failure's way out.
#[test]
fn trim_on_a_copy_hands_its_saves_to_the_app_and_shows_the_job() {
    for is_light in [false, true] {
        let setup = Setup { is_light, ..Setup::labels(Labels::Off) };
        let mut rig = Rig::new("remote-trim", egui::vec2(1280.0, 800.0), setup);
        let copy = copy();
        open(&mut rig, &copy);
        rig.settle("the copy's first frame", |shell| shell.editor().player().shown().is_some());
        rig.press(Key::E);
        assert_eq!(rig.shell().editor().mode(), Mode::Trim);
        rig.harness.step();
        assert!(!shows(&rig, "Bring back to this PC"), "nothing to bring back first");

        // The handles work on the stream: a seek and "Set start".
        let (start, _) = rig.shell().editor().trim().unwrap();
        let middle = rig.strip_at(0.5);
        rig.click_at(middle);
        rig.settle("the seek", |shell| {
            shell.editor().player().shown().is_some_and(|shown| shown.index > 0)
        });
        rig.press(Key::I);
        let (set, _) = rig.shell().editor().trim().unwrap();
        assert!(set > start, "Set start moved the start: {set:?}");

        let id = rig.entry.id;
        let opens = rig.shell().editor().player_opens();
        click(&mut rig, "Trim this clip");
        click(&mut rig, "Trim clip");
        let cut = |action: &EditorAction| {
            matches!(action, EditorAction::TrimCopy { clip, save: CopySave::Cut(plan) }
                if *clip == id && plan.in_at == set)
        };
        assert!(rig.took(cut), "the cut's plan goes to the app");
        assert!(rig.shell().editor().player().shown().is_some(), "the copy plays on");
        assert_eq!(rig.shell().editor().player_opens(), opens, "nothing reopened");
        assert_eq!(rig.last_update(), None, "nothing is written here");
        click(&mut rig, "Save as new clip");
        let new = |action: &EditorAction| {
            matches!(action, EditorAction::TrimCopy { clip, save: CopySave::New(plan) }
                if *clip == id && plan.in_at == set)
        };
        assert!(rig.took(new), "the new clip's plan goes to the app");

        let theme = if is_light { "light" } else { "dark" };
        job_line(&mut rig, id, theme);
    }
}

/// The app's job on the open clip, step by step: the line's words, its buttons, the saves at
/// rest, a shot of each step, and what "Try again" and "Dismiss" ask of the app.
fn job_line(rig: &mut Rig, id: bsp_model::ids::ClipId, theme: &str) {
    let lost = "The cloud storage cannot be reached. Check the connection and try again.";
    let steps = [
        ("get", "Getting the clip\u{2026} 62 %", Some(0.62), JobState::Running { stops: true }),
        ("trim", "Trimming\u{2026}", None, JobState::Running { stops: false }),
        (
            "upload",
            "Uploading\u{2026} 41 % \u{b7} 22.5 MB/s",
            Some(0.41),
            JobState::Running { stops: true },
        ),
        ("wait", "Waits: game running", None, JobState::Running { stops: true }),
        ("failed", lost, None, JobState::Failed),
        ("done", "Trimmed", None, JobState::Done { opacity: 1.0 }),
    ];
    for (name, words, fraction, state) in steps {
        let job = CopyJob { words: words.to_owned(), fraction, state };
        rig.editor().set_copy_job(Some(job));
        rig.settle_on_label(words);
        let has = |rig: &Rig, label: &str| {
            rig.harness.query_by_role_and_label(Role::Button, label).is_some()
        };
        let (can_stop, failed) =
            (state == JobState::Running { stops: true }, state == JobState::Failed);
        assert_eq!(has(rig, "Stop"), can_stop, "{name}: Stop");
        assert_eq!((has(rig, "Try again"), has(rig, "Dismiss")), (failed, failed), "{name}");
        let rests = rig
            .harness
            .get_by_role_and_label(Role::Button, "Trim this clip")
            .accesskit_node()
            .is_disabled();
        let done = matches!(state, JobState::Done { .. });
        assert_eq!(rests, !done, "{name}: one job a clip");
        shots::save(&rig.harness, &format!("CopyTrim-{name}-{theme}")).unwrap();
    }
    let failed = CopyJob { words: lost.to_owned(), fraction: None, state: JobState::Failed };
    rig.editor().set_copy_job(Some(failed));
    rig.settle_on_label(lost);
    click(rig, "Try again");
    assert!(rig.took(|action| *action == EditorAction::CopyTrimAgain(id)));
    assert!(!rig.took(|action| *action == EditorAction::StopCopyTrim(id)));
    click(rig, "Dismiss");
    assert!(rig.took(|action| *action == EditorAction::StopCopyTrim(id)));
}

/// A stream that holds the first half of its copy.
struct Half;

impl RemoteStream for Half {
    fn fare(&self) -> Fare {
        Fare::Ready
    }

    fn buffered(&self) -> Option<Buffered> {
        Some(Buffered { version: 1, spans: Arc::new([(0.0, 0.5)]) })
    }

    fn close(self: Box<Self>) {}
}

/// The band of the buffered half in the frame drawn last: a bar from the strip's left to the
/// moment the half of the copy's bytes plays at (not the strip's middle: the fixture's index
/// stands before its first frame), with its dark hairline above; where its foot stands.
fn band_foot(rig: &Rig) -> Option<f32> {
    let strip = rig.places().strip;
    let clip = rig.shell().editor().player().clip()?;
    let half = clip.byte_times.time_share(0.5);
    assert!((half - 0.5).abs() > 0.001, "the fixture's bytes are not even over its time: {half}");
    let end = strip.left() + strip.width() * half;
    let near = |a: f32, b: f32| (a - b).abs() < 0.01;
    let spans = |rect: &egui::Rect| near(rect.left(), strip.left()) && near(rect.right(), end);
    let rects: Vec<egui::Rect> = rig
        .harness
        .output()
        .shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            egui::Shape::Rect(shape) if spans(&shape.rect) => Some(shape.rect),
            _ => None,
        })
        .collect();
    let bar = rects.iter().find(|rect| near(rect.height(), 4.0))?;
    let has_edge =
        rects.iter().any(|rect| near(rect.height(), 1.0) && near(rect.bottom(), bar.top()));
    has_edge.then_some(bar.bottom())
}

/// Regression: the buffered band showed in the Viewer and not in Trim, where it lay inside the kept
/// part's opaque border. Both pages draw it from the same spans; Trim's stands on the border.
#[test]
fn the_buffered_band_shows_on_the_viewers_strip_and_on_trims() {
    for is_light in [false, true] {
        let setup = Setup { is_light, ..Setup::labels(Labels::Off) };
        let mut rig = Rig::new("remote-band", egui::vec2(1280.0, 800.0), setup);
        let video = rig.entry.video_path.clone();
        let open: Opener = Arc::new(move || -> Opened {
            Ok((ClipSource::File(video.clone()), Box::new(Half) as Box<dyn RemoteStream>))
        });
        let entry = rig.entry.clone();
        let clip =
            OpenClip { title: "Mirage".to_owned(), entry, previous: None, next: None, place: None };
        rig.editor().open_remote(clip, RemoteClip { label: PLACE.into(), open, strip: None });
        rig.settle("the copy's first frame", |shell| shell.editor().player().shown().is_some());
        rig.harness.step();
        let strip = rig.places().strip;
        assert_eq!(band_foot(&rig), Some(strip.bottom()), "the Viewer: along the strip's foot");
        let theme = if is_light { "light" } else { "dark" };
        shots::save(&rig.harness, &format!("Band-viewer-{theme}")).unwrap();
        rig.press(Key::E);
        assert_eq!(rig.shell().editor().mode(), Mode::Trim);
        rig.harness.step();
        let strip = rig.places().strip;
        let border = ui_theme::theme::tokens::KEPT_BORDER;
        assert_eq!(band_foot(&rig), Some(strip.bottom() - border), "Trim: on the kept border");
        shots::save(&rig.harness, &format!("Band-trim-{theme}")).unwrap();
    }
}

/// A copy whose every read fails: what the player gets from a stream its storage refuses.
struct Refused(bsp_media::SourceIdentity, std::path::PathBuf);

impl bsp_media::ByteSource for Refused {
    fn len(&self) -> u64 {
        1 << 20
    }

    fn read_at(&self, _offset: u64, _buf: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("the stream ended"))
    }

    fn identity(&self) -> &bsp_media::SourceIdentity {
        &self.0
    }

    fn path(&self) -> &std::path::Path {
        &self.1
    }
}

/// Regression: Trim on a cloud clip whose storage refused every read: the player's card of a file
/// ("This clip does not play — Windows could not read the clip file. Check the drive and try
/// again.", "Try again", "Show in folder") and over it the stream's own panel with a second "Try
/// again". A clip on a copy shows one message, the stream's sentence, and one button, on both
/// pages; "Try again" opens the copy anew at the moment the clip stood at.
#[test]
fn a_lost_copy_shows_one_message_and_one_try_again() {
    let refused =
        "The cloud storage refused the access. Test the connection in the Cloud settings.";
    for is_light in [false, true] {
        let setup = Setup { is_light, ..Setup::labels(Labels::Off) };
        let mut rig = Rig::new("remote-one-message", egui::vec2(1280.0, 800.0), setup);
        let fare = Arc::new(Mutex::new(Fare::Lost(refused.into())));
        let opens = Arc::new(AtomicU32::new(0));
        let video = rig.entry.video_path.clone();
        let (told, counted) = (Arc::clone(&fare), Arc::clone(&opens));
        let open: Opener = Arc::new(move || -> Opened {
            let stream: Box<dyn RemoteStream> = Box::new(Stream(Arc::clone(&told)));
            // The first open is refused; the next ones play.
            if counted.fetch_add(1, Ordering::SeqCst) == 0 {
                let identity = bsp_media::SourceIdentity::new(b"refused").unwrap();
                let source = Box::new(Refused(identity, video.clone()));
                return Ok((ClipSource::Bytes { source, layout: None }, stream));
            }
            Ok((ClipSource::File(video.clone()), stream))
        });
        let entry = rig.entry.clone();
        let clip =
            OpenClip { title: "Mirage".to_owned(), entry, previous: None, next: None, place: None };
        rig.editor().open_remote(clip, RemoteClip { label: PLACE.into(), open, strip: None });
        rig.settle("the player's failure", |shell| {
            matches!(shell.editor().player().state(), ui_player::PlayerState::Failed(_))
        });
        let theme = if is_light { "light" } else { "dark" };
        for (page, name) in [(Mode::Viewer, "viewer"), (Mode::Trim, "trim")] {
            if page == Mode::Trim {
                rig.press(Key::E);
            }
            assert_eq!(rig.shell().editor().mode(), page);
            rig.settle_on_label(refused);
            let buttons = rig.harness.query_all_by_label("Try again").count();
            assert_eq!(buttons, 1, "{name}: one way out");
            for alien in ["This clip does not play", "Open folder"] {
                assert!(!shows(&rig, alien), "{name}: {alien:?} is a file's, not a copy's");
            }
            // The header keeps its own button; the picture offers none.
            let picture = rig.places().picture;
            let in_picture = rig
                .harness
                .query_all_by_label("Show in folder")
                .filter(|node| picture.contains(node.rect().center()))
                .count();
            assert_eq!(in_picture, 0, "{name}: \"Show in folder\" is a file's way out");
            let file = "Windows could not read the clip file. Check the drive and try again.";
            assert!(!shows(&rig, file), "{name}: no second layer");
            shots::save(&rig.harness, &format!("Lost-{name}-{theme}")).unwrap();
        }
        *fare.lock().unwrap() = Fare::Ready;
        rig.harness.get_by_role_and_label(Role::Button, "Try again").click();
        rig.harness.step();
        rig.settle("the copy opened anew", |shell| shell.editor().player().shown().is_some());
        assert_eq!(opens.load(Ordering::SeqCst), 2);
        assert!(!shows(&rig, refused));

        // Lost while it stands in the clip: "Try again" comes back to that moment.
        let middle = rig.strip_at(0.5);
        rig.click_at(middle);
        rig.settle("the seek", |shell| {
            shell.editor().player().shown().is_some_and(|shown| shown.index > 0)
        });
        let stood = rig.shell().editor().player().shown().unwrap().index;
        *fare.lock().unwrap() = Fare::Lost(refused.into());
        rig.settle_on_label(refused);
        rig.harness.get_by_role_and_label(Role::Button, "Try again").click();
        rig.harness.step();
        rig.harness.step();
        *fare.lock().unwrap() = Fare::Ready;
        let opened = Arc::clone(&opens);
        rig.settle("the moment it stood at", move |shell| {
            opened.load(Ordering::SeqCst) == 3
                && shell.editor().player().shown().is_some_and(|shown| shown.index == stood)
        });
    }
}

//! Who hears of which course the clip takes, on a player without threads, and the thread of a film beside it.

use std::path::Path;
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::{Sender, channel};

use bsp_media::test_support::{TempDir, write_clip};

use bsp_model::time::{ManualClock, Timestamp, WallTime};

use super::follower::tests::Tape;
use super::*;
use crate::audio::shared::Shared as Sound;
use crate::decode::{DecodeThread, Delivered, Role};
use crate::player::turn::{Word, head, turn};
use crate::player::{Marks, inbox, rest, tests};
use crate::rate::{Rate, Speed};
use crate::render::{Colour, Picture as Shown};

/// A clip of 3 s at 30 fps, paused, and somebody who follows it.
struct Rig {
    clock: Arc<ManualClock>,
    core: Core,
    rung: Arc<AtomicUsize>,
    bell: Wake,
}

impl Rig {
    fn new() -> Self {
        let zero = (Timestamp::from_hns(0), WallTime::from_unix_millis(0));
        let clock = Arc::new(ManualClock::new(zero.0, zero.1));
        let mut core = tests::player(&clock, &Arc::new(Sound::new(48_000)));
        core.decode = Some(DecodeThread::detached().0);
        let rung = Arc::new(AtomicUsize::new(0));
        let own = Arc::clone(&rung);
        let bell: Wake = Arc::new(move || {
            own.fetch_add(1, Ordering::SeqCst);
        });
        follow(&mut core, &bell);
        Self { clock, core, rung, bell }
    }

    fn bring(&mut self, index: usize, role: Role) {
        bring(&mut self.core, index, role);
    }

    /// Turns the player and says how often it rang since the last time, and where the clip is.
    fn heard(&mut self) -> (usize, TimeSpan, i64) {
        turn(&mut self.core);
        let Course { at, pace, .. } = course(&self.core);
        (self.rung.swap(0, Ordering::SeqCst), at, pace)
    }
}

/// The decode thread brings picture `index`, and the desktop takes it.
fn bring(core: &mut Core, index: usize, role: Role) {
    let frame = bsp_media::Frame::full_chroma(2, 2, 8, 0, vec![0; 12]).expect("a frame");
    let picture = Shown::host(frame, Colour::of(None), index);
    let generation = core.generation;
    inbox::deliver(core, Delivered { generation, index, role, picture });
    if let Some(chosen) = turn(core).picture {
        core.accept(chosen.picture.index());
    }
}

fn ms(millis: i64) -> TimeSpan {
    TimeSpan::from_millis(millis)
}

#[test]
fn a_follower_hears_of_every_other_course_and_of_none_while_the_clip_plays_on() {
    let mut rig = Rig::new();
    rig.core.seek(ms(1_000));
    rig.heard();
    assert_eq!(rig.heard(), (0, ms(1_000), 0));
    rig.bring(30, Role::Shown);
    rig.heard();
    // The next picture is asked for; until the desktop has it, the clip stands on the last.
    rig.core.step(1);
    assert_eq!(course(&rig.core).at, ms(1_000));
    rig.heard();
    rig.bring(31, Role::Shown);
    let (rings, at, _) = rig.heard();
    assert_eq!((rings, at), (1, rig.core.shown().expect("a picture").at));
    assert_ne!(at, ms(1_000));

    // Two times as fast at one and a half the speed; its clock waits for its first picture.
    rig.core.set_speed(Speed::ALL[5]);
    rig.core.set_rate(Rate::Forward2);
    assert_eq!(course(&rig.core).pace, 0);
    rig.heard();
    rig.bring(32, Role::Play);
    let pace = 2 * i64::from(rig.core.speed().percent());
    assert_eq!(rig.heard(), (1, at, pace));
    rig.clock.advance(ms(100));
    assert_eq!(rig.heard(), (0, at + ms(pace), pace), "it goes on by itself");
    rig.core.set_rate(Rate::Back1);
    rig.clock.advance(ms(100));
    assert_eq!(rig.heard().0, 1);
    rig.core.seek(ms(2_000));
    assert_eq!((rig.heard().0, rig.heard().0), (1, 0), "a jump");
}

#[test]
fn a_follower_hears_when_the_pictures_go_and_when_the_clip_does() {
    let mut rig = Rig::new();
    rig.bring(0, Role::Shown);
    rig.heard();
    let dark = |rig: &Rig| (course(&rig.core).is_dark, course(&rig.core).is_unseen);
    assert_eq!(dark(&rig), (false, false));
    rig.core.set_unseen(true);
    assert_eq!((rig.heard().0, dark(&rig)), (1, (false, true)));
    rest::rest(&mut rig.core);
    assert_eq!((rig.heard().0, dark(&rig)), (1, (true, true)));
    rest::fail(&mut rig.core, FailReason::Decoder);
    assert_eq!(dark(&rig), (true, true));

    // Another one left without a word.
    let gone: Wake = Arc::new(|| unreachable!("nobody hears it"));
    follow(&mut rig.core, &gone);
    drop(gone);
    rig.core.set_unseen(false);
    rig.heard();
    assert_eq!(rig.core.followers.bells.len(), 1);
    let number = rig.core.clip_number();
    rig.core.close();
    assert_eq!(rig.rung.load(Ordering::SeqCst), 1, "it looks whether its clip is there");
    assert!(!rig.core.holds(number) && Arc::weak_count(&rig.bell) == 0);
}

/// The film's thread until it rests; whether it had the window draw.
fn draws(film: &mut Follower<Tape>, core: &mut Core) -> bool {
    let mut is_drawn = false;
    loop {
        let course = course(core);
        match film.turn(&course) {
            Next::Show(_) => draw_playhead(core, film.next_at(&course)),
            Next::Clear => core.look(),
            Next::Fail(why) => unreachable!("{why:?}"),
            Next::Again => continue,
            Next::Rest(_) => return is_drawn,
        }
        is_drawn = true;
    }
}

/// The playhead moves a step every 40 ms. Whatever film lies over the clip, each step is drawn while it
/// lasts; the playhead asks for none of them where the film's pictures do that.
#[test]
fn the_playhead_goes_along_with_a_film_only_where_that_draws_each_of_its_steps() {
    // Whole ones: a film's picture may come at the very end of a step.
    const STEPS: i64 = 73;
    // The film's pictures a second and their number, when it begins and how often its thread comes to turn.
    let cases = [
        ("60 a second", (60, 180), 0, 1, true),
        ("30 a second", (30, 90), 0, 1, true),
        ("10 a second", (10, 30), 0, 1, false),
        ("a single picture", (1, 1), 0, 1, false),
        ("it ends before the clip", (60, 60), 0, 1, false),
        ("it begins after the clip", (60, 60), 1_500, 1, false),
        ("its pictures are late", (60, 180), 0, 90, false),
    ];
    for (name, (fps, pictures), start, comes_every, is_enough) in cases {
        let Rig { clock, mut core, .. } = Rig::new();
        let every = TimeSpan::from_secs(60);
        core.watch(Some(Marks {
            every,
            at: vec![],
            head: Some(ms(40)),
            over: vec![],
            turns: vec![],
        }));
        core.set_rate(Rate::Forward2);
        bring(&mut core, 0, Role::Play);
        core.look();
        let mut film = Follower::new(Tape::new(fps, pictures), ms(start), None);
        let (mut drawn, mut asked) = (vec![0], 0);
        for at in 0..STEPS * 40 {
            // The player comes first: the film's thread has yet to say that its picture is due.
            let turned = turn(&mut core);
            asked += usize::from(turned.has_moved);
            let by_film = at % comes_every == 0 && draws(&mut film, &mut core);
            let step = head(&core).expect("it plays");
            if (turned.has_moved || by_film) && drawn.last() != Some(&step) {
                drawn.push(step);
            }
            // At twice the speed: a millisecond of the clip.
            clock.advance(TimeSpan::from_hns(5_000));
        }
        assert_eq!(drawn, (0..STEPS).collect::<Vec<_>>(), "{name}: every step");
        assert_eq!(asked == 0, is_enough, "{name}: the playhead asked {asked} times");
    }
}

/// The playhead moves a step every 40 ms and the clip has a picture every 33. Where each of them changes a layer
/// over the clip, the playhead is drawn with that, and it asks by itself for the steps nothing else brings.
#[test]
fn the_playhead_goes_along_with_a_layer_that_changes_with_the_pictures() {
    let (each, frame) = (TimeSpan::from_millis(1), |own: i64| ms(own * 1_000 / 30));
    let pictures = || (1..30).map(frame);
    for (name, over, is_enough) in [
        ("with each picture", pictures().collect::<Vec<_>>(), true),
        ("with none", vec![], false),
        ("until half a second", pictures().take(14).collect(), false),
    ] {
        let Rig { clock, mut core, .. } = Rig::new();
        core.watch(Some(over_the_picture(ms(40), over, vec![])));
        core.set_rate(Rate::Forward2);
        (0..30).for_each(|index| bring(&mut core, index, Role::Play));
        core.look();
        let (mut drawn, mut asked) = (vec![0], 0);
        for _ in 0..990 {
            let turned = turn(&mut core);
            asked += usize::from(turned.has_moved);
            let took = turned.picture.map(|own| core.accept(own.picture.index()));
            let is_drawn = turned.has_moved || took == Some(Word::Moves);
            let step = head(&core).expect("it plays");
            if is_drawn && drawn.last() != Some(&step) {
                drawn.push(step);
            }
            clock.advance(TimeSpan::from_hns(each.as_hns() / 2));
        }
        // A picture may come up to 33 ms after a step.
        let left_out = (0..24).filter(|step| !drawn.contains(step)).count();
        assert_eq!((left_out, asked == 0), (0, is_enough), "{name}: {asked} times, {drawn:?}");
    }
}

/// The marks of a page that draws for nothing but what lies over the picture.
fn over_the_picture(head: TimeSpan, over: Vec<TimeSpan>, turns: Vec<TimeSpan>) -> Marks {
    Marks { every: ms(60_000), at: vec![], head: Some(head), over, turns }
}

/// Regression: each picture that came due while the desktop took none had the playhead wait anew, so it stood.
#[test]
fn the_playhead_goes_by_itself_while_the_desktop_takes_no_picture() {
    let Rig { clock, mut core, .. } = Rig::new();
    let each = (1..30).map(|own| ms(own * 1_000 / 30)).collect();
    core.watch(Some(over_the_picture(ms(40), each, vec![])));
    core.set_rate(Rate::Forward2);
    (0..30).for_each(|index| bring(&mut core, index, Role::Play));
    core.look();
    let (mut stands, mut drawn) = (vec![0], vec![0]);
    while core.position() < ms(900) {
        // As the thread that shows the pictures: it comes again with the next one.
        let turned = turn(&mut core);
        let step = head(&core).expect("it plays");
        if stands.last() != Some(&step) {
            stands.push(step);
        }
        if turned.has_moved {
            drawn.push(step);
        }
        let next = turned.next.expect("another picture").as_nanos().div_ceil(100);
        clock.advance(TimeSpan::from_hns(i64::try_from(next).expect("a short while")));
    }
    assert!(stands.len() > 15 && drawn == stands, "{drawn:?} of {stands:?}");
}

/// Regression: the page was drawn when the position passed the time, still over the picture before it. It found
/// the layer not there, and nobody drew it again with the picture itself.
#[test]
fn the_page_hears_of_a_layer_that_comes_with_the_picture_it_comes_with() {
    let Rig { clock, mut core, .. } = Rig::new();
    core.watch(Some(over_the_picture(ms(60_000), vec![ms(50), ms(150)], vec![ms(50)])));
    core.set_rate(Rate::Forward2);
    (0..6).for_each(|index| bring(&mut core, index, Role::Play));
    core.look();
    let mut heard = Vec::new();
    // At twice the speed; the pictures show at 33, 67, 100, 133 and 167 ms.
    for at in [40, 60, 70, 110, 140, 170] {
        clock.advance(TimeSpan::from_hns((ms(at) - core.position()).as_hns() / 2));
        let turned = turn(&mut core);
        let took = turned.picture.map(|own| core.accept(own.picture.index()));
        heard.push((turned.is_news, took));
        if turned.is_news || took == Some(Word::News) {
            core.look();
        }
    }
    let (nothing, page, again) = (Some(Word::Nothing), Some(Word::News), Some(Word::Moves));
    let wanted = [nothing, None, page, nothing, nothing, again];
    assert_eq!(heard, wanted.map(|took| (false, took)));
}

#[test]
fn a_film_that_does_not_open_says_why_and_has_the_page_drawn_for_it() {
    let dir = TempDir::new("beside-gone");
    let mut core = Rig::new().core;
    let (told, hears) = channel();
    core.env.wake = Arc::new(move || told.send(()).expect("the test listens"));
    let core = Arc::new(Mutex::new(core));
    let film = Film { file: dir.join("gone.mp4"), start: TimeSpan::ZERO, shown: None };
    let beside = lay(&core, film).expect("a thread");
    hears.recv().expect("a word of it");
    assert_eq!(beside.failure(), Some(FailReason::Missing));
}

/// What the thread shows, by its samples; none for an empty place.
struct Told(Sender<Option<Vec<u8>>>);

fn samples((picture, _): &Shot) -> Vec<u8> {
    bsp_decode::download(picture, 0).expect("a picture on the card").data
}

impl Screen for Told {
    fn show(&self, shot: Shot) {
        self.0.send(Some(samples(&shot))).expect("the test listens");
    }

    fn clear(&self) {
        // Its last word, which nobody hears, is an empty place.
        let _the_test_is_over = self.0.send(None);
    }

    fn fail(&self) {
        unreachable!("the card plays it");
    }
}

/// The user scrubs a clip that stands, forward and back: beside each of its pictures the film's of that
/// moment, for a film whose pictures are stored as they are shown and for one where they are not.
#[test]
#[ignore = "gpu: needs a graphics card; run alone without game mode"]
fn a_film_has_the_picture_of_its_moment_after_every_jump() {
    let _hardware = bsp_decode::test_support::hardware();
    let dir = TempDir::new("beside-jumps");
    let own = dir.join("film.mp4");
    write_clip(&own, &[], None);
    let foreign = Path::new(env!("CARGO_MANIFEST_DIR"));
    let foreign = foreign.join("../bsp-decode/tests/fixtures/foreign/h264-b.mp4");
    for (file, count) in [(own, 90), (foreign, 24)] {
        let mut reel = Reel::open(&file).expect("a film");
        let pictures: Vec<Vec<u8>> = (0..count)
            .map(|index| {
                let step = |_| reel.step(index).expect("it decodes");
                samples(&(0..=index).find_map(step).expect("the picture"))
            })
            .collect();
        let mut rig = Rig::new();
        rig.core.followers = Followers::default();
        let (told, hears) = channel();
        let (shared, bell) = (Arc::new(Shared::default()), Arc::new(Bell::new().expect("a bell")));
        let wake: Wake = {
            let bell = Arc::clone(&bell);
            Arc::new(move || bell.ring())
        };
        // It began a fifth of a second before the clip.
        let film = Film { file, start: ms(-200), shown: None };
        let core = {
            follow(&mut rig.core, &wake);
            let number = rig.core.clip_number();
            (Arc::new(Mutex::new(rig.core)), number)
        };
        let thread = {
            let (core, shared) = (core.clone(), Arc::clone(&shared));
            std::thread::spawn(move || run((&core.0, core.1), &film, &Told(told), (&shared, &bell)))
        };
        // The player has no picture yet and stands at its beginning.
        assert_eq!(hears.recv().expect("a picture"), Some(pictures[6].clone()));
        // The clip and both films have 30 pictures a second.
        for at in [10, 2, 16, 15, 0, 9] {
            {
                let mut core = lock(&core.0);
                let moment = core.video().and_then(|video| video.time(at));
                core.seek(moment.expect("a picture"));
                bring(&mut core, at, Role::Shown);
            }
            assert_eq!(hears.recv().expect("a picture"), Some(pictures[at + 6].clone()), "{at}");
            assert!(turn(&mut lock(&core.0)).picture.is_none(), "the clip's own stays");
        }
        lock(&core.0).close();
        assert_eq!(hears.recv().expect("an empty place"), None);
        thread.join().expect("it ends with the clip");
    }
}

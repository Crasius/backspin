//! The window with Windows itself: a real one, its messages and Windows' own loops. The rules it
//! follows are tested beside them (`due`, `life`, `pace`); here is what only the real system shows.
//!
//! The window is the test's own, takes no focus, has no place in the taskbar and stands beyond every
//! display. It draws with Windows' software renderer (`super::make`), so no graphics card is needed.
//! The window's thread runs [`run`]. The test is the hand: it hears of every pass and blocks on the
//! one it waits for.

mod lost_tests;
mod measure_tests;
mod outside_tests;

use std::sync::atomic::AtomicU8;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};
use egui::{
    Align2, Color32, ColorImage, CornerRadius, FontId, Rect, Shape, TextureHandle, TextureOptions,
    ViewportCommand, pos2, vec2,
};
use winit::platform::windows::EventLoopBuilderExtWindows as _;

use super::due::Next;
use super::life::GRACE;
use super::*;
use crate::film::{Film, Place, Projected};
use crate::platform::chain::Alpha;
use crate::platform::hand::Hand;
use crate::platform::stuck::{self, Stuck};
use crate::{Frame, films};

/// A pass as the app under test saw it.
#[derive(Clone, Debug, PartialEq)]
struct Pass {
    /// The page's size, for a drawn pass; none for the logic alone.
    page: Option<[u32; 2]>,
    /// The window's size at that moment.
    window: [u32; 2],
    /// Where the app was told that the window stands.
    place: Option<egui::Pos2>,
    is_minimized: bool,
    is_asked_to_close: bool,
    /// The turns of the mouse wheel that came with it.
    wheel: usize,
    /// How often the app had to forget its pictures.
    starts: usize,
    /// Whether the picture of the page is on its way to the device.
    is_new_picture: bool,
}

/// What the app under test does in its next logic.
type Deed = Box<dyn FnOnce(&mut Probe, &egui::Context) + Send>;

/// A page with one picture, which tells of its passes and does what the test says.
struct Probe {
    window: Hand,
    passes: Sender<Pass>,
    deeds: Receiver<Deed>,
    picture: Option<TextureHandle>,
    /// How many times the pictures start over without this one, which is still on its way.
    escapes: usize,
    starts: usize,
    /// It does not let the window close, and wants a drawn pass instead.
    is_held_open: bool,
    /// Each frame brings another picture.
    is_loading: bool,
    /// A film below the page, and where.
    film: Option<(Film, Rect)>,
    /// The place of a bar over the page that moves by itself, which tells of each time it is drawn; it has
    /// a word below it that stands.
    bar: Option<(Arc<AtomicU8>, Sender<()>)>,
}

impl Probe {
    fn pass(&self, ctx: &egui::Context, page: Option<[u32; 2]>) -> Pass {
        let is_wheel = |event: &&egui::Event| matches!(event, egui::Event::MouseWheel { .. });
        ctx.input(|input| Pass {
            page,
            window: self.window.inside(),
            place: input.viewport().outer_rect.map(|rect| rect.min),
            is_minimized: input.viewport().minimized == Some(true),
            is_asked_to_close: input.viewport().close_requested(),
            wheel: input.events.iter().filter(is_wheel).count(),
            starts: self.starts,
            is_new_picture: false,
        })
    }

    fn tell(&self, pass: Pass) {
        // The test is over when nobody listens.
        let _is_over = self.passes.send(pass);
    }
}

impl App for Probe {
    fn logic(&mut self, ctx: &egui::Context) {
        while let Ok(deed) = self.deeds.try_recv() {
            deed(self, ctx);
        }
        if self.is_held_open && ctx.input(|input| input.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        }
        self.tell(self.pass(ctx, None));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &Frame<'_>) {
        let rect = ui.max_rect();
        if self.is_loading {
            self.picture = None;
        }
        let is_new_picture = self.picture.is_none();
        let picture = self.picture.get_or_insert_with(|| {
            let image = ColorImage::filled([4, 4], Color32::GREEN);
            ui.ctx().load_texture("probe", image, TextureOptions::LINEAR)
        });
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        ui.painter().image(picture.id(), rect, uv, Color32::WHITE);
        // From the font atlas, which is no picture of the app's.
        let (at, font) = (pos2(40.0, 60.0), FontId::proportional(20.0));
        ui.painter().text(at, Align2::LEFT_TOP, "Every glyph", font, Color32::BLACK);
        if let Some((film, place)) = &self.film {
            film.show(ui.painter(), *place, CornerRadius::ZERO);
        }
        if let Some((at, drawn)) = self.bar.clone() {
            let row = Rect::from_min_size(rect.min, vec2(rect.width(), 40.0));
            crate::live::paint(ui.painter(), row, move || {
                let _is_over = drawn.send(());
                let left = row.left() + f32::from(at.load(Ordering::Relaxed));
                let bar = Rect::from_min_size(pos2(left, row.top()), vec2(9.5, 60.0));
                vec![Shape::rect_filled(bar, 2, Color32::BLUE)]
            });
            let font = FontId::proportional(20.0);
            let word = ui.painter().layout_no_wrap("By itself".to_owned(), font, Color32::BLUE);
            crate::live::paint(ui.painter(), rect, move || {
                vec![Shape::galley(pos2(60.0, 90.0), Arc::clone(&word), Color32::BLUE)]
            });
        }
        let size = rect.size() * ui.ctx().pixels_per_point();
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a page")]
        let page = [size.x.round() as u32, size.y.round() as u32];
        self.tell(Pass { is_new_picture, ..self.pass(ui.ctx(), Some(page)) });
    }

    /// Tells of it as of a pass that draws nothing.
    fn forget_pictures(&mut self, ctx: &egui::Context) {
        self.starts += 1;
        match self.escapes.checked_sub(1) {
            Some(left) => self.escapes = left,
            None => self.picture = None,
        }
        self.tell(self.pass(ctx, None));
    }
}

/// A window that runs, and the test's hold on it.
struct Rig {
    clock: ManualClock,
    ctx: egui::Context,
    window: Hand,
    tell: Tell,
    passes: Receiver<Pass>,
    deeds: Sender<Deed>,
    thread: JoinHandle<Result<(), Problem>>,
}

impl Rig {
    /// Opens the window and waits for its first frame.
    fn open() -> Self {
        let rig = Self::open_on(Stuck::Not);
        rig.settle();
        rig
    }

    /// Opens the window on a desktop that is `stuck`, and waits until its first frame is drawn.
    fn open_on(stuck: Stuck) -> Self {
        let clock = ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0));
        let (passes, heard) = channel();
        let (deeds, done) = channel();
        let (opened, open) = channel();
        let own = clock.clone();
        let thread = std::thread::spawn(move || {
            let viewport = ViewportBuilder::default()
                .with_title("ui-shell test")
                .with_inner_size([400.0, 300.0])
                .with_position([-20_000.0, -20_000.0])
                .with_active(false)
                .with_taskbar(false);
            let mut events = EventLoop::<Event>::with_user_event();
            let events = events.with_any_thread(true).build()?;
            let tell = Tell::to(&events);
            let app = Box::new(move |ctx: &egui::Context, window: &Window| {
                let window = Hand::on(window);
                stuck::be(stuck);
                opened.send((ctx.clone(), window, tell)).expect("the test waits");
                Box::new(Probe {
                    window,
                    passes,
                    deeds: done,
                    picture: None,
                    escapes: 0,
                    starts: 0,
                    is_held_open: false,
                    is_loading: false,
                    film: None,
                    bar: None,
                }) as Box<dyn App>
            });
            let setup = Setup { viewport, clock: Arc::new(own), ahead: Ahead::none(), app };
            run_on(events, setup)
        });
        let (ctx, window, tell) = open.recv().expect("the window opens");
        let rig = Self { clock, ctx, window, tell, passes: heard, deeds, thread };
        rig.until(|pass| pass.page.is_some());
        rig
    }

    /// Blocks until a pass is as `is_wanted` says.
    fn until(&self, is_wanted: impl Fn(&Pass) -> bool) -> Pass {
        loop {
            let pass = self.passes.recv().expect("the window runs");
            // The output of a test that hangs here names what it heard last.
            eprintln!("{pass:?}");
            if is_wanted(&pass) {
                return pass;
            }
        }
    }

    /// Asks for a pass, a second after the last one, so neither the display's rhythm nor that of a
    /// window nobody sees holds it back.
    fn ask(&self) {
        self.clock.advance(TimeSpan::from_secs(1));
        self.ctx.request_repaint();
    }

    /// Has the app do `deed` in its next logic, and asks for that.
    fn have(&self, deed: impl FnOnce(&mut Probe, &egui::Context) + Send + 'static) {
        self.deeds.send(Box::new(deed)).expect("the window runs");
        self.ask();
    }

    /// Has the window's thread do `deed` to its window.
    fn meddle(&self, deed: impl FnOnce(&mut Open) + Send + 'static) {
        self.tell.tell(Event::Meddle(Box::new(deed)));
    }

    /// Blocks until nobody waits for a pass any more and the desktop has the last frame. The passes till
    /// then.
    fn settle(&self) -> Vec<Pass> {
        self.settle_as(true)
    }

    /// The same on a desktop that takes no frame.
    fn settle_stuck(&self) -> Vec<Pass> {
        self.settle_as(false)
    }

    fn settle_as(&self, is_shown: bool) -> Vec<Pass> {
        let mut passes = Vec::new();
        loop {
            let (tell, told) = channel();
            self.meddle(move |open| tell.send(open.rests()).expect("the test waits"));
            match told.recv().expect("the window runs") {
                (Next::Rest(None), has_last) if has_last || !is_shown => {
                    passes.extend(self.passes.try_iter());
                    return passes;
                }
                // Not a moment more: the window counts from its last frame how long it rests, and the
                // test from now on. On the window's thread, or the time would go by in the middle of a
                // frame the desktop just got room for, which would count as late.
                (Next::Rest(Some(at)), _) => {
                    let clock = self.clock.clone();
                    self.meddle(move |_open| clock.advance(at - clock.now()));
                }
                // It is drawn as soon as the desktop has room for it.
                (Next::Rest(None) | Next::Frame | Next::Again, _) => {}
            }
            // One comes, or came just now.
            passes.push(self.until(|_pass| true));
        }
    }

    /// Takes the window's device away, as a driver's update does.
    fn lose_device(&self) {
        let (done, lost) = channel();
        self.meddle(move |open| {
            // An end of the window would show in the test's next wait.
            let _end = device::lose(open, &"a test took it");
            done.send(()).expect("the test waits");
        });
        lost.recv().expect("the window's thread took the device");
    }

    /// Has the desktop lose what it shows of the window.
    fn take_tree(&self) {
        let (done, taken) = channel();
        self.meddle(move |open| {
            open.take_tree();
            done.send(()).expect("the test waits");
        });
        taken.recv().expect("the window's thread lost it");
    }

    /// What the window shows, once nothing is due any more, and whether only an area of it was drawn.
    fn shown(&self) -> (Vec<u8>, bool) {
        let (tell, told) = channel();
        self.meddle(move |open| tell.send(open.shown()).expect("the test waits"));
        told.recv().expect("the window's thread read its picture")
    }

    /// Lets `span` go by with nothing for the window to do but look at its clock.
    fn pass_time(&self, span: TimeSpan) {
        let (done, dozes) = channel();
        self.meddle(move |open| {
            // It may not have come to rest since its last frame, and would count from later on.
            open.doze();
            done.send(()).expect("the test waits");
        });
        dozes.recv().expect("the window's thread rests");
        self.clock.advance(span);
        self.meddle(|_open| {});
    }

    /// `Open::has`.
    fn has(&self) -> (bool, bool) {
        let (tell, told) = channel();
        self.meddle(move |open| tell.send(open.has()).expect("the test waits"));
        told.recv().expect("the window's thread answers")
    }

    /// Has the display take no frame any more, until there is another device or a slot is given.
    fn stall(&self) {
        let (done, stalled) = channel();
        self.meddle(move |open| {
            open.chain().stall();
            done.send(()).expect("the test waits");
        });
        stalled.recv().expect("the window's thread took the slots");
    }

    /// Blocks until the desktop has room for another frame.
    fn wait_for_slot(&self) {
        let (tell, told) = channel();
        self.meddle(move |open| {
            let has_one = open.chain().has_slot_within(Duration::MAX);
            tell.send(has_one).expect("the test waits");
        });
        assert_eq!(told.recv(), Ok(true));
    }

    /// Has the desktop be `stuck` from now on, with a slot for the chain there is, and blocks until it
    /// took a frame when `takes_one`.
    fn have_desktop(&self, stuck: Stuck, takes_one: bool) {
        let (hears, took) = channel();
        self.meddle(move |open| {
            stuck::be(stuck);
            if takes_one {
                stuck::listen(hears);
            }
            if !open.chain().has_slot_within(Duration::ZERO) {
                open.chain().give_slot();
            }
        });
        assert_eq!(took.recv().is_ok(), takes_one);
    }

    /// Whether the window is there, where its films stand, and whether the desktop has the chain the
    /// page is drawn into.
    fn stands(&self) -> (bool, Vec<[i32; 4]>, bool) {
        let (tell, told) = channel();
        self.meddle(move |open| tell.send(open.stands()).expect("the test waits"));
        let (films, has_chain) = told.recv().expect("the window's thread answers");
        (self.window.is_there(), films, has_chain)
    }

    /// Closes the window, which ends it without a problem.
    fn close(self) {
        let (done, is_told) = channel();
        self.have(move |_probe, ctx| {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            done.send(()).expect("the test waits");
        });
        is_told.recv().expect("the window runs");
        // The window hears of it with the pass after, whose time has come only when the clock goes on.
        self.clock.advance(TimeSpan::from_secs(1));
        assert!(self.end().is_none());
    }

    /// Blocks until the window has closed, and says what made it, if it was a problem.
    fn end(self) -> Option<Problem> {
        self.thread.join().expect("the window's thread does not panic").err()
    }
}

/// Regression: the app's own Close only took effect with the next input.
#[test]
fn a_window_the_app_closes_ends_without_another_input() {
    let rig = Rig::open();
    rig.close();
}

/// A trim is saved while the window is minimized and closed from the taskbar: the app holds the
/// window open, asks for a drawn pass, which alone ends the save, and closes then.
#[test]
fn a_minimized_window_held_open_gets_the_drawn_pass_it_asks_for_and_closes() {
    let rig = Rig::open();
    rig.have(|probe, _ctx| probe.is_held_open = true);
    rig.window.minimize();
    rig.until(|pass| pass.is_minimized);
    rig.window.close();
    rig.ask();
    rig.until(|pass| pass.is_asked_to_close);
    rig.ask();
    let drawn = rig.until(|pass| pass.page.is_some());
    assert!(drawn.is_minimized);
    rig.have(|probe, _ctx| probe.is_held_open = false);
    rig.close();
}

/// Regression: input that reached a minimized window was kept, given to every pass of the logic and
/// acted when the window came back.
#[test]
fn what_reaches_a_minimized_window_does_not_act_when_it_comes_back() {
    let rig = Rig::open();
    rig.window.minimize();
    rig.until(|pass| pass.is_minimized);
    for _turn in 0..3 {
        rig.window.turn_wheel();
    }
    // This one is asked for after the wheel turned, so the pass that does it had it before.
    rig.have(|_probe, ctx| ctx.request_repaint());
    for _pass in 0..3 {
        rig.ask();
        rig.until(|pass| pass.is_minimized);
    }
    rig.window.restore();
    let drawn = rig.until(|pass| pass.page.is_some());
    assert_eq!((drawn.wheel, drawn.is_minimized), (0, false));
    rig.window.turn_wheel();
    rig.until(|pass| pass.wheel == 1);
    rig.close();
}

#[test]
fn a_window_minimized_for_the_grace_comes_back_with_a_new_device_and_its_pictures() {
    let rig = Rig::open();
    rig.settle();
    let (before, _) = rig.shown();
    rig.window.minimize();
    rig.until(|pass| pass.is_minimized);
    rig.settle();
    rig.pass_time(GRACE);
    rig.until(|pass| pass.starts == 1);
    rig.window.restore();
    let drawn = rig.until(|pass| pass.page.is_some());
    assert!(drawn.is_new_picture && !drawn.is_minimized, "{drawn:?}");
    let after = rig.settle();
    assert!(after.iter().all(|pass| pass.starts == 2), "the first frame lacked one: {after:?}");
    assert!(rig.shown().0 == before, "as it was");
    rig.close();
}

/// Regression: the log blamed the app for frames the desktop took late from a window that lay below others.
#[test]
fn a_frame_that_waits_for_the_desktop_where_nobody_sees_the_window_is_not_late() {
    let rig = Rig::open();
    let clock = rig.clock.clone();
    rig.meddle(move |open| {
        open.ask();
        clock.advance(TimeSpan::from_secs(1));
    });
    rig.until(|pass| pass.page.is_some());
    rig.settle();
    assert_eq!(crate::ledger::with(|ledger| ledger.late()), 0, "it lies beyond every display");
    rig.close();
}

/// Regression: the driver kept the memory of a closed player, 200 MB, for as long as the page stood still.
#[test]
fn a_window_that_rests_gives_back_what_a_video_left_behind_but_not_at_once() {
    let rig = Rig::open();
    rig.settle();
    let (tell, told) = channel();
    for (rest, is_left) in [(calm::LONG - TimeSpan::from_millis(1), true), (calm::LONG, false)] {
        rig.ask();
        rig.until(|pass| pass.page.is_some());
        rig.settle();
        rig.meddle(|open| drop(films::tests::picture(open.gpu(), [128; 3])));
        rig.pass_time(rest);
        let tell = tell.clone();
        rig.meddle(move |open| {
            open.doze();
            tell.send(open.gpu().tidy().expect("the driver is asked")).expect("the test waits");
        });
        assert_eq!(told.recv(), Ok(is_left), "after {rest:?}");
    }
    rig.close();
}

/// Regression: the window made two chains of its size for each clip somebody went through, because the
/// interface was opaque between two films.
#[test]
fn the_interface_keeps_its_chain_from_film_to_film_and_is_opaque_again_after_a_rest() {
    let rig = Rig::open();
    let film = Film::new(Place::Below);
    let mut projector = film.projector().expect("a bell");
    assert_eq!(films::tests::show(&mut projector, &films::tests::gpu(), [90; 3]), Projected::New);
    let (tell, told) = channel();
    let alpha = || {
        rig.settle();
        let tell = tell.clone();
        rig.meddle(move |open| tell.send(open.alpha()).expect("the test waits"));
        told.recv().expect("the window's thread answers")
    };
    assert_eq!(alpha(), Alpha::Opaque);
    for film in [Some(film.clone()), None, Some(film), None] {
        let place = Rect::from_min_size(pos2(20.0, 50.0), vec2(160.0, 90.0));
        rig.have(move |probe, _ctx| probe.film = film.map(|film| (film, place)));
        rig.until(|pass| pass.page.is_some());
        assert_eq!(alpha(), Alpha::Premultiplied);
    }
    rig.pass_time(calm::LONG);
    rig.until(|pass| pass.page.is_some());
    assert_eq!(alpha(), Alpha::Opaque);
    rig.close();
}

/// The page of a window without focus stands still on another display, or behind a game.
#[test]
fn a_window_nobody_uses_sleeps_as_a_picture_and_wakes_for_whatever_wants_a_frame() {
    let rig = Rig::open();
    for round in 1..=2 {
        rig.settle();
        assert_eq!(rig.has(), (true, false));
        rig.pass_time(GRACE);
        rig.until(|pass| pass.starts == 2 * round - 1);
        rig.settle();
        assert_eq!(rig.has(), (false, true), "without a device, behind its picture");
        rig.ask();
        let drawn = rig.until(|pass| pass.page.is_some());
        assert!(drawn.is_new_picture && !drawn.is_minimized, "{drawn:?}");
    }
    let after = rig.settle();
    assert_eq!(rig.has(), (true, false), "the page is whole, so the picture went");
    assert!(after.iter().all(|pass| pass.starts == 4), "each first frame was whole: {after:?}");
    rig.close();
}

/// The wall's cards come from the disk again, a few with each frame.
#[test]
fn the_picture_of_a_window_that_woke_stays_until_a_frame_brings_nothing_new() {
    let rig = Rig::open();
    rig.settle();
    rig.pass_time(GRACE);
    rig.until(|pass| pass.starts == 1);
    rig.settle();
    rig.have(|probe, _ctx| probe.is_loading = true);
    for _frame in 0..5 {
        rig.until(|pass| pass.page.is_some());
        rig.clock.advance(TimeSpan::from_millis(20));
    }
    assert_eq!(rig.has(), (true, true));
    rig.have(|probe, _ctx| probe.is_loading = false);
    rig.settle();
    assert_eq!(rig.has(), (true, false));
    rig.close();
}

#[test]
fn a_window_that_changes_meanwhile_keeps_its_device() {
    let rig = Rig::open();
    rig.settle();
    for _change in 0..3 {
        rig.pass_time(GRACE - TimeSpan::from_secs(2));
        rig.ask();
        rig.until(|pass| pass.page.is_some());
    }
    rig.settle();
    assert_eq!(rig.has(), (true, false));
    rig.close();
}

#[test]
fn a_lost_device_is_made_anew_with_every_picture_on_it() {
    let rig = Rig::open();
    rig.lose_device();
    // The first frame asked for another one, which may still have been drawn on the old device.
    let drawn = rig.until(|pass| pass.page.is_some() && pass.starts > 0);
    assert!(drawn.is_new_picture, "{drawn:?}");
    let after = rig.settle();
    assert!(after.iter().all(|pass| pass.starts == 2), "the first frame lacked one: {after:?}");
    rig.close();
}

/// A worker's picture may still be on its way to its owner when all are let go of. It was on the
/// device that is gone and would stay empty.
#[test]
fn a_picture_its_owner_got_too_late_is_noticed_and_made_anew() {
    let rig = Rig::open();
    let (done, is_told) = channel();
    rig.have(move |probe, _ctx| {
        // They start over with the device and once more before the next frame.
        probe.escapes = 2;
        done.send(()).expect("the test waits");
    });
    is_told.recv().expect("the window runs");
    rig.lose_device();
    let drawn = rig.until(|pass| pass.page.is_some());
    assert!(!drawn.is_new_picture, "{drawn:?}");
    rig.until(|pass| pass.is_new_picture);
    rig.close();
}

/// Regression: a frame drawn when the window had its new size came a step behind the edge
/// (`crate::platform::edge`).
#[test]
fn the_frame_of_a_new_size_is_drawn_before_the_window_has_it() {
    let rig = Rig::open();
    let was = rig.window.inside();
    for (name, size) in [
        ("grows", [was[0] + 60, was[1] + 40]),
        ("shrinks", [was[0] - 60, was[1] - 40]),
        ("one side each way", [was[0] + 30, was[1] - 60]),
    ] {
        let before = rig.window.inside();
        rig.settle();
        rig.wait_for_slot();
        rig.window.size_inside(size);
        let drawn = rig.until(|pass| pass.page == Some(size));
        assert_eq!(drawn.window, before, "{name}");
        assert_eq!(rig.window.inside(), size, "{name}");
    }
    rig.close();
}

/// While a hand sizes the window or has its menu open, Windows runs a loop of its own inside one
/// message, and winit's does not come round.
///
/// Regression: the frame after the first one there was asked for inside the paint message, which
/// Windows took as answered with it, and the window stood still until the loop's end.
#[test]
fn a_loop_of_windows_own_holds_up_neither_a_worker_s_frame_nor_a_timed_one() {
    let rig = Rig::open();
    rig.window.enter_loop();
    for _frame in 0..3 {
        rig.have(|_probe, _ctx| {});
        rig.until(|pass| pass.page.is_some());
        assert!(rig.window.is_in_loop());
    }
    let (asked, is_asked) = channel();
    rig.have(move |_probe, ctx| {
        ctx.request_repaint_after(Duration::from_millis(40));
        asked.send(()).expect("the test waits");
    });
    is_asked.recv().expect("the window runs");
    rig.until(|pass| pass.page.is_some());
    rig.clock.advance(TimeSpan::from_millis(40));
    rig.until(|pass| pass.page.is_some());
    assert!(rig.window.is_in_loop());
    rig.window.leave_loop();
    rig.close();
}

/// Regression: egui took each paint message for news of the window, and the frame it asked for brought the
/// next message. A page at rest was drawn without end while a hand held the title bar or a menu was open.
#[test]
fn a_page_at_rest_draws_nothing_in_a_loop_of_windows_own() {
    let rig = Rig::open();
    rig.window.enter_loop();
    // It is posted, and so is this: when one is answered, the other has begun.
    let (tell, begun) = channel();
    rig.meddle(move |_open| tell.send(()).expect("the test waits"));
    begun.recv().expect("the window runs");
    assert!(rig.window.is_in_loop());
    for _message in 0..3 {
        rig.window.paint();
    }
    let (tell, told) = channel();
    rig.meddle(move |open| tell.send(open.rests().0).expect("the test waits"));
    assert_eq!(told.recv().expect("the window runs"), Next::Rest(None), "nobody asks for a frame");
    assert_eq!(rig.passes.try_iter().collect::<Vec<_>>(), []);
    rig.window.leave_loop();
    rig.close();
}

/// Regression: egui 0.38 asks for no frame when a window moves, and an app at rest never heard of the new
/// place, which it keeps for the next start.
#[test]
fn a_window_that_moved_tells_the_app_its_place_with_one_frame() {
    let rig = Rig::open();
    for step in 1..=5 {
        rig.window.move_to([-20_000 - step * 10, -20_000]);
    }
    let passes = rig.settle();
    let scale = rig.ctx.pixels_per_point();
    let drawn: Vec<_> = passes.iter().filter(|pass| pass.page.is_some()).collect();
    assert_eq!(drawn.len(), 1, "{passes:?}");
    assert_eq!(drawn[0].place, Some(pos2(-20_050.0, -20_000.0) / scale));
    rig.close();
}

/// A display that is off gives no slot for a frame. The app's logic goes on for whoever asks, and the
/// window rests then instead of asking the display again and again.
#[test]
fn without_slots_the_logic_runs_for_each_request_and_the_window_rests() {
    let rig = Rig::open();
    rig.stall();
    rig.settle_stuck();
    for _request in 0..3 {
        rig.ask();
        let passes = rig.settle_stuck();
        // egui asks for another one after each.
        assert!((1..=2).contains(&passes.len()), "{passes:?}");
        assert!(passes.iter().all(|pass| pass.page.is_none()), "{passes:?}");
    }
    rig.close();
}

/// Regression: a click was lost when the desktop took no frame for a tenth of a second after it.
#[test]
fn what_reaches_a_window_whose_frame_is_late_acts_with_the_next_one() {
    let rig = Rig::open();
    rig.stall();
    rig.window.turn_wheel();
    rig.until(|pass| pass.page.is_none());
    rig.settle_stuck();
    rig.lose_device();
    let drawn = rig.until(|pass| pass.page.is_some());
    assert_eq!(drawn.wheel, 1);
    rig.close();
}

/// A frame with a film at each of `places`, or without, each on a desktop that is `stuck` until the test
/// looked.
fn show_on(rig: Rig, stuck: Stuck, places: &[Option<f32>]) {
    let film = Film::new(Place::Below);
    let mut projector = film.projector().expect("a bell");
    assert_eq!(films::tests::show(&mut projector, &films::tests::gpu(), [90; 3]), Projected::New);
    let place = |left: f32| Rect::from_min_size(pos2(left, 50.0), vec2(160.0, 90.0));
    let mut before = rig.stands();
    assert_eq!(before, (true, vec![], true));
    for &left in places {
        rig.settle();
        rig.have_desktop(stuck, false);
        let film = left.map(|left| (film.clone(), place(left)));
        rig.have(move |probe, _ctx| probe.film = film);
        rig.until(|pass| pass.page.is_some());
        rig.settle_stuck();
        let (is_there, films, has_chain) = rig.stands();
        // Only the first film needs another one.
        let is_same_chain = left != Some(20.0);
        assert_eq!((is_there, films, has_chain), (true, before.1, is_same_chain), "{left:?}");
        rig.have_desktop(Stuck::Not, true);
        let after = rig.stands();
        assert_eq!((after.1.len(), after.2), (usize::from(left.is_some()), true), "{left:?}");
        let passes = rig.settle_stuck();
        assert!(passes.iter().all(|pass| pass.page.is_none()), "the same frame: {passes:?}");
        before = after;
    }
    rig.close();
}

/// The desktop may refuse any frame. The page's hole for a film was there without the film then, or the
/// film without its hole, and the first frame made a window that showed nothing.
#[test]
fn a_frame_the_desktop_refuses_changes_nothing_and_is_shown_again_as_it_is() {
    let rig = Rig::open_on(Stuck::Refuses);
    rig.settle_stuck();
    assert_eq!(rig.stands(), (false, vec![], false));
    rig.have_desktop(Stuck::Not, true);
    show_on(rig, Stuck::Refuses, &[Some(20.0), Some(60.0), None]);
}

/// The interface has another chain while something shows through it.
#[test]
fn the_first_frame_of_a_chain_without_a_slot_changes_nothing_either() {
    show_on(Rig::open(), Stuck::Slotless, &[Some(20.0)]);
}

/// Regression: a window that got another size while its display was off showed a frame without a slot,
/// and each one after it waited behind another.
#[test]
fn a_frame_of_a_new_size_waits_for_a_slot() {
    let rig = Rig::open();
    rig.stall();
    let size = rig.window.inside().map(|side| side + 40);
    rig.window.size_inside(size);
    let passes = rig.settle_stuck();
    assert!(passes.iter().all(|pass| pass.page.is_none()), "{passes:?}");
    rig.have_desktop(Stuck::Not, true);
    let drawn: Vec<_> = rig.settle().into_iter().filter_map(|pass| pass.page).collect();
    assert_eq!(drawn.first(), Some(&size));
    rig.close();
}

/// A playhead moves dozens of times a second on a page where nothing else does.
#[test]
fn a_part_that_moves_by_itself_is_drawn_again_without_a_pass_of_the_page() {
    let rig = Rig::open();
    let (at, (tell, drawn)) = (Arc::new(AtomicU8::new(0)), channel());
    let bar = (Arc::clone(&at), tell);
    rig.have(move |probe, _ctx| probe.bar = Some(bar));
    drawn.recv().expect("it is drawn with the page");
    rig.settle();
    let _before = drawn.try_iter().count();
    let redraw = crate::live::redraws(&rig.ctx);
    for left in [40, 80, 120] {
        at.store(left, Ordering::Relaxed);
        redraw();
        drawn.recv().expect("it is drawn again");
        assert_eq!(rig.settle(), []);
    }
    let (again, is_part) = rig.shown();
    assert!(is_part, "by now both buffers hold the page");
    rig.ask();
    rig.until(|pass| pass.page.is_some());
    rig.settle();
    let (anew, is_part) = rig.shown();
    assert!(!is_part);
    let differs = again.iter().zip(&anew).position(|(own, other)| own != other);
    assert_eq!(differs, None, "the page as it is drawn anew");
    rig.close();
}

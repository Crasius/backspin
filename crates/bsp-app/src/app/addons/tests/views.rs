//! A view hosted, drawn and reached through memory and through the real section.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use bsp_addon::message::{FromAddon, ToAddon};
use bsp_addon::section::Local;
use bsp_model::time::QpcClock;
use egui::Rect;
use ui_theme::test_support::wait::Wakes;

use super::{ID, found, host, ready, switched_on, until};
use crate::app::addons::Addons;
use crate::app::addons::fake::{self, FakeDial, FakeView, InMemory};
use crate::app::addons::view::page::PageState;
use crate::app::addons::view::{View, ViewState};
use crate::app::walkthrough::{WATCHDOG, Watchdog};

/// One frame of `ctx`, its texture changes taken as the renderer takes them.
fn run(ctx: &egui::Context, input: egui::RawInput, ui: impl FnMut(&mut egui::Ui)) {
    ctx.run_ui(input, ui).textures_delta.clear();
}

/// Draws open view `open` as a page for `frames` frames, a click at its centre in `click`.
fn frames(
    addons: &mut Addons,
    ctx: &egui::Context,
    open: u32,
    frames: usize,
    click: Option<usize>,
) {
    let page = Rect::from_min_max(egui::pos2(240.0, 60.0), egui::pos2(1000.0, 700.0));
    for frame in 0..frames {
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
            ..Default::default()
        };
        if click == Some(frame) {
            let pos = page.center();
            input.events.push(egui::Event::PointerMoved(pos));
            for pressed in [true, false] {
                input.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
        }
        run(ctx, input, |ui| addons.page(ui, open, page));
    }
}

/// A page hosted through memory: the view's mesh lands at the page's rectangle, a click inside it
/// reaches the view, and the app's widget under it gets nothing.
#[test]
fn a_view_in_memory_is_drawn_at_its_anchor_and_takes_the_click_meant_for_it() {
    let local = Arc::new(Local::new());
    let mut view = View::new(
        Box::new(InMemory(Arc::clone(&local))),
        Arc::new(QpcClock),
        1,
        egui::Order::Middle,
    );
    let mut runner = FakeView::default();
    let ctx = egui::Context::default();
    let page = Rect::from_min_max(egui::pos2(240.0, 60.0), egui::pos2(1000.0, 700.0));
    assert_eq!(view.state(), ViewState::Opening);
    let (mut placed, mut bytes) = (Vec::new(), 0);
    for frame in 0..6 {
        let mut input = egui::RawInput::default();
        if frame == 3 {
            input.events.push(egui::Event::PointerButton {
                pos: page.center(),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            });
        }
        run(&ctx, input, |ui| {
            view.anchor(ui, 0, page, true);
            view.send(ui.ctx());
            runner.run_once(&local);
            let shown = view.show(ui.ctx());
            bytes += shown.bytes;
            placed.push(shown.placed);
        });
    }
    assert_eq!(view.state(), ViewState::Ready);
    assert!(bytes > 0, "lists were copied and checked");
    assert!(placed.iter().all(|placed| placed.misplaced == 0));
    assert!(placed.iter().skip(1).all(|placed| placed.primitives == 1), "{placed:?}");
    assert_eq!(runner.presses, 1, "the click reached the view once");
    assert_eq!(view.textures(), 1);
    view.close(&ctx);
    run(&ctx, egui::RawInput::default(), |_| {});
}

/// The page host through the real section: the add-on is asked to open the view with the
/// section's token, a view on a thread of the test attaches to it and answers, the page leaves
/// "Opening", a click reaches the view, and an add-on that ends fails the page with a sentence.
#[test]
fn a_page_is_hosted_through_the_real_section_and_fails_when_its_addon_ends() {
    let presses = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let counted = Arc::clone(&presses);
    let dial = FakeDial::new(Arc::new(move |message| match message {
        ToAddon::Hello { .. } => vec![FromAddon::Welcome {
            contract: bsp_addon::CONTRACT,
            manifest: Box::new(fake::manifest(ID)),
        }],
        ToAddon::OpenView { open, section, .. } => {
            let (section, counted) = (section.clone(), Arc::clone(&counted));
            std::thread::spawn(move || {
                let attached =
                    crate::app::addons::view::platform::Attached::open(&section).unwrap();
                let (mut runner, mut frame, mut last) = (FakeView::default(), Vec::new(), 0);
                // Ends once no frame-in came for 2 s: the test is over.
                while let Some(number) = attached.next_frame(last, 2_000, &mut frame) {
                    last = number;
                    let painted = runner.answer(&frame).map(<[u8]>::to_vec);
                    // Counted before the list goes out, whose wake ends the test's wait.
                    counted.store(runner.presses, Ordering::SeqCst);
                    if let Some(painted) = painted {
                        attached.put(number, &painted);
                    }
                }
            });
            vec![FromAddon::ViewOpened { open: *open }]
        }
        _ => Vec::new(),
    }));
    let mut addons = host(vec![found(ID, bsp_addon::CONTRACT)], Arc::clone(&dial));
    addons.follow(&switched_on(ID));
    ready(&addons, ID);
    assert!(addons.open_view(ID, "nothing", None).is_err(), "only a declared view opens");
    let open = addons.open_view(ID, "settings", None).unwrap();
    let ctx = egui::Context::default();
    // A frame, then the view's list wakes the next (`Hosted`'s waker, through the host's wake).
    until("the page to show", || {
        frames(&mut addons, &ctx, open, 1, None);
        addons.view(open).unwrap().state() == PageState::Ready
    });
    frames(&mut addons, &ctx, open, 1, Some(0));
    until("the click to reach the view", || presses.load(Ordering::SeqCst) == 1);
    assert!(addons.view(open).unwrap().view().is_some_and(|view| view.refusals == 0));

    dial.kill();
    let _notes = addons.poll(&ctx);
    assert!(matches!(addons.view(open).unwrap().state(), PageState::Trouble(_)));
    addons.close_view(&ctx, open);
    assert!(addons.view(open).is_none());
    run(&ctx, egui::RawInput::default(), |_| {});
}

/// Regression: the thread that opens a view handed the page its transport and woke nobody; the page
/// found it only by asking for a frame every 16 ms, and the test above, which runs frames only when
/// woken, waited past its hang guard when the page looked before the handover. The handover wakes
/// the app now. The add-on holds its answer to `OpenView` until the test let it go, so the handover
/// comes after the test's first look; the host's wake is the test's own from then on, which the
/// link (started with the one before) never tells.
#[test]
fn the_thread_that_opens_a_view_wakes_the_app_once_the_page_can_take_it() {
    let (go, gate) = std::sync::mpsc::channel::<()>();
    let gate = Mutex::new(gate);
    let dial = FakeDial::new(Arc::new(move |message| match message {
        ToAddon::Hello { .. } => vec![FromAddon::Welcome {
            contract: bsp_addon::CONTRACT,
            manifest: Box::new(fake::manifest(ID)),
        }],
        ToAddon::OpenView { .. } => {
            // Fails only once the test dropped its end; then nothing waits any more.
            let _released = gate.lock().unwrap().recv();
            Vec::new()
        }
        _ => Vec::new(),
    }));
    let mut addons = host(vec![found(ID, bsp_addon::CONTRACT)], dial);
    addons.follow(&switched_on(ID));
    ready(&addons, ID);
    let handed = Wakes::new();
    addons.wake = handed.wake();
    let open = addons.open_view(ID, "settings", None).unwrap();
    let ctx = egui::Context::default();
    frames(&mut addons, &ctx, open, 1, None);
    assert!(addons.view(open).unwrap().view().is_none(), "the add-on holds the open");
    go.send(()).unwrap();
    assert!(handed.wait(&mut Watchdog::new(WATCHDOG)), "the open's thread woke nobody");
    frames(&mut addons, &ctx, open, 1, None);
    assert!(addons.view(open).unwrap().view().is_some(), "the page took the transport");
}

/// One frame of the app with a widget before and after view `view`'s page, `events` its input.
fn focus_frame(
    (ctx, local): (&egui::Context, &Local),
    (view, runner): (&mut View, &mut FakeView),
    events: Vec<egui::Event>,
) {
    let input = egui::RawInput { events, ..Default::default() };
    run(ctx, input, |ui| {
        let at = |y: f32| Rect::from_min_size(egui::pos2(10.0, y), egui::vec2(60.0, 20.0));
        ui.interact(at(10.0), egui::Id::unique("before"), egui::Sense::click());
        let page = Rect::from_min_max(egui::pos2(240.0, 60.0), egui::pos2(1000.0, 700.0));
        view.anchor(ui, 0, page, true);
        ui.interact(at(40.0), egui::Id::unique("after"), egui::Sense::click());
        view.send(ui.ctx());
        runner.run_once(local);
        let _shown = view.show(ui.ctx());
    });
}

fn tab() -> egui::Event {
    egui::Event::Key {
        key: egui::Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

/// Focus (`view` module doc): Tab from the app's widget hands the view the keyboard with the
/// contract's `Focus` event; while the view holds it, Tab stays in the view; once the view says
/// the focus left forward, egui's focus moves on to the app's next widget.
#[test]
fn tab_hands_a_view_the_keyboard_and_the_view_hands_it_back() {
    let local = Arc::new(Local::new());
    let transport = Box::new(InMemory(Arc::clone(&local)));
    let mut view = View::new(transport, Arc::new(QpcClock), 1, egui::Order::Middle);
    let mut runner = FakeView::default();
    let ctx = egui::Context::default();
    let (before, after) = (egui::Id::unique("before"), egui::Id::unique("after"));
    let world = (&ctx, &*local);
    focus_frame(world, (&mut view, &mut runner), Vec::new());
    ctx.memory_mut(|memory| memory.request_focus(before));
    focus_frame(world, (&mut view, &mut runner), Vec::new());
    assert_eq!(ctx.memory(egui::Memory::focused), Some(before));
    focus_frame(world, (&mut view, &mut runner), vec![tab()]);
    for _ in 0..3 {
        focus_frame(world, (&mut view, &mut runner), Vec::new());
    }
    assert_eq!(runner.focus, [true], "the view heard Tab arrive, forward");
    let held = ctx.memory(egui::Memory::focused);
    assert!(held.is_some_and(|id| id != before && id != after), "the view's place: {held:?}");
    focus_frame(world, (&mut view, &mut runner), vec![tab()]);
    focus_frame(world, (&mut view, &mut runner), Vec::new());
    assert_eq!(ctx.memory(egui::Memory::focused), held, "Tab within the view stays there");
    // The view answers what it is sent: a key it holds, then the list that says it let go.
    runner.leave = Some(true);
    focus_frame(world, (&mut view, &mut runner), vec![tab()]);
    for _ in 0..3 {
        focus_frame(world, (&mut view, &mut runner), Vec::new());
    }
    assert_eq!(ctx.memory(egui::Memory::focused), Some(after), "the app's next widget");
    assert_eq!(runner.focus, [true], "no second arrival");
    view.close(&ctx);
    run(&ctx, egui::RawInput::default(), |_| {});
}

/// Regression: the app never told a view its theme, so an add-on's page and sheet stayed dark in
/// the light theme. A frame-in carries the theme and reduced motion, and switching the theme sends
/// one by itself.
#[test]
fn a_frame_in_carries_the_apps_theme_and_a_switch_sends_one() {
    let local = Arc::new(Local::new());
    let transport = Box::new(InMemory(Arc::clone(&local)));
    let mut view = View::new(transport, Arc::new(QpcClock), 1, egui::Order::Middle);
    let ctx = egui::Context::default();
    ui_theme::theme::install(&ctx, bsp_model::settings::Theme::Dark, true);
    let page = Rect::from_min_max(egui::pos2(240.0, 60.0), egui::pos2(1000.0, 700.0));
    let mut flags = || {
        run(&ctx, egui::RawInput::default(), |ui| {
            view.anchor(ui, 0, page, true);
            view.send(ui.ctx());
            let _shown = view.show(ui.ctx());
        });
        let mut frame = Vec::new();
        bsp_addon::section::read_frame(&*local, 0, &mut frame)?;
        Some(bsp_addon::frame::FrameIn::parse(&frame).unwrap().head.flags)
    };
    let dark = flags().unwrap();
    assert_eq!(dark & bsp_addon::frame::LIGHT, 0, "dark");
    assert_ne!(dark & bsp_addon::frame::REDUCED_MOTION, 0, "reduced motion");
    ui_theme::theme::activate(&ctx, bsp_model::settings::Theme::Light);
    run(&ctx, egui::RawInput::default(), |_| {});
    let light = flags().unwrap();
    assert_ne!(light & bsp_addon::frame::LIGHT, 0, "the switch reached the view");
    view.close(&ctx);
    run(&ctx, egui::RawInput::default(), |_| {});
}

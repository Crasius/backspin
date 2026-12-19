use bsp_addon::frame::{self as wire_frame, Anchor, CTRL, Event, FOCUSED, SHIFT};
use bsp_addon::paint::{self, MAX_LIST, Mesh, Next, Refusal, Sink, Texture};

use super::Runner;

/// The page's one anchor.
const ANCHOR: Anchor = Anchor { id: 0, rect: [240.0, 60.0, 1000.0, 700.0], clip: [0.0; 4] };

/// What a test reads from a list: the text it copied.
#[derive(Default)]
struct Copied(String);

impl Sink for Copied {
    fn own(&mut self, _: wire_frame::Rect) -> Result<(), Refusal> {
        Ok(())
    }
    fn texture(&mut self, _: Texture<'_>) -> Result<(), Refusal> {
        Ok(())
    }
    fn group(&mut self, _: u64, _: [f32; 2]) -> Result<(), Refusal> {
        Ok(())
    }
    fn mesh(&mut self, _: Mesh<'_>) -> Result<(), Refusal> {
        Ok(())
    }
    fn copied(&mut self, text: &str) -> Result<(), Refusal> {
        self.0 = text.to_owned();
        Ok(())
    }
}

/// One pass on frame-in `number` with the frame-in's `flags` and `events` (all of this
/// frame-in), `draw` drawing the anchor: the list's `next` and the text it copied.
fn run(
    runner: &mut Runner,
    (number, flags): (u64, u8),
    events: &[Event<'_>],
    draw: &mut dyn FnMut(&mut egui::Ui, &Anchor),
) -> (Next, String) {
    let head = wire_frame::Head {
        number,
        holds: 0,
        time: f64::from(u32::try_from(number).unwrap()),
        step: 1.0 / 60.0,
        size: [1280.0, 800.0],
        pixels_per_point: 1.0,
        flags,
    };
    let mut frame_in = vec![0; 4096];
    let events = events.iter().map(|event| (number, *event));
    let len = wire_frame::encode(&mut frame_in, &head, &[ANCHOR], events).unwrap();
    let mut list = vec![0; MAX_LIST];
    let len = runner.run(&frame_in[..len], &mut list, draw).unwrap();
    let mut copied = Copied::default();
    let head = paint::read(&list[..len], &mut copied).unwrap();
    (head.next, copied.0)
}

/// The list's `next` for frame-in `number` of a page that shows the same text, in the look
/// `flags`.
fn pass(runner: &mut Runner, number: u64, flags: u8) -> Next {
    let mut draw = |ui: &mut egui::Ui, _: &Anchor| {
        ui.label("A page that shows the same thing every pass");
    };
    run(runner, (number, flags), &[], &mut draw).0
}

/// Regression: every pass set the frame-in's reduced motion on the context, and
/// `motion::set_reduced` asks for a repaint, so every list said `Next::Now` and the app sent a
/// frame-in in every frame: an add-on's page that showed nothing new kept the app's UI thread at
/// 350–400 ms CPU per second. A page that shows the same thing asks for no frame, in either theme
/// and with motion on or off; a switch of the look costs at most the two passes it takes egui to
/// settle on it (a theme switch takes two, a switch of motion one).
#[test]
fn an_unchanged_page_asks_for_no_frame_in_any_look() {
    let mut runner = Runner::new(super::super::dressed());
    let still = wire_frame::REDUCED_MOTION;
    let mut number = 0;
    for flags in [still, 0, wire_frame::LIGHT, wire_frame::LIGHT | still] {
        let mut seen = Vec::new();
        for _ in 0..4 {
            number += 1;
            seen.push(pass(&mut runner, number, flags));
        }
        assert_eq!(seen[2..], [Next::Input; 2], "the look {flags:#x}: {seen:?}");
    }
}

fn key(name: &'static str, modifiers: u8) -> Event<'static> {
    Event::Key { name, pressed: true, repeat: false, modifiers }
}

/// Regression: nothing pasted into an add-on's field, and nothing copied out of it. A field of a
/// view takes the app's paste, text in any script, Ctrl+A, Home, End and Shift+arrows, and Copy and
/// Cut (the keys `Copy` and `Cut`) put the selection into the list for the app's clipboard.
#[test]
fn a_field_takes_paste_and_keys_and_gives_its_selection_to_copy_and_cut() {
    let mut runner = Runner::new(super::super::dressed());
    let mut text = String::new();
    let mut step = |number: u64, events: &[Event<'_>]| {
        let copied = {
            let mut draw = |ui: &mut egui::Ui, _: &Anchor| {
                ui.add(egui::TextEdit::singleline(&mut text).id(egui::Id::unique("endpoint")));
            };
            run(&mut runner, (number, FOCUSED), events, &mut draw).1
        };
        (copied, text.clone())
    };
    step(1, &[]);
    let at = [260.0, 70.0];
    let click = |pressed| Event::Button { at, button: 0, pressed, modifiers: 0 };
    step(2, &[Event::Moved { at }, click(true), click(false)]);
    let (_, field) = step(3, &[Event::Paste("https://s3.example.invalid")]);
    assert_eq!(field, "https://s3.example.invalid", "the paste");
    let (_, field) = step(4, &[Event::Text("/Grüße-東京")]);
    assert_eq!(field, "https://s3.example.invalid/Grüße-東京", "text in any script");

    let (copied, _) = step(5, &[key("A", CTRL), key("Copy", CTRL)]);
    assert_eq!(copied, "https://s3.example.invalid/Grüße-東京", "Ctrl+A, then Copy");
    let right = key("ArrowRight", SHIFT);
    let (copied, _) = step(6, &[key("Home", 0), right, right, right, right, right, key("Copy", 0)]);
    assert_eq!(copied, "https", "Home, then Shift+Right five times");
    let left = key("ArrowLeft", SHIFT);
    let (copied, field) = step(7, &[key("End", 0), left, left, key("Cut", 0)]);
    assert_eq!((copied.as_str(), field.as_str()), ("東京", "https://s3.example.invalid/Grüße-"));
}

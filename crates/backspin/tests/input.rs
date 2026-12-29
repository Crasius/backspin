//! What a layer sees of the mouse and the keys of a clip.

use backspin::contract::input::{About, Buttons, Input, Key, Moved, Press, Pressed};
use backspin::contract::place::Subject;
use backspin::prelude::*;
use backspin::test::{TestApp, clip};

const W: Key = Key(0x11);

#[derive(Default)]
struct Layer;

impl Addon for Layer {
    fn setup(app: &mut Setup<Self>) {
        app.overlay("steps", "Steps", Self::paint);
        app.may(Permission::Input, "to draw it");
    }
}

impl Layer {
    /// As wide as the mouse has moved, as high as `W` is down.
    #[expect(clippy::unused_self, reason = "a painter is a method, as in any add-on")]
    #[expect(clippy::cast_precision_loss, reason = "a few steps")]
    fn paint(&self, clip: &Clip, frame: &Frame) -> Drawing {
        let Some(own) = input::between(clip, frame.at, frame.at) else { return Drawing::default() };
        let is_now = |at: i32| i64::from(at) <= frame.at.0;
        let moved = own.mouse.iter().filter(|own| is_now(own.at)).map(|own| i64::from(own.x));
        let wide = own.start.mouse[0] + moved.sum::<i64>();
        let last = own.keys.iter().rfind(|own| is_now(own.at) && own.key == W);
        let is_down = last.map_or(own.start.down.contains(&W), |own| own.press == Press::Down);
        Drawing::new(wide as f32, if is_down { 1.0 } else { 0.0 })
    }
}

fn whole() -> Input {
    let moved = |at| Moved { at, x: 2, y: 0, buttons: Buttons::LEFT, wheel: 0 };
    let press = |at, press| Pressed { at, key: W, press };
    Input {
        from: Span(-5000),
        to: secs(10),
        mouse: [-100, 500, 2500].map(moved).to_vec().into(),
        keys: vec![press(400, Press::Down), press(2600, Press::Up)].into(),
        ..Input::default()
    }
}

fn frames(clip: Clip, from: i64) -> Subject {
    Subject::Frames {
        clip: Box::new(clip),
        from: Span(from),
        step_us: 500_000,
        count: 3,
        drawn: Box::default(),
    }
}

#[test]
fn a_layer_sees_the_input_up_to_its_frame_and_what_was_true_before() {
    let mut app = TestApp::<Layer>::new();
    let id = app.clip(clip("cs2"));
    let own = app.library().remove(0);
    assert!(app.frames(frames(own.clone(), 0)).iter().all(|own| *own == Drawing::default()));

    app.input(id, About { has_mouse: true, has_keys: true, ..About::default() }, whole());
    let sizes = |app: &mut TestApp<Layer>, from| -> Vec<[f32; 2]> {
        app.frames(frames(own.clone(), from)).iter().map(|own| own.size).collect()
    };
    assert_eq!(sizes(&mut app, 0), [[2.0, 0.0], [4.0, 1.0], [4.0, 1.0]]);
    // After a jump the start of the stretch says what the clip did before it.
    assert_eq!(sizes(&mut app, 2000), [[4.0, 1.0], [6.0, 1.0], [6.0, 0.0]]);
    // And back again.
    assert_eq!(sizes(&mut app, 0), [[2.0, 0.0], [4.0, 1.0], [4.0, 1.0]]);
    assert!(app.logged().is_empty(), "{:?}", app.logged());
}

#[derive(Default)]
struct Curious;

impl Addon for Curious {
    fn setup(app: &mut Setup<Self>) {
        app.overlay("all", "All", |_, clip, _| {
            Drawing::new(f32::from(u8::from(input::about(clip).is_some())), 1.0)
        });
    }
}

#[test]
fn without_the_permission_there_is_no_input_and_the_log_says_why() {
    let mut app = TestApp::<Curious>::new();
    let id = app.clip(clip("cs2"));
    app.input(id, About::default(), whole());
    let own = app.library().remove(0);
    assert_eq!(app.frames(frames(own, 0))[0].size, [0.0, 1.0]);
    assert!(app.logged()[0].1.contains("app.may(Permission::Input"), "{:?}", app.logged());
}

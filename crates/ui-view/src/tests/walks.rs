//! The walks every painter has to hold ([`bsp_view_walks`]), on the app's: a hand on egui's own
//! events, through the places and the pipe to the host.

use std::time::Duration;

use backspin_contract::place::Place;
use backspin_contract::view::{Button, Keys, Value};
use bsp_model::settings::Theme;
use bsp_view::{Event, Pos, Rect};
use bsp_view_walks::{Hand, Said, Screen, walks};
use egui::epaint::{ClippedShape, Shape};
use egui::{
    Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, TouchPhase, ViewportId, pos2,
    vec2,
};
use egui_kittest::Harness;
use ui_theme::theme::motion;

use crate::tests::bench::Bench;

struct Window(Option<Harness<'static, Bench>>);

const fn at(own: Pos) -> egui::Pos2 {
    pos2(own.x, own.y)
}

const fn held(own: Keys) -> Modifiers {
    Modifiers { alt: own.alt, ctrl: own.ctrl, shift: own.shift, mac_cmd: false, command: own.ctrl }
}

const fn button(own: Button) -> PointerButton {
    match own {
        Button::Left => PointerButton::Primary,
        Button::Right => PointerButton::Secondary,
        Button::Middle => PointerButton::Middle,
        Button::Back => PointerButton::Extra1,
        Button::Forward | Button::Newer => PointerButton::Extra2,
    }
}

fn event(own: &Hand) -> egui::Event {
    let press = |own, pos, keys, pressed| egui::Event::PointerButton {
        pos: at(pos),
        button: button(own),
        pressed,
        modifiers: held(keys),
    };
    match *own {
        Hand::Pointer(Event::Moved(pos)) => egui::Event::PointerMoved(at(pos)),
        Hand::Pointer(Event::Pressed(own, pos, keys)) => press(own, pos, keys, true),
        Hand::Pointer(Event::Released(own, pos, keys)) => press(own, pos, keys, false),
        Hand::Pointer(Event::Turned([across, down], _, keys)) => egui::Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(-across, -down),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Wheel,
            modifiers: held(keys),
        },
        Hand::Pointer(Event::Gone) => egui::Event::WindowFocused(false),
        Hand::Key(key, keys) => egui::Event::Key {
            key: Key::from_name(key).expect("egui knows the key"),
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: held(keys),
        },
    }
}

/// Where `words` stand among what was painted, if they are not clear.
fn read(shape: &Shape, words: &str) -> Option<egui::Rect> {
    match shape {
        Shape::Vec(all) => all.iter().find_map(|own| read(own, words)),
        Shape::Text(own) if own.galley.text() == words => {
            let inks = own.galley.job.sections.iter().map(|section| section.format.color);
            let is_clear = own
                .override_text_color
                .map_or_else(|| inks.into_iter().all(|ink| ink.a() == 0), |ink| ink.a() == 0);
            (own.opacity_factor > 0.0 && !is_clear).then(|| own.visual_bounding_rect())
        }
        _ => None,
    }
}

impl Screen for Window {
    fn new() -> Self {
        Self(None)
    }

    fn frame(&mut self, said: Said<'_>, hands: &[Hand], seconds: f64) -> Vec<(u32, Value)> {
        if let Some(harness) = &mut self.0 {
            match said {
                Said::Nothing => {}
                Said::Done => harness.state().is_done(),
                Said::Shows(own) => harness.state_mut().show(own.clone()),
            }
        }
        let harness = self.0.get_or_insert_with(|| {
            let Said::Shows(first) = said else { panic!("the add-on shows something first") };
            let first = first.clone();
            let harness = Bench::harness(first, Place::Page, Theme::Dark, vec2(640.0, 480.0));
            motion::set_reduced(&harness.ctx, false);
            harness
        });
        let now = harness.ctx.input(|input| input.time);
        let input = harness.input_mut();
        input.time = Some(now + seconds);
        input.events.extend(hands.iter().map(event));
        harness.step();
        harness.state().done()
    }

    fn find(&self, words: &str) -> Option<Rect> {
        let shapes = &self.0.as_ref()?.output().shapes;
        let own = shapes.iter().find_map(|ClippedShape { clip_rect, shape, .. }| {
            read(shape, words).filter(|own| clip_rect.intersects(*own))
        })?;
        Some(Rect::new(Pos::new(own.min.x, own.min.y), Pos::new(own.max.x, own.max.y)))
    }

    fn is_moving(&self) -> bool {
        let windows = self.0.as_ref().map(|own| &own.output().viewport_output);
        let own = windows.and_then(|all| all.get(&ViewportId::ROOT));
        own.is_some_and(|own| own.repaint_delay < Duration::MAX)
    }
}

walks!(Window);

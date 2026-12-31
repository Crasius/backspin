//! The walks every painter has to hold ([`bsp_view_walks`]), on the smallest one.

mod painter;

use backspin_contract::view::{Node, Value};
use bsp_view::{Event, Rect};
use bsp_view_walks::{Hand, Said, Screen, walks};
use painter::Tiny;

#[derive(Default)]
struct Window {
    stage: Tiny,
    shown: Node,
}

impl Screen for Window {
    fn new() -> Self {
        Self::default()
    }

    fn frame(&mut self, said: Said<'_>, hands: &[Hand], seconds: f64) -> Vec<(u32, Value)> {
        let mut stage = std::mem::take(&mut self.stage);
        if let Said::Shows(own) = said {
            self.shown = own.clone();
            stage.answers += 1;
        }
        stage.heard += u64::from(!matches!(said, Said::Nothing));
        stage.now += seconds;
        for hand in hands {
            match hand {
                Hand::Pointer(own) => {
                    stage.pointer = own.at().or(stage.pointer);
                    stage.events.push(*own);
                }
                Hand::Key(key, keys) => {
                    stage.events.extend((*key == "Escape").then_some(Event::Gone));
                    stage.keys.push((key, *keys));
                }
            }
        }
        self.stage = stage.next(&self.shown);
        self.stage.takes()
    }

    fn find(&self, words: &str) -> Option<Rect> {
        self.stage.at(words)
    }

    fn is_moving(&self) -> bool {
        self.stage.due.is_some()
    }
}

walks!(Window);

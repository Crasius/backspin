//! A view's frame-in record: what the app tells a view about one of its frames. The app writes it
//! when something changed for the view; the view reads it as untrusted bytes all the same, since
//! both ends are built from this one file.
//!
//! ```text
//! u32 MAGIC | u64 number | u64 holds | f64 time | f32 step | f32 width | f32 height
//! | f32 pixels per point | u8 flags | u32 anchors | anchors | u32 events | events
//! anchor: u64 id | 4 x f32 rectangle | 4 x f32 clip rectangle      (window coordinates)
//! event:  u64 number | u8 tag | the tag's fields
//! ```
//!
//! - `number` counts the view's frame-ins from 1. `holds` is the serial of the newest paint
//!   list the app took, so the view knows which texture changes arrived.
//! - **Input is sent until it is answered.** A frame-in the view never read (the app wrote the
//!   next one first) must not lose a key: every event carries the number of the frame-in that
//!   had it first, the app repeats the events of every frame-in the view did not answer yet,
//!   and the view takes those above the number it handled last.
//! - **The clipboard is the app's.** A paste is `Paste` with the clipboard's text; Copy and Cut
//!   are `Key` events named `Copy` and `Cut` (egui's names for those keys), so the format stays
//!   as it was; the text a view copied comes back in its paint list (`crate::paint`).

use crate::wire::{Reader, Short, Writer};

pub const MAGIC: u32 = 0x3146_4352;
/// Anchors a frame-in may hold (our own).
pub const MAX_ANCHORS: usize = 512;
/// Events a frame-in may hold (our own); the app drops the oldest above it.
pub const MAX_EVENTS: usize = 256;

/// `flags`: the view holds the keyboard focus.
pub const FOCUSED: u8 = 1;
/// `flags`: the user asked for reduced motion.
pub const REDUCED_MOTION: u8 = 2;
/// `flags`: the light theme.
pub const LIGHT: u8 = 4;

/// Shift, Ctrl and Alt as bits of an event's `modifiers`.
pub const SHIFT: u8 = 1;
pub const CTRL: u8 = 2;
pub const ALT: u8 = 4;

/// A rectangle as `[left, top, right, bottom]` in points.
pub type Rect = [f32; 4];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub id: u64,
    pub rect: Rect,
    pub clip: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Head {
    pub number: u64,
    pub holds: u64,
    /// The app's egui time and its predicted frame length, so animations run on its clock.
    pub time: f64,
    pub step: f32,
    pub size: [f32; 2],
    pub pixels_per_point: f32,
    pub flags: u8,
}

/// One input meant for the view. Positions are window coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event<'a> {
    Moved {
        at: [f32; 2],
    },
    Button {
        at: [f32; 2],
        button: u8,
        pressed: bool,
        modifiers: u8,
    },
    /// The pointer left the view's rectangles.
    Gone,
    Wheel {
        delta: [f32; 2],
        modifiers: u8,
    },
    /// A key by egui's name for it.
    Key {
        name: &'a str,
        pressed: bool,
        repeat: bool,
        modifiers: u8,
    },
    Text(&'a str),
    Paste(&'a str),
    /// Tab reached the view: focus its first (`forward`) or last widget.
    Focus {
        forward: bool,
    },
}

/// Writes a frame-in into `out` and returns its length.
pub fn encode<'a>(
    out: &mut [u8],
    head: &Head,
    anchors: &[Anchor],
    events: impl ExactSizeIterator<Item = (u64, Event<'a>)>,
) -> Result<usize, Short> {
    let mut w = Writer::new(out);
    w.u32(MAGIC)?;
    w.u64(head.number)?;
    w.u64(head.holds)?;
    w.f64(head.time)?;
    for value in [head.step, head.size[0], head.size[1], head.pixels_per_point] {
        w.f32(value)?;
    }
    w.u8(head.flags)?;
    w.count(anchors.len())?;
    for anchor in anchors {
        w.u64(anchor.id)?;
        for value in anchor.rect.into_iter().chain(anchor.clip) {
            w.f32(value)?;
        }
    }
    w.count(events.len())?;
    for (number, event) in events {
        w.u64(number)?;
        put_event(&mut w, &event)?;
    }
    Ok(w.written())
}

fn put_text(w: &mut Writer<'_>, text: &str) -> Result<(), Short> {
    w.count(text.len())?;
    w.put(text.as_bytes())
}

fn put_event(w: &mut Writer<'_>, event: &Event<'_>) -> Result<(), Short> {
    match *event {
        Event::Moved { at } => {
            w.u8(0)?;
            w.f32(at[0])?;
            w.f32(at[1])
        }
        Event::Button { at, button, pressed, modifiers } => {
            w.u8(1)?;
            w.f32(at[0])?;
            w.f32(at[1])?;
            w.put(&[button, u8::from(pressed), modifiers])
        }
        Event::Gone => w.u8(2),
        Event::Wheel { delta, modifiers } => {
            w.u8(3)?;
            w.f32(delta[0])?;
            w.f32(delta[1])?;
            w.u8(modifiers)
        }
        Event::Key { name, pressed, repeat, modifiers } => {
            w.put(&[4, u8::from(pressed), u8::from(repeat), modifiers])?;
            put_text(w, name)
        }
        Event::Text(text) => {
            w.u8(5)?;
            put_text(w, text)
        }
        Event::Paste(text) => {
            w.u8(6)?;
            put_text(w, text)
        }
        Event::Focus { forward } => w.put(&[7, u8::from(forward)]),
    }
}

/// A frame-in's bytes, read field by field.
pub struct FrameIn<'a> {
    pub head: Head,
    anchors: usize,
    rest: Reader<'a>,
}

impl<'a> FrameIn<'a> {
    /// The head of `bytes`; `Err` for bytes that are no frame-in.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Short> {
        let mut r = Reader::new(bytes);
        if r.u32()? != MAGIC {
            return Err(Short);
        }
        let head = Head {
            number: r.u64()?,
            holds: r.u64()?,
            time: r.f64()?,
            step: r.f32()?,
            size: [r.f32()?, r.f32()?],
            pixels_per_point: r.f32()?,
            flags: r.u8()?,
        };
        let anchors = r.count()?;
        if anchors > MAX_ANCHORS {
            return Err(Short);
        }
        Ok(Self { head, anchors, rest: r })
    }

    /// Hands every anchor to `anchor`, then every event to `event`.
    pub fn read(
        mut self,
        mut anchor: impl FnMut(Anchor),
        mut event: impl FnMut(u64, Event<'a>),
    ) -> Result<(), Short> {
        let rest = &mut self.rest;
        for _ in 0..self.anchors {
            anchor(Anchor { id: rest.u64()?, rect: take_rect(rest)?, clip: take_rect(rest)? });
        }
        let events = rest.count()?;
        if events > MAX_EVENTS {
            return Err(Short);
        }
        for _ in 0..events {
            let number = rest.u64()?;
            event(number, take_event(rest)?);
        }
        Ok(())
    }
}

fn take_rect(r: &mut Reader<'_>) -> Result<Rect, Short> {
    Ok([r.f32()?, r.f32()?, r.f32()?, r.f32()?])
}

fn take_text<'a>(r: &mut Reader<'a>) -> Result<&'a str, Short> {
    let len = r.count()?;
    std::str::from_utf8(r.take(len)?).map_err(|_| Short)
}

fn take_event<'a>(r: &mut Reader<'a>) -> Result<Event<'a>, Short> {
    Ok(match r.u8()? {
        0 => Event::Moved { at: [r.f32()?, r.f32()?] },
        1 => Event::Button {
            at: [r.f32()?, r.f32()?],
            button: r.u8()?,
            pressed: r.u8()? != 0,
            modifiers: r.u8()?,
        },
        2 => Event::Gone,
        3 => Event::Wheel { delta: [r.f32()?, r.f32()?], modifiers: r.u8()? },
        4 => {
            let (pressed, repeat, modifiers) = (r.u8()? != 0, r.u8()? != 0, r.u8()?);
            Event::Key { name: take_text(r)?, pressed, repeat, modifiers }
        }
        5 => Event::Text(take_text(r)?),
        6 => Event::Paste(take_text(r)?),
        7 => Event::Focus { forward: r.u8()? != 0 },
        _ => return Err(Short),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_in_round_trips_and_cut_bytes_are_an_error() {
        let head = Head {
            number: 9,
            holds: 7,
            time: 12.5,
            step: 0.004,
            size: [1280.0, 800.0],
            pixels_per_point: 1.25,
            flags: FOCUSED | REDUCED_MOTION,
        };
        let anchors = [Anchor { id: 3, rect: [1.0, 2.0, 3.0, 4.0], clip: [0.0, 0.0, 9.0, 9.0] }];
        let events = [
            (8, Event::Moved { at: [5.0, 6.0] }),
            (8, Event::Button { at: [5.0, 6.0], button: 0, pressed: true, modifiers: SHIFT }),
            (9, Event::Key { name: "Tab", pressed: true, repeat: false, modifiers: 0 }),
            (9, Event::Text("ä")),
            (9, Event::Wheel { delta: [0.0, -3.0], modifiers: CTRL }),
            (9, Event::Focus { forward: false }),
        ];
        let mut buf = [0_u8; 512];
        let len = encode(&mut buf, &head, &anchors, events.iter().copied()).unwrap();

        let parsed = FrameIn::parse(&buf[..len]).unwrap();
        assert_eq!(parsed.head, head);
        let (mut got_anchors, mut got_events) = (Vec::new(), Vec::new());
        parsed.read(|a| got_anchors.push(a), |n, e| got_events.push((n, e))).unwrap();
        assert_eq!(got_anchors, anchors);
        assert_eq!(got_events, events);

        for cut in 0..len {
            let whole = FrameIn::parse(&buf[..cut]).and_then(|f| f.read(|_| {}, |_, _| {}));
            assert_eq!(whole, Err(Short), "cut at {cut}");
        }
        assert!(encode(&mut [0_u8; 40], &head, &anchors, events.iter().copied()).is_err());
    }
}

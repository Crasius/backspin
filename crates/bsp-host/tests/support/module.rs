//! Small modules made for a test ([`Module`]): each kind of message gets a prepared answer, with
//! a line of code before it.

use std::fmt::Write as _;

use backspin_contract::message::{FromAddon, ViewId};
use backspin_contract::package::Setup;
use backspin_contract::place::{Content, Contribution, Place as Where};
use backspin_contract::view::{Kind, Node, TextStyle};
use backspin_contract::{Blob, CONTRACT, encode};

/// Stands in a prepared answer for the number of the view, or of the call, that was asked: the
/// module puts that one there. An answer names it once. It takes two bytes, as every number does
/// that a test gets to.
pub const ASKED: u64 = 0x7E7E;
/// How [`ASKED`] stands in an answer: a sign for two bytes, and they.
const SPELLED: [u8; 3] = [0xCD, 0x7E, 0x7E];
/// Where the first answer lies.
const FIRST: usize = 1024;

/// What a module does.
pub struct Module {
    setup: Setup,
    reactions: Vec<Reaction>,
}

struct Reaction {
    /// The first two letters of the message's name.
    name: [u8; 2],
    /// Where the asked number stands in the message, counted from its start.
    number: usize,
    code: String,
    answer: Vec<FromAddon>,
}

impl Module {
    pub fn new(setup: Setup) -> Self {
        Self { setup, reactions: Vec::new() }
    }

    /// Runs `code` at every message called `name` and answers with `answer`.
    pub fn on(mut self, name: &str, code: &str, answer: Vec<FromAddon>) -> Self {
        let letters = name.as_bytes();
        // A map of one, the name, a map, the text `view` or `call`, and there it is.
        let (name, number) = ([letters[0], letters[1]], 1 + 1 + name.len() + 1 + 5);
        self.reactions.push(Reaction { name, number, code: code.to_owned(), answer });
        self
    }

    pub fn made(self) -> Vec<u8> {
        let (mut data, mut at) = (String::new(), FIRST);
        let mut put = |answer: &Vec<FromAddon>| {
            let bytes = encode(answer);
            let (place, length) = (at, bytes.len());
            writeln!(data, "(data (i32.const {place}) \"{}\")", spelled(&bytes)).unwrap();
            at += length + 8;
            let number = bytes.windows(3).position(|own| own == SPELLED);
            (place, length, number.map(|own| place + own))
        };
        let nothing = put(&Vec::new());
        let setup =
            put(&vec![FromAddon::Setup { contract: CONTRACT, setup: Box::new(self.setup) }]);
        let placed: Vec<_> = self.reactions.iter().map(|own| put(&own.answer)).collect();
        let room = at.div_ceil(65_536) * 65_536;
        let pages = room / 65_536 + 1;
        let mut react = String::new();
        for (own, (place, length, number)) in self.reactions.iter().zip(placed) {
            let name = u16::from_le_bytes(own.name);
            let fill = number.map_or(String::new(), |number| {
                let from = room + own.number;
                format!("(call $number (i32.const {from}) (i32.const {}))", number + 1)
            });
            writeln!(
                react,
                "(if (i32.eq (local.get $name) (i32.const {name})) (then {} {fill} \
                 (return (call $answer (i32.const {place}) (i32.const {length})))))",
                own.code
            )
            .unwrap();
        }
        wat::parse_str(format!(
            r#"(module
              (import "backspin" "ask" (func $ask (param i32 i32) (result i32)))
              (memory (export "memory") {pages})
              {data}
              (func (export "backspin_room") (param i32) (result i32) (i32.const {room}))
              (func $answer (param $at i32) (param $length i32) (result i64)
                (i64.or (i64.shl (i64.extend_i32_u (local.get $at)) (i64.const 32))
                        (i64.extend_i32_u (local.get $length))))
              ;; It has nothing to say, which is an answer too.
              (func $nothing (result i64)
                (call $answer (i32.const {nothing_at}) (i32.const {nothing_length})))
              {looks}
              ;; Puts the number at `from`, of one, two or three bytes, into the two at `to`.
              (func $number (param $from i32) (param $to i32) (local $first i32)
                (local.set $first (i32.load8_u (local.get $from)))
                (if (i32.eq (local.get $first) (i32.const 0xCD))
                  (then (return (i32.store16 (local.get $to)
                    (i32.load16_u offset=1 (local.get $from))))))
                (i32.store8 (local.get $to) (i32.const 0))
                (i32.store8 offset=1 (local.get $to)
                  (select (i32.load8_u offset=1 (local.get $from)) (local.get $first)
                    (i32.eq (local.get $first) (i32.const 0xCC)))))
              (func (export "backspin_handle") (param i32) (result i64)
                (local $name i32)
                (local.set $name (i32.load16_u (i32.const {name})))
                ;; `Setup` stands alone, as a text of five letters.
                (if (i32.eq (i32.load8_u (i32.const {room})) (i32.const 0xA5))
                  (then
                    (return (call $answer (i32.const {setup_at}) (i32.const {setup_length})))))
                {react}
                (call $nothing)))"#,
            name = room + 2,
            looks = looks(room),
            setup_at = setup.0,
            setup_length = setup.1,
            nothing_at = nothing.0,
            nothing_length = nothing.1,
        ))
        .unwrap()
    }
}

/// What a prepared line of code can ask, for a module whose messages lie at `room`.
fn looks(room: usize) -> String {
    format!(
        r";; Calls itself without an end, as `coach::Coach::thread` does, and puts something on the
      ;; stack each time. Like that of a real module it begins at a number and grows down to 0.
      (global $stack (mut i32) (i32.const 0x10000))
      (func $_ZN5coach5Coach6thread17h0123456789abcdefE
        (global.set $stack (i32.sub (global.get $stack) (i32.const 0x1000)))
        (i32.store (global.get $stack) (i32.const 1))
        (call $_ZN5coach5Coach6thread17h0123456789abcdefE))
      ;; Whether the host's answer to a question of eight bytes holds these seven bytes. It
      ;; takes the room of the message, whose number is gone then.
      (func $says (param $question i64) (param $seven i64) (result i32)
        (local $at i32) (local $end i32)
        (i64.store (i32.const 16) (local.get $question))
        (local.set $at (i32.const {room}))
        (local.set $end (i32.add (local.get $at) (call $ask (i32.const 16) (i32.const 8))))
        (loop $next
          (if (i64.eq (local.get $seven)
                (i64.and (i64.load (local.get $at)) (i64.const 0xFFFFFFFFFFFFFF)))
            (then (return (i32.const 1))))
          (local.set $at (i32.add (local.get $at) (i32.const 1)))
          (br_if $next (i32.lt_u (local.get $at) (local.get $end))))
        (i32.const 0))
      ;; Whether the message says these eight letters right after its name.
      (func $names (param $eight i64) (result i32)
        (i64.eq (local.get $eight) (i64.load (i32.add (i32.const {word})
          (i32.and (i32.load8_u (i32.const {length})) (i32.const 31))))))",
        length = room + 1,
        word = room + 3,
    )
}

fn spelled(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        write!(text, "\\{byte:02x}").unwrap();
        text
    })
}

/// A module that shows `size` bytes of text in every view, and at an `Act` runs `act` and shows
/// it again.
pub fn showing(size: usize, act: &str) -> Vec<u8> {
    let kind = Kind::text("x".repeat(size), TextStyle::default());
    let content = Blob(encode(&Content::View(Node { kind, ..Node::default() })));
    let shown = || {
        let content = content.clone();
        vec![FromAddon::Shown { view: ViewId(ASKED), revision: 1, content }]
    };
    Module::new(page()).on("Show", "", shown()).on("Act", act, shown()).made()
}

/// One page.
pub fn page() -> Setup {
    let contributions = vec![Contribution::new("page", Where::Page, "Page")];
    Setup { contributions, ..Setup::default() }
}

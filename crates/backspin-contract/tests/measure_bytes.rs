//! How long the contract's bytes take, beside a general library:
//! `cargo test --release -p backspin-contract --test measure_bytes -- --ignored --nocapture`.

use std::hint::black_box;
use std::time::Instant;

use backspin_contract::clip::{Clip, ClipId, Moment, Span, Time};
use backspin_contract::view::{Icon, Kind, Look, Node, On, Reaction, TextStyle};
use backspin_contract::{Blob, decode, encode};
use serde::Serialize;
use serde::de::DeserializeOwned;

fn node(kind: Kind, children: Vec<Node>) -> Node {
    Node { kind, children, ..Node::default() }
}

/// 60 rows of 4 parts each: 301 nodes.
fn tree() -> Node {
    let word = |text: String| node(Kind::text(text, TextStyle::Label), Vec::new());
    let row = |at: u32| {
        let icon = Kind::Icon(Icon::TROPHY);
        let button = Kind::Button {
            label: "Open".into(),
            icon: Some(Icon::PLAY),
            weight: backspin_contract::view::Weight::Quiet,
            is_busy: false,
        };
        let mut open = node(button, Vec::new());
        open.on.push(Reaction { on: On::Click, action: at });
        let look = Look { grow: 1.0, hint: "Victory".into(), ..Look::default() };
        let name = Node { look: Box::new(look), ..word(format!("Match {at}")) };
        node(Kind::Row, vec![node(icon, Vec::new()), name, word("12/3/7".into()), open])
    };
    node(Kind::Column, (0..60).map(row).collect())
}

fn clips() -> Vec<Clip> {
    let clip = |at: u32| Clip {
        id: ClipId(u128::from(at) << 64 | 0xff),
        game: "league-of-legends".into(),
        game_name: "League of Legends".into(),
        title: format!("Clip {at}"),
        created: Time(1_700_000_000_000 + i64::from(at) * 90_000),
        length: Span(30_000),
        bytes: 40_000_000,
        is_here: true,
        moments: vec![
            Moment {
                kind: "kill".into(),
                label: "Kill".into(),
                at: Span(9_000),
                ..Moment::default()
            };
            2
        ],
        facts: [("league/match".to_owned(), Blob(vec![7; 200]))].into(),
        ..Clip::default()
    };
    (0..3000).map(clip).collect()
}

/// The fastest of many rounds of each, in microseconds. They take turns, so what else the machine
/// does falls on all of them.
fn best<const N: usize>(rounds: u32, work: [&dyn Fn(); N]) -> [f64; N] {
    let mut best = [f64::MAX; N];
    for _ in 0..rounds {
        for (best, work) in best.iter_mut().zip(work) {
            #[expect(clippy::disallowed_methods, reason = "a measurement is about real time")]
            let start = Instant::now();
            work();
            *best = best.min(start.elapsed().as_secs_f64() * 1e6);
        }
    }
    best
}

#[expect(clippy::print_stdout, reason = "the numbers are what it is run for")]
fn compare<T: Serialize + DeserializeOwned>(name: &str, rounds: u32, value: &T) {
    let bytes = encode(value);
    let [write, their_write, read, their_read] = best(
        rounds,
        [
            &|| drop(black_box(encode(black_box(value)))),
            &|| drop(black_box(rmp_serde::to_vec_named(black_box(value)))),
            &|| drop(black_box(decode::<T>(black_box(&bytes)))),
            &|| drop(black_box(rmp_serde::from_slice::<T>(black_box(&bytes)))),
        ],
    );
    println!(
        "{name}: {} bytes; written in {write:.1} us (rmp-serde {their_write:.1}), read in {read:.1} us (rmp-serde {their_read:.1})",
        bytes.len(),
    );
}

#[test]
#[ignore = "measure: how long the contract's bytes take; run in release"]
fn a_view_and_a_library() {
    compare("a tree of 301 nodes", 3000, &tree());
    compare("3,000 clips", 100, &clips());
}

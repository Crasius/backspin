//! Which line of a look counts: the later one wins, field by field, and here it is said which that
//! was, in the words an author writes.

use std::fmt::Write as _;

use backspin_contract::view::{Around, Cond, Look, Paint, Room};

/// One thing a look says, and the line it comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// `fill`.
    pub what: &'static str,
    /// `when(Hover)`, or `base` for what it says without a condition.
    pub by: String,
    /// The ones it stands over, the last first.
    pub over: Vec<String>,
}

/// The lines of `look` that count now, for whoever stands where `eyes` looks from.
pub(super) fn of(look: &Look, eyes: &dyn Around) -> Vec<Line> {
    let mut all: Vec<Line> = Vec::new();
    let mut lay = |by: &str, paint: Option<&Paint>, room: Option<&Room>| {
        let paint = paint.map(of_paint).into_iter().flatten();
        let room = room.map(of_room).into_iter().flatten();
        for (what, _) in paint.chain(room).filter(|(_, is_said)| *is_said) {
            match all.iter_mut().find(|own| own.what == what) {
                Some(own) => own.over.insert(0, std::mem::replace(&mut own.by, by.to_owned())),
                None => all.push(Line { what, by: by.to_owned(), over: Vec::new() }),
            }
        }
    };
    lay("base", look.paint.as_deref(), look.room.as_deref());
    for when in look.when.iter().filter(|own| own.on.holds(eyes) == Some(true)) {
        let room = (!when.on.is_of_the_hand()).then_some(&when.room);
        lay(&format!("when({})", words(&when.on)), Some(&when.paint), room);
    }
    all
}

/// What a paint says, by the words of the SDK. A field left out here does not compile.
fn of_paint(own: &Paint) -> Vec<(&'static str, bool)> {
    let Paint {
        fill,
        ink,
        edge,
        corners,
        shade,
        opacity,
        turn,
        scale,
        shift,
        at,
        by,
        cuts,
        part,
        is_hidden,
        cursor,
    } = own;
    vec![
        ("fill", fill.is_some()),
        ("ink", ink.is_some()),
        ("edge", edge.is_some()),
        ("corners", corners.is_some()),
        ("shade", shade.is_some()),
        ("opacity", opacity.is_some()),
        ("turn", turn.is_some()),
        ("scale", scale.is_some()),
        ("shift", shift.is_some()),
        ("at", at.is_some()),
        ("by", by.is_some()),
        ("cuts", cuts.is_some()),
        ("part", part.is_some()),
        ("hidden", is_hidden.is_some()),
        ("cursor", cursor.is_some()),
    ]
}

fn of_room(own: &Room) -> Vec<(&'static str, bool)> {
    let Room {
        pad,
        gap,
        width,
        height,
        least_width,
        least_height,
        most_width,
        most_height,
        ratio,
        grow,
        runs,
        spread,
        stands,
        align,
        columns,
        least_cell,
        span,
        scrolls,
        is_gone,
        sticks,
        rank,
        letters,
    } = own;
    vec![
        ("pad", pad.is_some()),
        ("gap", gap.is_some()),
        ("width", width.is_some()),
        ("height", height.is_some()),
        ("min_width", least_width.is_some()),
        ("min_height", least_height.is_some()),
        ("max_width", most_width.is_some()),
        ("max_height", most_height.is_some()),
        ("ratio", ratio.is_some()),
        ("grow", grow.is_some()),
        ("across or down", runs.is_some()),
        ("spread", spread.is_some()),
        ("stands", stands.is_some()),
        ("align", align.is_some()),
        ("columns", columns.is_some()),
        ("cells_from", least_cell.is_some()),
        ("span", span.is_some()),
        ("scrolls", scrolls.is_some()),
        ("gone", is_gone.is_some()),
        ("sticks", sticks.is_some()),
        ("goes_first", rank.is_some()),
        ("letters", letters.is_some()),
    ]
}

/// A condition as an author writes it: `Hover & !Selected`, `narrow(520)`.
fn words(own: &Cond) -> String {
    let joined = |all: &[Cond], sign: &str| {
        let one = |own: &Cond| match own {
            Cond::All(all) | Cond::Any(all) if all.len() > 1 => format!("({})", words(own)),
            _ => words(own),
        };
        all.iter().map(one).collect::<Vec<_>>().join(sign)
    };
    let between = |[least, below]: [&str; 2], from: f32, to: f32| match (from > 0.0, to) {
        (false, to) => format!("{below}({to})"),
        (true, to) if to.is_finite() => format!("{least}({from}) & {below}({to})"),
        (true, _) => format!("{least}({from})"),
    };
    match own {
        Cond::Is(state) => format!("{state:?}"),
        Cond::Live { key, from, to } => {
            let mut own = if key.is_empty() { "the range" } else { key }.to_owned();
            let _never = if from.to_bits() == to.to_bits() {
                write!(own, " is {from}")
            } else {
                write!(own, " in {from}..={to}")
            };
            own
        }
        Cond::Plays(key) => format!("{key} plays"),
        Cond::Wide { from, below } => between(["wide", "narrow"], *from, *below),
        Cond::High { from, below } => between(["high", "low"], *from, *below),
        Cond::Within(name, own) => format!("within({name:?}, {})", words(own)),
        Cond::Anywhere(name, own) => format!("anywhere({name:?}, {})", words(own)),
        Cond::Not(own) => match &**own {
            Cond::All(all) | Cond::Any(all) if all.len() > 1 => format!("!({})", words(own)),
            _ => format!("!{}", words(own)),
        },
        Cond::All(all) if all.is_empty() => "true".to_owned(),
        Cond::Any(all) if all.is_empty() => "false".to_owned(),
        Cond::All(all) => joined(all, " & "),
        Cond::Any(all) => joined(all, " | "),
    }
}

#[cfg(test)]
mod tests {
    use backspin_contract::view::{State, When};

    use super::*;

    #[test]
    fn a_condition_reads_as_it_is_written() {
        let is = Cond::Is;
        let not = |own| Cond::Not(Box::new(own));
        let any = Cond::Any(vec![is(State::Hover), is(State::Focus)]);
        let live = |from, to| Cond::Live { key: "open".into(), from, to };
        let cases = [
            (Cond::All(vec![is(State::Hover), not(is(State::Selected))]), "Hover & !Selected"),
            (Cond::All(vec![any.clone(), is(State::Busy)]), "(Hover | Focus) & Busy"),
            (not(any.clone()), "!(Hover | Focus)"),
            (Cond::Within("card".into(), Box::new(any)), "within(\"card\", Hover | Focus)"),
            (Cond::Anywhere("a".into(), Box::new(is(State::Busy))), "anywhere(\"a\", Busy)"),
            (Cond::Wide { from: 0.0, below: 520.0 }, "narrow(520)"),
            (Cond::Wide { from: 520.0, below: f32::INFINITY }, "wide(520)"),
            (Cond::High { from: 0.0, below: 300.5 }, "low(300.5)"),
            (live(1.0, 1.0), "open is 1"),
            (live(0.0, 40.0), "open in 0..=40"),
            (Cond::default(), "true"),
        ];
        for (cond, expected) in cases {
            assert_eq!(words(&cond), expected);
        }
    }

    /// Hovered, 400 points wide.
    struct Here;

    impl Around for Here {
        fn is(&self, state: State) -> bool {
            state == State::Hover
        }
        fn live(&self, _: &str) -> Option<[f32; 2]> {
            None
        }
        fn room(&self) -> [f32; 2] {
            [400.0, 300.0]
        }
        fn within(&self, _: &str, _: &Cond) -> Option<bool> {
            None
        }
        fn anywhere(&self, _: &str, _: &Cond) -> Option<bool> {
            None
        }
    }

    #[test]
    fn the_later_line_counts_and_names_what_it_stands_over() {
        let paint = |opacity: f32| Paint { opacity: Some(opacity.into()), ..Paint::default() };
        let room = Room { grow: Some(1.0), ..Room::default() };
        let when = |on, paint| When { on, paint, room: room.clone() };
        let narrow = Cond::Wide { from: 0.0, below: 500.0 };
        let look = Look {
            paint: Some(Box::new(Paint { cuts: Some(true), ..paint(0.5) })),
            when: vec![
                when(narrow, paint(0.6)),
                when(Cond::Is(State::Busy), paint(0.7)),
                when(Cond::Is(State::Hover), paint(1.0)),
            ],
            ..Look::default()
        };
        let line = |what, by: &str, over: &[&str]| {
            let over = over.iter().map(|own| (*own).to_owned()).collect();
            Line { what, by: by.to_owned(), over }
        };
        let expected = [
            line("opacity", "when(Hover)", &["when(narrow(500))", "base"]),
            line("cuts", "base", &[]),
            line("grow", "when(narrow(500))", &[]),
        ];
        assert_eq!(of(&look, &Here), expected);
    }
}

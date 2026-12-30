use backspin_contract::encode;
use backspin_contract::package::Setup;
use backspin_contract::place::Contribution;

use super::*;

const MARKS: &str = "league.marks/1";

/// The points under test.
#[derive(Default)]
struct Town {
    points: Points<u32>,
    on: Vec<Package>,
}

fn point(name: &str) -> Point {
    Point { name: name.to_owned(), shape: 1 }
}

/// An add-on that gives to these points.
fn package(id: &str, gives: &[Point]) -> Package {
    let place =
        |at: usize, own: &Point| Contribution::new(format!("{at}"), Place::Point(own.clone()), "");
    let all = gives.iter().enumerate();
    let contributions = all.map(|(at, own)| place(at, own)).collect();
    let setup = Setup { contributions, ..Setup::default() };
    Package { id: id.to_owned(), name: id.to_uppercase(), setup, ..Package::default() }
}

fn list(count: usize) -> Blob {
    Blob(encode(&vec![7_u8; count]))
}

impl Town {
    fn with(names: &[&str]) -> Self {
        let on = names.iter().map(|own| package(own, &[point(MARKS)])).collect();
        Self { on, ..Self::default() }
    }

    fn reads(&mut self, reader: u32, about: u8) -> Vec<Step<u32>> {
        self.reads_for(reader, (MARKS, about), None).expect("it may read")
    }

    fn reads_for(
        &mut self,
        reader: u32,
        (name, about): (&str, u8),
        within: Option<(&str, u8)>,
    ) -> Result<Vec<Step<u32>>, Fault> {
        let about = Blob(vec![about]);
        let within = within
            .map(|(point, about)| Within { point: point.to_owned(), about: Blob(vec![about]) });
        let asked = Asked { point: point(name), about, within };
        self.points.reads((reader, "league"), asked, &self.on)
    }

    fn there_are(&mut self, on: Vec<Package>) -> Vec<Step<u32>> {
        self.on = on;
        self.points.there_are(&self.on)
    }

    fn gave(&mut self, own: u64, value: Blob) -> Vec<Step<u32>> {
        self.points.gave(view(own), Some(value))
    }
}

/// The view that was asked for as the `own`th.
const fn view(own: u64) -> ViewId {
    ViewId(FIRST + own)
}

/// Whom the add-ons are asked as, the first view as 1, and what each reader hears: a name alone
/// while it is on its way, else with how many elements it gave.
fn told(steps: &[Step<u32>]) -> (Vec<u64>, Vec<(u32, Vec<String>)>) {
    let asked = steps.iter().filter_map(|own| match own {
        Step::Ask { view, .. } => Some(view.0 - FIRST),
        _ => None,
    });
    let heard = steps.iter().filter_map(|own| match own {
        Step::Tell { readers, gifts } => {
            let gifts = gifts.iter().map(|own| match &own.value {
                None => own.addon.clone(),
                Some(value) => format!("{} {}", own.addon, elements(value)),
            });
            let gifts: Vec<String> = gifts.collect();
            Some(readers.iter().map(move |own| (*own, gifts.clone())))
        }
        _ => None,
    });
    (asked.collect(), heard.flatten().collect())
}

fn said(steps: &[Step<u32>]) -> Vec<(&str, &str)> {
    let own = steps.iter().filter_map(|own| match own {
        Step::Say { addon, text } => Some((addon.as_str(), text.as_str())),
        _ => None,
    });
    own.collect()
}

fn heard(steps: &[Step<u32>]) -> Vec<String> {
    told(steps).1.into_iter().next_back().map(|(_, own)| own).unwrap_or_default()
}

#[test]
fn everybody_is_asked_once_and_who_answered_does_not_wait_for_the_others() {
    let mut town = Town::with(&["notes", "tips"]);
    let steps = town.reads(1, 7);
    assert_eq!(told(&steps), (vec![1, 2], vec![(1, vec!["NOTES".into(), "TIPS".into()])]));
    assert!(matches!(steps[0], Step::Tell { .. }), "the word goes before the questions");

    assert_eq!(heard(&town.gave(2, list(3))), ["NOTES", "TIPS 3"]);
    let steps = town.reads(2, 7);
    assert_eq!(told(&steps), (vec![], vec![(2, vec!["NOTES".into(), "TIPS 3".into()])]));
    let both = told(&town.gave(1, list(1))).1;
    let all = vec!["NOTES 1".to_owned(), "TIPS 3".to_owned()];
    assert_eq!(both, [(1, all.clone()), (2, all)]);
}

#[test]
fn it_ends_with_the_last_that_reads_it_and_a_late_answer_reaches_nobody() {
    let mut town = Town::with(&["notes"]);
    town.reads(1, 7);
    town.reads(2, 7);
    assert_eq!(town.points.leaves(&1), []);
    let close = Step::Close { addon: "notes".to_owned(), view: view(1) };
    assert_eq!(town.points.leaves(&2), [close]);
    assert!(town.points.is_idle());

    // The reader is about another match now, and the answer for the one before comes.
    assert_eq!(told(&town.reads(3, 8)), (vec![2], vec![(3, vec!["NOTES".into()])]));
    assert_eq!(town.gave(1, list(1)), []);
    assert_eq!(heard(&town.gave(2, list(2))), ["NOTES 2"]);
}

#[test]
fn who_comes_and_goes_does_so_in_every_list_and_nobody_else_is_asked_again() {
    let mut town = Town::with(&["tips"]);
    town.reads(1, 7);
    town.gave(1, list(3));
    let both = vec![package("notes", &[point(MARKS)]), package("tips", &[point(MARKS)])];
    let steps = town.there_are(both.clone());
    assert_eq!(told(&steps), (vec![2], vec![(1, vec!["NOTES".into(), "TIPS 3".into()])]));
    assert_eq!(town.there_are(both), [], "nothing is different");

    let steps = town.there_are(vec![package("notes", &[point(MARKS)])]);
    assert_eq!(heard(&steps), ["NOTES"]);
    assert!(steps.contains(&Step::Close { addon: "tips".to_owned(), view: view(1) }));
}

#[test]
fn what_one_that_crashed_gave_goes_with_it_until_it_answers_again() {
    let mut town = Town::with(&["notes", "tips"]);
    town.reads(1, 7);
    town.gave(1, list(1));
    town.gave(2, list(3));
    assert_eq!(heard(&town.points.starts_again("tips")), ["NOTES 1", "TIPS"]);
    assert_eq!(heard(&town.gave(2, list(4))), ["NOTES 1", "TIPS 4"]);
}

#[test]
fn who_was_built_for_something_else_is_left_out_and_both_authors_read_it_once() {
    let mut town = Town::with(&["notes"]);
    town.on.push(package("old", &[point("league.marks/2")]));
    town.on.push(package("other", &[Point { name: MARKS.to_owned(), shape: 9 }]));
    let steps = town.reads(1, 7);
    assert_eq!(heard(&steps), ["NOTES"]);
    let said = said(&steps);
    let who: Vec<&str> = said.iter().map(|(addon, _)| *addon).collect();
    assert_eq!(who, ["league", "old", "league", "other"]);
    assert!(said[0].1.contains("`old` gives to `league.marks/2`"), "{said:?}");
    assert!(said[2].1.contains("another type"), "{said:?}");
    assert_eq!(self::said(&town.reads(2, 8)), []);
}

#[test]
fn one_that_gives_too_much_and_those_beyond_what_all_may_give_are_left_out() {
    let names = ["a", "b", "c", "d", "e", "f"];
    let mut town = Town::with(&names);
    town.reads(1, 7);
    let steps = town.gave(1, list(ELEMENTS + 1));
    assert_eq!(heard(&steps), ["B", "C", "D", "E", "F"]);
    assert_eq!(said(&steps)[0].0, "a");
    assert_eq!(heard(&town.gave(1, Blob(vec![0; BYTES + 1])))[0], "B");

    for view in 1..=4 {
        town.gave(view, list(ELEMENTS));
    }
    let steps = town.gave(5, list(ELEMENTS));
    assert_eq!(heard(&steps), ["A 2000", "B 2000", "C 2000", "D 2000", "F"]);
    assert_eq!(said(&steps)[0].0, "e", "the others have a part of their own");
    assert_eq!(heard(&town.gave(6, list(800))).last().map(String::as_str), Some("F 800"));

    // Once there is room the one that was left out is asked once more, for nobody kept it.
    let steps = town.gave(2, list(1));
    assert_eq!(told(&steps).0, [7]);
    assert_eq!(heard(&steps), ["A 2000", "B 1", "C 2000", "D 2000", "E", "F 800"]);
    assert!(steps.contains(&Step::Close { addon: "e".to_owned(), view: view(5) }));
    assert_eq!(heard(&town.gave(7, list(ELEMENTS)))[4], "E 2000");
}

/// Regression: the bounds were those of a registration, so one add-on with five of them filled the
/// list, and one that was refused took the room of those behind it all the same.
#[test]
fn an_add_on_has_one_part_however_often_it_gives() {
    let mut town = Town::with(&["zoo"]);
    town.on.insert(0, package("a", &[point(MARKS), point(MARKS), point(MARKS)]));
    town.reads(1, 7);
    town.gave(1, list(1_500));
    let steps = town.gave(2, list(1_000));
    assert_eq!(heard(&steps), ["A 1500", "A", "ZOO"]);
    assert_eq!(said(&steps).len(), 1, "{steps:?}");
    assert!(said(&steps)[0].1.contains("2000 elements"), "{steps:?}");
    assert_eq!(heard(&town.gave(3, list(499))), ["A 1500", "A 499", "ZOO"]);
    assert_eq!(heard(&town.gave(4, list(ELEMENTS)))[2], "ZOO 2000");
}

/// Regression: each subject somebody read had a view for each registration, without an end.
#[test]
fn an_add_on_is_asked_for_so_many_things_at_once_and_for_the_rest_when_there_is_room() {
    let own = vec![point(MARKS); 100];
    let mut town =
        Town { on: vec![package("a", &own), package("b", &[point(MARKS)])], ..Town::default() };
    let asked = |steps: &[Step<u32>], whose: &str| {
        let is_it = |own: &&Step<u32>| matches!(own, Step::Ask { addon, .. } if addon == whose);
        steps.iter().filter(is_it).count()
    };
    let steps: Vec<_> = (0..4).map(|about| town.reads(about.into(), about)).collect();
    assert_eq!(steps.iter().map(|own| asked(own, "a")).collect::<Vec<_>>(), [100, 100, 56, 0]);
    assert_eq!(steps.iter().map(|own| asked(own, "b")).collect::<Vec<_>>(), [1; 4]);
    assert_eq!(said(&steps[2])[0].0, "a");
    assert!(town.points.is_short());

    assert_eq!(town.points.leaves(&0).len(), 101);
    let steps = town.there_are(town.on.clone());
    assert_eq!((asked(&steps, "a"), asked(&steps, "b")), (100, 0));
    assert_eq!(told(&steps).1.iter().map(|(own, _)| *own).collect::<Vec<_>>(), [2, 3]);
    town.points.leaves(&1);
    town.there_are(town.on.clone());
    assert!(!town.points.is_short());
}

#[test]
fn a_circle_is_refused_where_it_closes_however_long_it_is() {
    let (gold, items) = ("league.gold/1", "league.items/1");
    let mut town = Town::default();
    // A page reads the marks; who gives them reads the gold, and who gives that the items.
    town.reads(1, 7);
    town.reads_for(2, (gold, 7), Some((MARKS, 7))).expect("gold for marks");
    town.reads_for(3, (items, 7), Some((gold, 7))).expect("items for gold");
    let refused = town.reads_for(4, (MARKS, 7), Some((items, 7))).expect_err("marks for items");
    assert_eq!(refused.kind, FaultKind::NotAllowed);
    assert!(refused.text.contains(MARKS) && refused.text.contains(items), "{refused}");
    assert!(town.reads_for(5, (MARKS, 7), Some((MARKS, 7))).is_err(), "nor for itself");
    assert!(town.reads_for(6, (items, 7), Some((MARKS, 7))).is_ok(), "two ways to one are none");

    // The circle is open again once nobody reads the items for any of it.
    town.points.leaves(&3);
    town.points.leaves(&6);
    assert!(town.reads_for(7, (MARKS, 7), Some((items, 7))).is_ok());
}

/// Regression: a circle was known by the point alone, so what lies in a clip could not be made of what
/// lies in the clips in it. Each about something new, such a chain needs an end of its own.
#[test]
fn the_same_point_about_something_else_is_no_circle_and_a_chain_has_an_end() {
    let mut town = Town::with(&["layers"]);
    town.reads(0, 0);
    for about in 1..8_u8 {
        let steps = town.reads_for(about.into(), (MARKS, about), Some((MARKS, about - 1)));
        assert_eq!(told(&steps.expect("a clip in a clip")).0, [u64::from(about) + 1]);
    }
    let refused = town.reads_for(8, (MARKS, 8), Some((MARKS, 7))).expect_err("the ninth");
    assert!(refused.text.contains("more than 8"), "{refused}");
    // Nor does the end of one chain lead into another one that makes it longer.
    let gold = "league.gold/1";
    town.reads_for(9, (gold, 0), None).expect("another page");
    town.reads_for(10, (gold, 1), Some((gold, 0))).expect("its own chain");
    assert!(town.reads_for(11, (MARKS, 0), Some((gold, 1))).is_err(), "eight and two");
    assert!(town.reads_for(12, (MARKS, 2), Some((gold, 1))).is_ok(), "six and two");
    town.points.leaves(&0);
    assert!(
        town.reads_for(13, (MARKS, 0), Some((MARKS, 7))).is_err(),
        "the last leads to the first"
    );
}

/// Regression: the package that took the place of another one was asked by what that had said of
/// itself, and what the one before had given stood there until the next word.
#[test]
fn who_is_another_one_gives_nothing_until_it_is_asked_anew() {
    let mut town = Town::with(&["notes", "tips"]);
    town.reads(1, 7);
    town.gave(1, list(1));
    town.gave(2, list(3));
    let steps = town.points.gone("tips");
    let close = Step::Close { addon: "tips".to_owned(), view: view(2) };
    assert_eq!(
        (told(&steps), steps.contains(&close)),
        ((vec![], vec![(1, vec!["NOTES 1".into()])]), true)
    );
    assert_eq!(town.gave(2, list(3)), [], "a late word of the one before");
    assert_eq!(town.points.gone("tips"), [], "it is known");
    let steps = town.there_are(town.on.clone());
    assert_eq!(told(&steps), (vec![3], vec![(1, vec!["NOTES 1".into(), "TIPS".into()])]));
}

#[test]
fn a_point_without_a_right_name_is_not_read_and_its_author_is_told_why() {
    let mut town = Town::default();
    let refused = town.reads_for(1, ("marks", 7), None).expect_err("it has no version");
    assert_eq!(refused.kind, FaultKind::NotAllowed);
    assert!(refused.text.contains("`marks`"), "{refused}");
    assert!(town.points.is_idle());
}

/// Regression: every line for an author was kept for as long as the host ran.
#[test]
fn what_was_said_to_authors_is_kept_only_for_the_last_lines() {
    let mut town = Town::with(&["notes"]);
    let mut reads = |at: usize| {
        let name = format!("league.marks-{at}/1");
        town.on = vec![package("old", &[point(&format!("league.marks-{at}/2"))])];
        let steps = town.reads_for(1, (&name, 7), None).expect("it may read");
        town.points.leaves(&1);
        said(&steps).len()
    };
    assert_eq!([reads(0), reads(0)], [2, 0]);
    for at in 1..=SAID / 2 {
        assert_eq!(reads(at), 2);
    }
    assert_eq!(reads(0), 2, "so long ago that it is said again");
    assert!(town.points.said.len() <= SAID);
}

#[test]
fn an_add_on_reads_only_so_many_at_once() {
    let mut town = Town::with(&["notes"]);
    for reader in 0..OPEN {
        town.reads(u32::try_from(reader).unwrap_or_default(), 7);
    }
    let refused = town.reads_for(1000, (MARKS, 7), None).expect_err("it is one too many");
    assert_eq!(refused.kind, FaultKind::Busy);
    town.points.leaves(&0);
    town.reads(1000, 7);
}

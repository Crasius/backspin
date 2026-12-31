//! The pointer of a test and what an add-on makes of it: what belongs together lights up together, a
//! chart knows the number under the hand, and the names of the columns stand above their rows.

use backspin::prelude::*;
use backspin::test::TestApp;
use backspin_contract::view::Kind;

#[derive(Default)]
struct Season {
    heard: State<Vec<String>>,
}

impl Addon for Season {
    fn setup(app: &mut Setup<Self>) {
        app.page("draw", "Draw", Self::draw);
        app.page("gold", "Gold", Self::gold);
        app.page("rounds", "Rounds", Self::rounds);
    }
}

#[expect(clippy::unused_self, reason = "a page is a method of its add-on")]
impl Season {
    fn draw(&self) -> View {
        let team = |name: &'static str| {
            text(name).on(PointerOver, Self::over.with(name.to_owned())).group(name)
        };
        let path = |name: &'static str, down: f32| {
            move |own: Area| {
                own.rect([0.0, down], [50.0, 10.0]).named(format!("{name}'s way")).group(name)
            }
        };
        let lit = |name: &'static str| {
            text(format!("{name} is looked at"))
                .hidden()
                .when(anywhere(name, Hover), Painted::shown)
        };
        column((
            row((team("Tide"), team("Ember"))),
            drawing(Drawing::new(50.0, 50.0))
                .area("tide", path("Tide", 0.0))
                .area("ember", path("Ember", 20.0)),
            column((lit("Tide"), lit("Ember"))),
        ))
    }

    fn over(&self, name: String, is_over: bool) {
        self.say(name + if is_over { " comes" } else { " goes" });
    }

    fn gold(&self) -> View {
        let gold = [0.0, 300.0, 900.0, 1200.0];
        kit::chart("Gold").line("Tide", gold).on_pick(Self::went).into_view()
    }

    fn went(&self, at: usize) {
        self.say(format!("minute {at}"));
    }

    fn rounds(&self) -> View {
        list(200, 20.0, |at| text(format!("round {at}")))
            .head(row((text("Round"), text("Won"))).height(28.0))
    }

    fn say(&self, what: String) {
        self.heard.update(|own| own.push(what));
    }
}

fn heard(app: &mut TestApp<Season>) -> Vec<String> {
    app.addon(|own| own.heard.get())
}

#[test]
fn all_of_one_name_know_of_the_hand_on_one_of_them() {
    let mut app = TestApp::<Season>::new();
    let mut page = app.page("draw");
    assert!(!page.sees("Tide is looked at"));
    assert!(page.hovers("Tide").sees("Tide is looked at"));
    assert!(!page.sees("Ember is looked at"));
    page.hovers("Ember's way");
    assert!(page.sees("Ember is looked at") && !page.sees("Tide is looked at"), "an area counts");
}

#[test]
fn what_the_pointer_comes_to_and_leaves_hears_of_it() {
    let mut app = TestApp::<Season>::new();
    app.page("draw").hovers("Tide").hovers("Tide").hovers("Ember").hovers("Ember's way");
    assert_eq!(heard(&mut app), ["Tide comes", "Tide goes", "Ember comes", "Ember goes"]);
}

#[test]
fn a_click_on_a_chart_brings_the_number_under_the_hand() {
    let mut app = TestApp::<Season>::new();
    let mut page = app.page("gold");
    page.hovers_at("Gold", [0.6, 0.5]).by_hand("Gold", Click);
    page.hovers_at("Gold", [1.0, 0.1]).by_hand("Gold", Click);
    assert_eq!(heard(&mut app), ["minute 2", "minute 3"], "the nearest one");
}

#[test]
fn the_head_of_a_list_is_a_row_of_its_own_and_the_others_keep_their_numbers() {
    let mut app = TestApp::<Season>::new();
    let page = app.page("rounds");
    let tree = page.tree();
    let Kind::List { count, first, heights, heads, has_head, .. } = &tree.kind else {
        panic!("it is a list")
    };
    assert_eq!((*count, *first, *has_head), (201, 1, true));
    assert_eq!((heights.as_slice(), heads.as_slice()), (&[(1, 28.0)][..], &[0][..]));
    let words: Vec<_> = tree.children[..2].iter().map(|own| own.words()).collect();
    assert_eq!(words, [vec!["Round", "Won"], vec!["round 0"]]);
}

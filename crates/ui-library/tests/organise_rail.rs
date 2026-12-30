//! What the rail of the shipped add-on `organise` costs a user with many collections. It counts the
//! bytes one drawing asks the heap for: they are the same on every PC, where a clock is not.

use backspin::contract::place::{Place, Subject};
use backspin::contract::view::{On, Value};
use backspin::test::{TestApp, clip};
use organise::TheAddon;
use ui_base::platform::heap::asked_by_thread;

/// The bytes a drawing of the rail with so many collections asks for, for each of them.
fn bytes_of_a_line(collections: usize) -> usize {
    let mut app = TestApp::<TheAddon>::new();
    let ace = app.clip(clip("cs2"));
    app.pick("Add to collection…", [ace]);
    for number in 0..collections {
        app.sheet().change(On::Create, Value::Text(format!("Collection {number}")));
    }
    app.close_sheet();
    let before = asked_by_thread();
    app.place(&Place::Rail, Subject::None);
    (asked_by_thread() - before) / collections
}

#[test]
fn a_line_of_the_rail_costs_as_much_among_300_collections_as_among_20() {
    let [few, some, many] = [20, 50, 300].map(bytes_of_a_line);
    assert!(
        some <= few * 5 / 4 && many <= few * 5 / 4,
        "a line asks for {few} bytes among 20 collections, {some} among 50, {many} among 300"
    );
}

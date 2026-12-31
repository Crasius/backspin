//! The same handlers everywhere. That is a question to the compiler: every event is given every kind of
//! handler here, and one that does not fit keeps this file from being compiled.
#![expect(
    clippy::unused_self,
    clippy::unused_async,
    reason = "what a handler looks like is all that counts here"
)]

use backspin::prelude::*;
use backspin::test::{Received, TestApp};

/// Says `$event` once with each kind of handler that takes nothing from it. `$handler` stands for the
/// handler there.
macro_rules! every_kind {
    ($handler:ident => $event:expr) => {{
        let on_open = Output::<()>::default();
        let on_open_id = Output::<u32>::default();
        let more = flag("more");
        given!($handler, $event, Self::hears);
        given!($handler, $event, Self::waits);
        given!($handler, $event, Self::takes::<u32>.with(7));
        given!($handler, $event, Self::waits_with::<u32>.with(7));
        given!($handler, $event, || ());
        given!($handler, $event, &on_open);
        given!($handler, $event, on_open.clone());
        given!($handler, $event, on_open_id.clone().with(7));
        given!($handler, $event, more.flip());
        given!($handler, $event, (more.flip(), Self::hears));
        given!($handler, $event, (more.flip(), more.on()));
        given!($handler, $event, (more.flip(), &on_open));
        given!($handler, $event, (more.flip(), on_open.clone()));
    }};
    ($brings:ty, $handler:ident => $event:expr) => {{
        let on_change = Output::<$brings>::default();
        every_kind!($handler => $event);
        given!($handler, $event, Self::takes::<$brings>);
        given!($handler, $event, Self::waits_with::<$brings>);
        given!($handler, $event, Self::takes_two::<$brings>.with(7));
        given!($handler, $event, Self::waits_with_two::<$brings>.with(7));
        given!($handler, $event, |_value: $brings| ());
        given!($handler, $event, &on_change);
        given!($handler, $event, on_change.clone());
        given!($handler, $event, (flag("more").flip(), &on_change));
    }};
}

macro_rules! given {
    ($handler:ident, $event:expr, $kind:expr) => {{
        let $handler = $kind;
        let _view = $event;
    }};
}

/// An id of the add-on's own, which an output can bring.
#[derive(Clone, Copy)]
struct NoteId;

/// A row that says two things.
#[component]
struct NoteRow {
    id: NoteId,
    on_open: Output,
    on_delete: Output<NoteId>,
}

impl Component for NoteRow {
    fn view(&self) -> View {
        let delete = button("Delete").on_click(Self::delete);
        row((text("Smoke late"), delete)).named("Note").on(Click, &self.on_open)
    }
}

impl NoteRow {
    fn delete(&self) {
        self.on_delete.send(self.id);
    }
}

#[derive(Default)]
struct Coach;

impl Addon for Coach {
    fn setup(app: &mut Setup<Self>) {
        app.page("views", "Views", Self::views);
        app.page("fields", "Fields", Self::fields);
        app.page("values", "Values", Self::values);
    }
}

impl Coach {
    fn views(&self) -> View {
        let line = || text("Ahri");
        every_kind!(handler => line().on_click(handler));
        every_kind!(handler => line().on_double_click(handler));
        every_kind!(handler => line().on_arrive(handler));
        every_kind!(handler => line().on_return(handler));
        every_kind!(handler => chip("Ace").on_remove(handler));
        every_kind!(handler => piece("Ahri").on_click(handler));
        every_kind!(handler => {
            drawing(Drawing::default()).area("site", |site| site.on_click(handler))
        });
        every_kind!(handler => entry("Open", handler));
        every_kind!(HandAt, handler => line().on(Click, handler));
        every_kind!(HandAt, handler => line().on(Drag, handler));
        every_kind!(HandAt, handler => line().on(Key::DELETE, handler));
        every_kind!(bool, handler => line().on(PointerOver, handler));
        every_kind!(String, handler => line().on_rename(handler));
        every_kind!(Carried, handler => line().takes_items("Move here", handler));
        every_kind!(Carried, handler => line().takes_order("Move here", handler));
        every_kind!(Vec<ClipId>, handler => line().takes_clips(|_| "Add".into(), handler));
        every_kind!(Moved, handler => line().takes_moved_clips(|_| "Move".into(), handler));
        every_kind!(handler => NoteRow::new(NoteId).on_open(handler));
        every_kind!(NoteId, handler => NoteRow::new(NoteId).on_delete(handler));
        text("Views").into_view()
    }

    fn fields(&self) -> View {
        let search = || field(&String::new());
        let players = || picker("Player", [pick_row("ahri", "Ahri", false)]);
        every_kind!(String, handler => search().on_change(handler));
        every_kind!(String, handler => search().on_submit(handler));
        every_kind!(handler => search().on_leave(handler));
        every_kind!(String, handler => tokens(["Ace"]).on_remove(handler));
        every_kind!(bool, handler => toggle(&false).on_change(handler));
        every_kind!(f64, handler => slider(&0.5, 0.0..=1.0).on_change(handler));
        every_kind!(usize, handler => tabs(["Won", "Lost"], &0).on_change(handler));
        every_kind!(Picked, handler => players().on_pick(handler));
        every_kind!(Set, handler => players().on_set(handler));
        every_kind!(String, handler => players().on_create(|_| "Create".into(), handler));
        every_kind!(Placed, handler => board([1.0, 1.0], []).on_change(handler));
        every_kind!(Picked, handler => board([1.0, 1.0], []).on_pick(handler));
        text("Fields").into_view()
    }

    /// Values that live in the app.
    fn values(&self) -> View {
        let full = || 0.0..=1.0;
        every_kind!(bool, handler => flag("open").on_change(handler));
        every_kind!(f64, handler => value("volume", 0.5, full()).on_change(handler));
        every_kind!([f64; 2], handler => {
            place("at", [0.5, 0.5], [full(), full()]).on_change(handler)
        });
        every_kind!(handler => clock("time", secs(1)).on_end(handler));
        let over = pointer("chart").steps(3);
        every_kind!(usize, handler => over.picks(handler));
        let film = || player(ClipId(1));
        every_kind!(usize, handler => film().on_reach([secs(1)], handler));
        every_kind!(Span, handler => film().on_settle(handler));
        every_kind!(Span, handler => text("Ace").on_click(film().with_time(handler)));
        text("Values").into_view()
    }

    fn hears(&self) {}

    async fn waits(&self) {}

    fn takes<Brought>(&self, _value: Brought) {}

    async fn waits_with<Brought>(&self, _value: Brought) {}

    fn takes_two<Brought>(&self, _id: u32, _value: Brought) {}

    async fn waits_with_two<Brought>(&self, _id: u32, _value: Brought) {}
}

#[test]
fn every_event_takes_every_kind_of_handler() {
    let mut app = TestApp::<Coach>::new();
    for (page, words) in [("views", "Views"), ("fields", "Fields"), ("values", "Values")] {
        assert!(app.page(page).sees(words));
    }
    // What happens in the app stands only where there is something to click, and is told so elsewhere.
    let told = app.logged().iter().map(|(_, text)| text);
    assert!(told.clone().count() > 0);
    for text in told {
        assert!(text.contains("happens in the app, on a click"), "{text}");
    }
}

/// What takes a handler stands in the reference, and all of it stands in this file.
#[test]
fn no_event_is_left_out_here() {
    /// Said in `setup`, where no component is that could have an output.
    const IN_SETUP: &str = "on_close";
    let reference = include_str!("../../../docs/addons/reference.md");
    let tried_here = include_str!("every_handler.rs");
    let takes_one = reference.lines().filter(|line| line.starts_with("| `"));
    let takes_one = takes_one.filter_map(|line| {
        let (name, inputs) = line.strip_prefix("| `")?.split_once('(')?;
        let inputs = inputs.split('|').next()?;
        inputs.contains("a handler").then(|| name.trim_start_matches('.'))
    });
    let names: Vec<_> =
        takes_one.filter(|name| *name != IN_SETUP && *name != "Output::to").collect();
    assert!(names.len() > 20, "{names:?}");
    for name in names {
        assert!(
            tried_here.contains(&format!("{name}(")),
            "`{name}` is not tried with every handler"
        );
    }
}

#[test]
fn an_output_without_a_value_hears_a_hand_and_what_another_one_brings() {
    let opened = Received::default();
    let mut note = TestApp::component(NoteRow::new(NoteId).on_open(&opened));
    note.by_hand("Note", Click);
    assert_eq!(opened.all(), [()]);
}

//! A request to a program on this PC: while it is on its way, when it is answered, when nobody
//! answers, and what a lane shows of it.

#![expect(
    clippy::unused_self,
    reason = "a place is a method, whether it looks at the add-on or not"
)]

use backspin::contract::op::Op;
use backspin::prelude::*;
use backspin::test::{TestApp, clip};
use serde::Deserialize;

#[derive(Default, Deserialize)]
struct Song {
    title: String,
}

#[derive(Default)]
struct Songs {
    says: State<String>,
}

impl Addon for Songs {
    fn setup(app: &mut Setup<Self>) {
        app.page("song", "Song", Self::page);
        app.lane("Song", Self::lane);
        app.may_reach("127.0.0.1", "to ask which song plays");
    }
}

impl Songs {
    fn page(&self) -> View {
        column((text(self.says.get()), button("Ask").on_click(Self::ask)))
    }

    async fn ask(&self) -> Result {
        self.says.set("Asking".to_owned());
        let url = String::from("http://127.0.0.1:43819/now");
        let song: Song = http::get(&url).timeout(secs(3)).await?.json()?;
        self.says.set(song.title);
        Ok(())
    }

    fn lane(&self, clip: &Clip) -> Vec<Mark> {
        vec![Mark::new("song", clip.length - secs(1)).label("Overture")]
    }
}

fn is_request(op: &Op) -> bool {
    matches!(op, Op::Http(_))
}

#[test]
fn a_page_shows_that_it_waits_and_then_the_answer() {
    let mut app = TestApp::<Songs>::new();
    app.holds_up(is_request);
    app.page("song").click("Ask");
    assert!(app.page("song").sees("Asking"));
    assert!(app.holds(is_request));
    assert_eq!(app.requests()[0].timeout, Some(secs(3)));

    app.answer_http(200, r#"{"title": "Aria"}"#);
    app.goes_on();
    assert!(app.page("song").sees("Aria"));
    assert_eq!(app.requests().len(), 1);
}

#[test]
fn what_led_to_an_error_is_there_for_the_developer() {
    let mut app = TestApp::<Songs>::new();
    app.answer_http(200, r#"{"name": "Aria"}"#);
    app.page("song").click("Ask");
    assert_eq!(app.failed(), ["The answer has another form than expected"]);
    assert!(app.details()[0].contains("missing field `title`"), "{:?}", app.details());
}

#[test]
fn a_lane_is_read_by_its_title() {
    let mut app = TestApp::<Songs>::new();
    let own = app.clip(Clip { length: secs(30), ..clip("cs2") });
    let marks = app.lane("Song", own);
    assert_eq!((marks.len(), marks[0].moment.at), (1, secs(29)));
}

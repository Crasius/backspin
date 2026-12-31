//! What is still there when the user comes back to an add-on from somewhere else in the app. The host
//! of this test lets an add-on rest at once where a user's waits a while.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use backspin::contract::link::{About, Cause, Condition, FromHost, SPEAKS, ToHost, Who};
use backspin::contract::message::ViewId;
use backspin::contract::place::Content;
use backspin::contract::view::{Kind, Node, On, Value};
use backspin::contract::{CONTRACT, decode};
use backspin::prelude::*;
use backspin::test::Bare;
use bsp_addon_stage::package_of;
use bsp_host::Host;
use bsp_ipc::{HostClient, PipeEvent};

use crate::host::host_with;
use crate::page::Scratch;

/// A page to write a note on.
#[component]
struct Note {
    words: State<String>,
}

impl Component for Note {
    fn view(&self) -> View {
        field(&self.words).hint("Your note").into_view()
    }
}

#[derive(Default)]
struct Notes;

impl Addon for Notes {
    fn setup(app: &mut Setup<Self>) {
        app.page("note", "Note", Note::new);
    }
}

/// The app in a window, at the host's pipe.
struct App {
    line: HostClient,
    heard: Receiver<FromHost>,
    _host: Host,
    _scratch: Scratch,
}

/// The same add-on twice: the user writes in one and only looks at the other.
const WRITTEN: &str = "written";
const SEEN: &str = "seen";

impl App {
    fn open() -> Self {
        let scratch = Scratch::new();
        let packages = [WRITTEN, SEEN].map(|id| package_of::<Notes>(id, id, "note"));
        let native = Arc::new(|id: &str, answers| {
            let bare = Bare::start::<Notes>(id, answers);
            Box::new(move |message| bare.handle(message)) as _
        });
        let (host, pipe) = host_with(&scratch, &packages, native);
        let (tells, heard) = channel();
        let line = HostClient::connect(&pipe, move |event| {
            if let PipeEvent::Notice(notice) = event {
                let _over = tells.send(notice);
            }
        });
        let app = Self { line: line.unwrap(), heard, _host: host, _scratch: scratch };
        app.says(&ToHost::Hello { who: Who::App, contract: CONTRACT, speaks: SPEAKS });
        for id in [WRITTEN, SEEN] {
            app.says(&ToHost::Switch { addon: id.to_owned(), is_on: true });
        }
        app
    }

    fn says(&self, message: &ToHost) {
        self.line.send(message).unwrap();
    }

    /// The first thing the host says that `wanted` takes.
    fn hears<T>(&self, wanted: impl Fn(FromHost) -> Option<T>) -> T {
        self.heard.iter().find_map(wanted).unwrap()
    }

    /// Opens the page of `addon` as the view of this number: what stands on it.
    fn shows(&self, addon: &str, number: u64) -> (u64, Node) {
        let (view, addon, contribution) = (ViewId(number), addon.to_owned(), "note".to_owned());
        self.says(&ToHost::Show { view, addon, contribution, about: About::None });
        self.answer(view)
    }

    fn answer(&self, wanted: ViewId) -> (u64, Node) {
        self.hears(|said| match said {
            FromHost::Shown { view, revision, content } if view == wanted => {
                match decode(&content.0) {
                    Ok(Content::View(node)) => Some((revision, node)),
                    _ => None,
                }
            }
            _ => None,
        })
    }

    fn types(&self, view: u64, words: &str, (revision, page): &(u64, Node)) {
        let (view, revision) = (ViewId(view), *revision);
        let (action, value) = (page.action(On::Change).unwrap(), Value::Text(words.to_owned()));
        self.says(&ToHost::Act { view, revision, action, value, cause: Cause::User });
        assert_eq!(typed(&self.answer(view)), Some(words));
    }

    fn leaves(&self, view: u64) {
        self.says(&ToHost::Hide(ViewId(view)));
    }

    /// Waits until this one rests.
    fn rests(&self, addon: &str) {
        self.hears(|said| match said {
            FromHost::Stand(all) | FromHost::Addons(all) => {
                let own = all.into_iter().find(|own| own.package.id == addon)?;
                (own.condition == Condition::Resting).then_some(())
            }
            _ => None,
        });
    }
}

/// What is in the field that is all of the page.
fn typed((_, page): &(u64, Node)) -> Option<&str> {
    if let Kind::Field { text, .. } = &page.kind { Some(text) } else { None }
}

/// Regression: an add-on rested a few seconds after its page was left, and half a note went with it.
#[test]
fn half_a_note_is_there_when_the_user_comes_back_to_the_page() {
    let app = App::open();
    let page = app.shows(WRITTEN, 1);
    app.types(1, "Hold the ra", &page);
    app.leaves(1);
    // Another one comes to rest meanwhile, twice, although the same window is open.
    for view in [2, 3] {
        app.shows(SEEN, view);
        app.leaves(view);
        app.rests(SEEN);
    }
    assert_eq!(typed(&app.shows(WRITTEN, 4)), Some("Hold the ra"));
}

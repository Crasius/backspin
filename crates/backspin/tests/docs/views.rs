//! The examples of `views.md` and `for-prism-people.md`.

use backspin::prelude::*;

type Id = u32;

#[data]
struct Match {
    id: Id,
    champion: String,
    note: Option<String>,
}

#[derive(Default)]
struct Matches {
    matches: State<Vec<Match>>,
    search: State<String>,
    only_wins: State<bool>,
}

impl Addon for Matches {
    fn setup(app: &mut Setup<Self>) {
        app.page("matches", "Matches", Self::page);
    }
}

impl Matches {
    fn page(&self) -> View {
        let own = self.matches.get();
        column((
            row((title("Matches"), spacer(), button("Reload").quiet().on_click(Self::reload))),
            own.iter().map(|own| self.line(own)).collect::<Vec<_>>(),
        ))
    }

    fn line(&self, own: &Match) -> View {
        column((title(&own.champion), own.note.as_ref().map(|note| text(note))))
    }

    fn head(&self) -> View {
        row((field(&self.search).placeholder("Search"), toggle(&self.only_wins)))
    }

    fn buttons(&self, own: &Match) -> View {
        row((
            button("Reload").on_click(Self::reload),
            button("Open").on_click(Self::open.with(own.id)),
            item(&own.champion, ()).renamed(Self::rename.with(own.id)),
        ))
    }

    async fn reload(&self) -> Result {
        app::sleep(secs(1)).await
    }

    fn open(&self, id: Id) {
        self.matches.update(|own| own.retain(|own| own.id == id));
    }

    fn rename(&self, id: Id, name: String) {
        info(format!("{id} is {name}"));
    }
}

struct Prism {
    matches: State<Vec<Match>>,
}

impl Prism {
    fn line(&self, own: &Match) -> View {
        text(&own.champion).into_view()
    }

    fn page(&self) -> View {
        let matches = self.matches.get();
        if matches.is_empty() {
            return empty(Icon::TROPHY, "No match yet", "Play one and it stands here.");
        }
        column(matches.iter().map(|own| self.line(own)).collect::<Vec<_>>())
    }
}

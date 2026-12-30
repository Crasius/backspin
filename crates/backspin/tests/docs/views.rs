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
            item(&own.champion, ()).on_rename(Self::rename.with(own.id)),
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
    async fn load(&self) -> Result {
        let new: Vec<Match> = http::get("https://api.example.com/matches").await?.json()?;
        self.matches.update(|matches| matches.extend(new));
        Ok(())
    }

    fn take_note(&self, id: Id, note: String) -> Result {
        self.matches.try_update(|matches| {
            let own = matches.iter_mut().find(|own| own.id == id).context("This match is gone")?;
            own.note = Some(note);
            Ok(())
        })
    }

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

#[data]
struct Key {
    id: String,
    name: String,
    at: [f32; 2],
    size: [f32; 2],
}

impl Key {
    fn drawing(&self) -> Drawing {
        Drawing::default()
    }
}

struct Keys {
    keys: State<Vec<Key>>,
    chosen: State<String>,
}

impl Keys {
    fn arrange(&self) -> View<Placed> {
        let parts = self
            .keys
            .get()
            .into_iter()
            .map(|key| board_part((&key.id, &key.name), key.at, key.size, key.drawing()));
        board([660.0, 264.0], parts)
            .step(11.0)
            .picked(self.chosen.get())
            .on_pick(Self::choose)
            .on_change(Self::placed)
    }

    fn choose(&self, own: Picked) {
        self.chosen.set(own.key);
    }

    fn placed(&self, own: Placed) {
        self.keys.update(|keys| {
            for key in keys.iter_mut().filter(|key| key.id == own.key) {
                (key.at, key.size) = (own.at, own.size);
            }
        });
    }
}

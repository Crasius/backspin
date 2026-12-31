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
struct League;

impl Addon for League {
    fn setup(app: &mut Setup<Self>) {
        app.page("matches", "Matches", Matches::new);
    }
}

#[component]
struct Matches {
    matches: State<Vec<Match>>,
    search: State<String>,
    only_wins: State<bool>,
}

impl Component for Matches {
    fn view(&self) -> View {
        let matches = self.matches.get();
        column((
            row((title("Matches"), spacer(), button("Reload").quiet().on_click(Self::reload))),
            matches.iter().map(|this_match| self.line(this_match)).collect::<Vec<_>>(),
        ))
    }
}

impl Matches {
    fn line(&self, this_match: &Match) -> View {
        column((title(&this_match.champion), this_match.note.as_ref().map(|note| text(note))))
    }

    fn head(&self) -> View {
        row((field(&self.search).placeholder("Search"), toggle(&self.only_wins)))
    }

    fn buttons(&self, this_match: &Match) -> View {
        row((
            button("Reload").on_click(Self::reload),
            button("Open").on_click(Self::open.with(this_match.id)),
            item(&this_match.champion, ()).on_rename(Self::rename.with(this_match.id)),
        ))
    }

    async fn reload(&self) -> Result {
        app::sleep(secs(1)).await
    }

    fn open(&self, id: Id) {
        self.matches.update(|matches| matches.retain(|this_match| this_match.id == id));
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
            let this_match =
                matches.iter_mut().find(|other| other.id == id).context("This match is gone")?;
            this_match.note = Some(note);
            Ok(())
        })
    }

    fn line(&self, this_match: &Match) -> View {
        text(&this_match.champion).into_view()
    }

    fn page(&self) -> View {
        let matches = self.matches.get();
        if matches.is_empty() {
            return empty(Icon::TROPHY, "No match yet", "Play one and it stands here.");
        }
        column(matches.iter().map(|this_match| self.line(this_match)).collect::<Vec<_>>())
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

    fn choose(&self, picked: Picked) {
        self.chosen.set(picked.key);
    }

    fn placed(&self, placed: Placed) {
        self.keys.update(|keys| {
            for key in keys.iter_mut().filter(|key| key.id == placed.key) {
                (key.at, key.size) = (placed.at, placed.size);
            }
        });
    }
}

mod a_new_field {
    use backspin::prelude::*;

    #[data]
    struct Goal {
        clips: u16,
        /// New. In what was saved without it, it is empty.
        #[serde(default)]
        note: String,
    }
}

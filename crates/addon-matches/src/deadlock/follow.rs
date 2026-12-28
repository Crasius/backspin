//! Following Deadlock while its switch is on: its log at every look, and what the service tells on
//! a thread of its own, since it may answer late.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bsp_i18n::{Kept, kept, language};

use super::shop::{self, Items};
use super::summary::{self, Heroes, Summary};
use super::{GAME, NO_MATCH, Played, accounts, art, folder, is_silent};
use crate::build::Build;
use crate::feeds::Feed;
use crate::{Desk, Mail, now};

/// What the page shows of it, and whether the service is being asked.
#[derive(Default)]
pub struct State {
    pub problem: Option<Kept>,
    is_asking: bool,
    /// The switch, for the thread that asks.
    is_on: Arc<AtomicBool>,
}

impl State {
    /// Tells a thread that still asks whether to go on.
    pub fn switch(&self, is_on: bool) {
        self.is_on.store(is_on, Ordering::Relaxed);
    }
}

/// What a thread brought.
#[derive(Default)]
pub struct Brought {
    /// The heroes by the tag of their language, where they were missing.
    heroes: Vec<(&'static str, Heroes)>,
    /// The items in the app's language, where the match had one that was not known.
    items: Option<(&'static str, Items)>,
    of_match: Option<(i64, (Summary, Feed, i64))>,
}

/// What a thread is to bring.
struct Wanted {
    of_match: Option<Played>,
    /// The heroes known already, in any language.
    heroes: Heroes,
    /// The items known already in the app's language.
    items: Items,
    /// The languages to bring them in, the app's last.
    names: Vec<&'static str>,
    /// The switch is still on.
    is_on: Arc<AtomicBool>,
    game: PathBuf,
    /// The add-on's folder for Deadlock.
    folder: PathBuf,
}

impl Wanted {
    fn bring(mut self) -> Brought {
        let mut brought = Brought::default();
        for tag in std::mem::take(&mut self.names) {
            self.ask_heroes(tag, &mut brought);
        }
        let Some(of) = self.of_match.take() else { return brought };
        if !self.is_on.load(Ordering::Relaxed) {
            return brought;
        }
        let accounts: Vec<i64> = accounts(&self.game).into_iter().map(|(_, id)| id).collect();
        let read = |text: &[u8], known: (&Heroes, &Items)| {
            let told = summary::read(text, &accounts, Some(of.ended - of.started), known);
            told.ok_or_else(|| "it does not read".to_owned())
        };
        let told = summary::ask(&summary::path(of.id)).and_then(|text| {
            let mut told = read(&text, (&self.heroes, &self.items))?;
            if !told.0.has_items {
                self.ask_items(&mut brought);
                told = read(&text, (&self.heroes, &self.items))?;
            }
            // A match kept without a name would stay so: a hero may be newer than the list.
            if shown(&told.0, &told.1).all(|id| self.heroes.contains_key(&id)) {
                return Ok(told);
            }
            let own = language().tag;
            for tag in ["en"].into_iter().chain(Some(own).filter(|tag| *tag != "en")) {
                self.ask_heroes(tag, &mut brought);
            }
            if self.heroes.is_empty() {
                return Err("no heroes".to_owned());
            }
            read(&text, (&self.heroes, &self.items))
        });
        match told {
            Ok(told) => {
                let ids: Vec<i64> = shown(&told.0, &told.1).collect();
                let heroes = self.heroes.iter().filter(|(id, _)| ids.contains(id));
                let heroes = heroes.map(|(id, hero)| (*id, hero));
                if let Err(error) = art::fetch(&self.folder, &self.game, heroes, told.0.hero) {
                    tracing::warn!("The heroes' pictures were not copied: {error}");
                }
                let had = told.1.build.iter().flat_map(Build::items);
                let had = had.filter_map(|id| Some((id, self.items.get(&id)?.as_ref()?)));
                if let Err(error) = art::fetch_items(&self.folder, &self.game, had) {
                    tracing::warn!("The items' pictures were not copied: {error}");
                }
                brought.of_match = Some((of.id, told));
            }
            Err(error) => tracing::info!("Deadlock's match {} is not told yet: {error}", of.id),
        }
        brought
    }

    fn ask_items(&mut self, brought: &mut Brought) {
        if !self.is_on.load(Ordering::Relaxed) {
            return;
        }
        let tag = language().tag;
        match shop::items(&summary::ask, tag) {
            Ok(list) => {
                self.items.clone_from(&list);
                brought.items = Some((tag, list));
            }
            Err(error) => tracing::info!("Deadlock's items were not told: {error}"),
        }
    }

    fn ask_heroes(&mut self, tag: &'static str, brought: &mut Brought) {
        if !self.is_on.load(Ordering::Relaxed) {
            return;
        }
        match summary::heroes(&summary::ask, tag) {
            Ok(list) => {
                self.heroes.clone_from(&list);
                brought.heroes.push((tag, list));
            }
            Err(error) => tracing::info!("Deadlock's heroes were not told: {error}"),
        }
    }
}

/// The user's hero and all they fought.
fn shown(of: &Summary, feed: &Feed) -> impl Iterator<Item = i64> {
    let fought = feed.fights.iter().flat_map(|of| [Some(of.victim), of.killer]).flatten();
    std::iter::once(of.hero).chain(fought)
}

#[expect(clippy::multiple_inherent_impl, reason = "one game's part of what it does by itself")]
impl Desk {
    /// Reads what Deadlock wrote since the last look, and asks for what is missing.
    pub fn follow_deadlock(&mut self) {
        self.deadlock.switch(self.prefs.deadlock);
        let had = self.deadlock.problem.take();
        if self.prefs.deadlock {
            match folder() {
                Some(game) => self.look_at_deadlock(game),
                None => self.deadlock.problem = Some(kept!("deadlock.not_found")),
            }
        }
        if had.is_some() != self.deadlock.problem.is_some() {
            self.show_page();
        }
    }

    fn look_at_deadlock(&mut self, game: PathBuf) {
        if is_silent(&game) {
            self.deadlock.problem = Some(kept!("deadlock.no_log"));
        }
        let was_playing = self.known.deadlock.is_running();
        self.keep(|known| known.deadlock.follow(&game, now()));
        self.turned(GAME.id, was_playing, self.known.deadlock.is_running());
        if self.deadlock.is_asking {
            return;
        }
        let games = &mut self.known.deadlock;
        let of_match = games.due(now()).cloned();
        let names = games.lacks_names(now());
        if of_match.is_none() && names.is_empty() {
            return;
        }
        for id in of_match.iter().map(|of| of.id).chain(names.first().map(|_| NO_MATCH)) {
            games.asked(id, now());
        }
        let heroes = games.heroes().cloned().unwrap_or_default();
        let items = games.shop();
        let folder = games.folder().to_owned();
        let is_on = Arc::clone(&self.deadlock.is_on);
        let wanted = Wanted { of_match, heroes, items, names, is_on, game, folder };
        let post = self.post.clone();
        // Fails only once the program ends.
        let bring = move || drop(post.send(Mail::Deadlock(Box::new(wanted.bring()))));
        match std::thread::Builder::new().name("deadlock".to_owned()).spawn(bring) {
            Ok(_) => self.deadlock.is_asking = true,
            Err(error) => tracing::warn!("Deadlock's match was not asked for: {error}"),
        }
    }

    pub fn on_deadlock(&mut self, brought: Brought) {
        self.deadlock.is_asking = false;
        if !self.prefs.deadlock {
            return;
        }
        let is_new = !brought.heroes.is_empty() || brought.of_match.is_some();
        for (tag, heroes) in brought.heroes {
            self.keep(|known| known.deadlock.name(tag, heroes));
        }
        if let Some((tag, items)) = brought.items {
            self.keep(|known| known.deadlock.sell(tag, items));
        }
        if let Some((id, told)) = brought.of_match {
            tracing::info!("Deadlock's match {id} is told.");
            self.keep(|known| known.deadlock.take(id, told));
            self.is_untagged = true;
        }
        if is_new {
            self.push();
        }
    }
}

#[cfg(test)]
mod tests {
    use bsp_store::AppPaths;

    use super::*;
    use crate::clips::{self, Clip, PLAY};
    use crate::jobs::Work;
    use crate::montage::Cut;
    use crate::prefs::Library;
    use crate::sessions;
    use crate::told::Known;

    /// 2026-12-26 15:45:12, four hours behind UTC, in seconds.
    const START: i64 = 1_798_314_312;

    fn clip(id: &str, saved: i64, markers: &[(&str, i64)]) -> Clip {
        let sidecar = sessions::tests::clip(GAME.id, None, START + saved, markers);
        let played = Some((START + saved) * 1000);
        // A play is made only of videos that are here.
        Clip {
            id: id.to_owned(),
            video: std::env::current_exe().unwrap(),
            played,
            session: None,
            sidecar,
        }
    }

    #[test]
    fn a_clips_kills_are_named_by_the_clock_alone() {
        let root = std::env::temp_dir().join(format!("bsp-dl-{}-clips", std::process::id()));
        drop(std::fs::remove_dir_all(&root));
        let known = Known {
            deadlock: super::super::tests::told(root.join("deadlock")),
            ..Known::open(&root)
        };
        // Each shows the thirty seconds before it was saved; the game tells the 219th and the 481st.
        let clips = [
            clip("two", 222, &[("kill", 28), ("kill", 10)]),
            clip("one", 495, &[("kill", 17), ("assist", 20)]),
            clip("after", 700, &[("kill", 5)]),
        ];
        let slots = clips::slots(&clips, &known, Library::default());
        let [one, two] = slots.as_slice() else { panic!("{} slots", slots.len()) };
        assert_eq!(one.clip, "one", "the newest first; the other is of no match");
        assert_eq!(two.line.as_ref().unwrap().text, "Talon 5/0/7, Victory 3-0");
        assert!(two.group.as_ref().unwrap().details.ends_with("9 min, 11.6k damage"));
        let feed = two.feed.as_ref().unwrap();
        let victims: Vec<_> = feed
            .kills
            .iter()
            .map(|kill| feed.people[usize::from(kill.victim)].words.as_str())
            .collect();
        // The service named no hero of the second.
        assert_eq!(victims, [""], "a kill twelve seconds off is not guessed");
        assert_eq!(one.feed.as_ref().unwrap().kills.len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Follows the installed game's log, asks the service, and says what the clips of this PC get.
    #[test]
    #[ignore = "needs Deadlock with a log, the network and BSP_SHOTS, a folder"]
    fn the_last_match_of_this_pc_is_told() {
        let root = PathBuf::from(std::env::var_os("BSP_SHOTS").unwrap());
        let mut known = Known::open(&root);
        let game = folder().unwrap();
        known.deadlock.follow(&game, now()).unwrap();
        let of_match = known.deadlock.due(now()).cloned();
        let folder = known.deadlock.folder().to_owned();
        let names = known.deadlock.lacks_names(now());
        let heroes = known.deadlock.heroes().cloned().unwrap_or_default();
        let items = known.deadlock.shop();
        println!("{of_match:?} in {}, names {names:?}", language().tag);
        let is_on = Arc::new(true.into());
        let brought = Wanted { of_match, heroes, items, names, is_on, game, folder }.bring();
        for (tag, heroes) in brought.heroes {
            known.deadlock.name(tag, heroes).unwrap();
        }
        if let Some((tag, items)) = brought.items {
            known.deadlock.sell(tag, items).unwrap();
        }
        if let Some((id, told)) = brought.of_match {
            known.deadlock.take(id, told).unwrap();
        }
        let clips = clips::scan(&AppPaths::for_user().unwrap());
        let clips: Vec<Clip> =
            clips.into_iter().filter(|of| of.sidecar.game.as_str() == GAME.id).collect();
        for slot in clips::slots(&clips, &known, Library::default()) {
            println!("{slot:#?}");
        }
        for clip in &clips {
            if let Ok(Work::Play { title, card, .. }) =
                clips::work(PLAY, &clip.id, &clips, &known, &Cut::default())
            {
                println!("{title}: {card:?}");
                std::fs::write(root.join("card.rgba"), card.pixels(1280, 720).unwrap()).unwrap();
            }
        }
    }
}

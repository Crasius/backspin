//! Every shipped add-on at once in one host, beside bad ones. The packages come from
//! `backspin pack --all` (`scripts/v2.ps1`); `BSP_PROGRAMS` names the folder their `addons2` lies
//! in, so this runs when asked for.

#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use backspin_contract::clip::ClipId;
use backspin_contract::link::{About, Cause, Condition, FromHost, ToHost, Who};
use backspin_contract::message::ViewId;
use backspin_contract::view::Value;
use backspin_contract::{Blob, encode};
use bsp_host::Seams;
use bsp_wasm::Limits;
use support::all::{All, View};
use support::module::{page, showing};
use support::{App, Place, write_package};

/// The bad ones, each with the size of what it shows and what it does at a click. Their views are
/// the first ones; the last floods the app and goes on.
const BAD: [(&str, usize, &str); 4] = [
    ("bad-trap", 1, "unreachable"),
    ("bad-hang", 1, "(loop (br 0))"),
    (
        "bad-leak",
        1,
        "(loop (br_if 0 (i32.ne (memory.grow (i32.const 64)) (i32.const -1)))) unreachable",
    ),
    ("bad-flood", 1 << 20, ""),
];
const FLOOD: u64 = 3;
/// How often one may end by itself before it waits for the user.
const ENDS: u64 = 3;

/// What the app was told so far.
struct Window<'a> {
    app: &'a App,
    /// The last revision of each view that shows something.
    shown: BTreeMap<u64, u64>,
    /// How often a bad one ended.
    ends: u64,
}

impl Window<'_> {
    fn until(&mut self, is_there: impl Fn(&Self) -> bool) {
        while !is_there(self) {
            match self.app.notices.recv().expect("the host is there") {
                FromHost::Shown { view, revision, .. } => {
                    self.shown.insert(view.0, revision);
                }
                FromHost::Resting(view) => {
                    assert!(view.0 < FLOOD, "view {} lost its add-on", view.0);
                    self.ends += 1;
                }
                _ => {}
            }
        }
    }

    fn has(&self, mut views: impl Iterator<Item = u64>) -> bool {
        views.all(|view| self.shown.contains_key(&view))
    }

    fn click(&self, view: u64) {
        let (revision, view) = (self.shown[&view], ViewId(view));
        self.app.send(ToHost::Act {
            view,
            revision,
            action: 0,
            value: Value::None,
            cause: Cause::User,
        });
    }
}

/// Waits for what `pick` takes. An add-on may say meanwhile that something failed: here none may go
/// to the internet or read files of others.
fn next<T>(app: &App, mut pick: impl FnMut(FromHost) -> Option<T>) -> T {
    loop {
        if let Some(found) = pick(app.whole(app.notices.recv().expect("the host is there"))) {
            return found;
        }
    }
}

#[test]
#[ignore = "needs the packages of scripts/v2.ps1"]
fn every_shipped_add_on_goes_on_answering_beside_bad_ones() {
    let mut place = Place::new("all");
    place.programs = std::env::var_os("BSP_PROGRAMS").expect("BSP_PROGRAMS is not set").into();
    for (id, size, act) in BAD {
        let folder = place.paths.user_packages_dir().join(id);
        write_package(&folder, id, &showing(size, act), page());
    }
    let clip: serde_json::Value = serde_json::from_str(include_str!("clip.json")).unwrap();
    let games = ["cs2", "league-of-legends", "valorant", "the-finals", "another-game"];
    for (number, game) in (1..=100_u128).zip(games.iter().cycle()) {
        let mut clip = clip.clone();
        clip["id"] = format!("{number:032x}").into();
        clip["game"] = (*game).into();
        place.clip(number, &clip.to_string(), 10);
    }
    let all = All::switched_on(&place.paths, &place.programs);
    let mut views = all.views("cs2");
    views.retain(|view| !view.addon.starts_with("bad-"));
    let read = all.games();
    assert!(!views.is_empty() && !read.is_empty());
    let limits = Limits { work: Duration::from_secs(1), memory: 64 << 20 };
    let _host = place.host(limits, Seams::default());
    let (app, recorder) = (place.app(Who::App), place.app(Who::Recorder));

    let mut window = Window { app: &app, shown: BTreeMap::new(), ends: 0 };
    for (view, (id, ..)) in (0..).zip(BAD) {
        app.show(view, id, "page", About::None);
    }
    for round in 1..=ENDS {
        window.until(|own| own.has(0..=FLOOD));
        for view in 0..FLOOD {
            window.click(view);
            // The next one is of the next start.
            window.shown.remove(&view);
        }
        for _ in 0..30 {
            window.click(FLOOD);
        }
        let first = round * 10_000;
        for (view, View { addon, contribution, about, .. }) in (first..).zip(&views) {
            app.show(view, addon, contribution, about.clone());
        }
        app.send(ToHost::ClipsChanged((1..=100).map(ClipId).collect()));
        for (ask, game) in (first..).zip(&read) {
            // `GameAsk::Series` of no name, which every game understands.
            let data = Blob(encode(&BTreeMap::from([("Series", Vec::<String>::new())])));
            recorder.send(ToHost::Heard { ask, game: game.clone(), data });
        }

        let mut asked: BTreeSet<u64> = (first..).zip(&read).map(|(ask, _)| ask).collect();
        while !asked.is_empty() {
            let (ask, result) = next(&recorder, |notice| match notice {
                FromHost::Step { answer, .. } => answer.map(|own| (own.ask, own.result)),
                _ => None,
            });
            assert!(result.is_ok(), "{ask} of {read:?}: {result:?}");
            asked.remove(&ask);
        }
        let last = first + views.len() as u64;
        window.until(|own| own.has(first..last) && own.ends == round * FLOOD);
        for view in first..last {
            app.send(ToHost::Hide(ViewId(view)));
        }
    }

    let tool = place.app(Who::Tool);
    let now = next(&tool, |notice| {
        let (FromHost::Welcome { addons, .. } | FromHost::Addons(addons)) = notice else {
            return None;
        };
        let is_paused = |id: &str| {
            let own = addons.iter().find(|own| own.package.id == id);
            own.is_some_and(|own| matches!(own.condition, Condition::Paused(_)))
        };
        let are_paused = BAD.iter().zip(0..FLOOD).all(|((id, ..), _)| is_paused(id));
        are_paused.then_some(addons)
    });
    let ended = now.iter().filter(|own| {
        let is_well = matches!(own.condition, Condition::Working | Condition::Resting);
        !is_well && !matches!(own.condition, Condition::Paused(_))
    });
    let ended: Vec<_> = ended.map(|own| (&own.package.id, &own.condition)).collect();
    assert!(ended.is_empty(), "{ended:?}");
}

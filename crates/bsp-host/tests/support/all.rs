//! Every add-on of a folder of packages at once ([`All`]), on whatever clips there are.
//!
//! Each may do what it asked for, but reaches nobody: the internet and the folders of programs on
//! this PC are taken back from it before the host starts, as the user can.

use std::path::Path;

use backspin_contract::clip::{ClipId, Span};
use backspin_contract::layer::Drawn;
use backspin_contract::link::{About, GAME_INTERFACE};
use backspin_contract::package::{Package, Permission};
use backspin_contract::place::{Does, Place as Where};
use backspin_contract::{Blob, encode};
use bsp_store::library::catalogue::Catalogue;
use bsp_store::packages::{self, Choice, Choices};
use bsp_store::{AppPaths, library};

/// A view the app could show: whose, which one, and about what.
pub struct View {
    pub addon: String,
    pub contribution: String,
    pub place: Where,
    pub about: About,
}

pub struct All {
    pub packages: Vec<Package>,
    /// Each clip with its game.
    pub clips: Vec<(ClipId, String)>,
}

impl All {
    /// Switches on every add-on there is for `paths` and `programs`.
    pub fn switched_on(paths: &AppPaths, programs: &Path) -> Self {
        let mut choices = Choices::default();
        let found = packages::find(paths, programs);
        for own in &found {
            assert_eq!(own.problem, None, "{}", own.package.id);
            let wishes = own.package.setup.permissions.iter().map(|wish| wish.permission.clone());
            let leads_out =
                |own: &Permission| matches!(own, Permission::Internet(_) | Permission::Files(_));
            let refused = wishes.filter(leads_out).collect();
            let choice = Choice { is_on: Some(true), refused, ..Choice::default() };
            choices.addons.insert(own.package.id.clone(), choice);
        }
        choices.save(paths).unwrap();
        let clips = library::scan(&Catalogue::of(paths)).entries.into_iter();
        let clips = clips.map(|own| (ClipId(own.id.as_u128()), own.sidecar.game.as_str().into()));
        Self {
            packages: found.into_iter().map(|own| own.package).collect(),
            clips: clips.collect(),
        }
    }

    /// The games whose add-ons read what the recorder hears.
    pub fn games(&self) -> Vec<String> {
        let provides = |own: &&Package| own.setup.provides.iter().any(|own| own == GAME_INTERFACE);
        let games = self.packages.iter().filter(provides).flat_map(|own| &own.setup.games);
        let id = |game: &String| {
            let game: serde_json::Value = serde_json::from_str(game).unwrap();
            game["id"].as_str().unwrap().to_owned()
        };
        games.map(id).collect()
    }

    /// Every view the app could show of them, each about a clip or a game it is for. One without a
    /// game of its own is about `game`.
    pub fn views(&self, game: &str) -> Vec<View> {
        let mut views = Vec::new();
        for own in &self.packages {
            for added in &own.setup.contributions {
                // What runs is not shown.
                if added.does == Does::Runs {
                    continue;
                }
                let game = added.game.as_deref().unwrap_or(game);
                if let Some(about) = self.about(&added.place, game) {
                    views.push(View {
                        addon: own.id.clone(),
                        contribution: added.id.clone(),
                        place: added.place.clone(),
                        about,
                    });
                }
            }
        }
        views
    }

    fn about(&self, place: &Where, game: &str) -> Option<About> {
        let mut own = self.clips.iter().filter(|(_, own)| own == game).map(|(id, _)| *id);
        Some(match place {
            Where::Wall => About::Library(game.to_owned()),
            Where::WallHead | Where::GameSettings => About::Game(game.to_owned()),
            Where::ShownHead => About::Shown("nothing".to_owned()),
            Where::Card | Where::ClipMenu | Where::GroupMenu => {
                About::Clips(own.take(40).collect())
            }
            Where::Details | Where::PlayerPanel | Where::Moments | Where::Lane => {
                About::Clip(own.next()?)
            }
            Where::Overlay => About::Frames {
                clip: own.next()?,
                from: Span(0),
                step_us: 16_667,
                count: 8,
                surface: 0,
                drawn: Blob(encode(&Drawn {
                    size: [238.0, 238.0],
                    scale: 1.0,
                    ..Drawn::default()
                })),
            },
            // What another add-on, or it itself, opens them with is theirs.
            Where::Sheet | Where::Region(_) => return None,
            _ => About::None,
        })
    }
}

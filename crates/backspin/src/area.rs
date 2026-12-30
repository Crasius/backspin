//! The areas of the app, a constant for each. An add-on stands beside one, around it or instead of
//! it:
//!
//! ```ignore
//! app.beside(area::PLAYER_CONTROLS, Self::loop_button);
//! app.wrap(area::PLAYER_CONTROLS, "Key guide", Self::keys);
//! app.replace(area::PLAYER, "Coach", Self::player);
//!
//! fn keys(&self) -> View {
//!     column((original(), small("Space plays")))
//! }
//!
//! fn player(&self, clip: &Clip) -> View {
//!     row((region(area::PLAYER_PICTURE).grow(), region(area::PLAYER_DETAILS).width(300.0)))
//! }
//! ```
//!
//! A constant knows what its area is about, and the method can take that: `&Clip` for the player. It
//! knows what the area takes too: `app.replace(area::PLAYER_PICTURE, ..)` does not compile.
//! The name as a text works wherever a constant does: `"backspin/player"`, and
//! `"league-of-legends/match"` for a region another add-on opened ([`crate::region`]).

use std::borrow::Cow;
use std::marker::PhantomData;

use backspin_contract::area::{ALL, AppArea, Gives};
use backspin_contract::clip::Clip;
use backspin_contract::place::{Stands, Subject};

use crate::setup::OnWall;

/// The name of an area of the app that is about an `S`, and whether something can stand `BESIDE` it
/// and `INSTEAD` of it. Every one can be wrapped.
pub struct AreaOf<S: ?Sized, const BESIDE: bool = true, const INSTEAD: bool = true> {
    name: &'static str,
    about: PhantomData<fn(&S)>,
}

impl<S: ?Sized, const BESIDE: bool, const INSTEAD: bool> Clone for AreaOf<S, BESIDE, INSTEAD> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S: ?Sized, const BESIDE: bool, const INSTEAD: bool> Copy for AreaOf<S, BESIDE, INSTEAD> {}

impl<S: Given + ?Sized, const BESIDE: bool, const INSTEAD: bool> AreaOf<S, BESIDE, INSTEAD> {
    /// One of the catalogue; any other name does not compile, nor one that is there otherwise.
    const fn named(name: &'static str) -> Self {
        assert!(Self::is_in(ALL, name), "Backspin has no such area, or it is another one");
        Self { name, about: PhantomData }
    }

    const fn is_in(all: &[AppArea], name: &str) -> bool {
        match all {
            [first, ..] if is_same(first.name.as_bytes(), name.as_bytes()) => {
                first.gives as u8 == S::GIVES as u8
                    && first.takes(Stands::Beside) == BESIDE
                    && first.takes(Stands::Instead) == INSTEAD
            }
            [_, rest @ ..] => Self::is_in(rest, name),
            [] => false,
        }
    }
}

const fn is_same(one: &[u8], other: &[u8]) -> bool {
    match (one, other) {
        ([a, one @ ..], [b, other @ ..]) => *a == *b && is_same(one, other),
        ([], []) => true,
        _ => false,
    }
}

/// What an area can be about, and so what a method in it can take.
pub trait Given: ToOwned {
    #[doc(hidden)]
    const GIVES: Gives;
    #[doc(hidden)]
    fn given(about: &Subject) -> Option<Cow<'_, Self>>;
}

impl Given for () {
    const GIVES: Gives = Gives::Nothing;
    fn given(_: &Subject) -> Option<Cow<'_, Self>> {
        Some(Cow::Owned(()))
    }
}

impl Given for str {
    const GIVES: Gives = Gives::Game;
    fn given(about: &Subject) -> Option<Cow<'_, Self>> {
        match about {
            Subject::Game(game) => Some(Cow::Borrowed(game)),
            _ => None,
        }
    }
}

impl Given for Clip {
    const GIVES: Gives = Gives::Clip;
    fn given(about: &Subject) -> Option<Cow<'_, Self>> {
        match about {
            Subject::Clip(clip) => Some(Cow::Borrowed(clip)),
            _ => None,
        }
    }
}

impl Given for [Clip] {
    const GIVES: Gives = Gives::Clips;
    fn given(about: &Subject) -> Option<Cow<'_, Self>> {
        match about {
            Subject::Clips(clips) => Some(Cow::Borrowed(clips)),
            _ => None,
        }
    }
}

impl Given for OnWall {
    const GIVES: Gives = Gives::Wall;
    fn given(about: &Subject) -> Option<Cow<'_, Self>> {
        match about {
            Subject::Wall(wall) => Some(Cow::Owned(Self::new(wall.clone()))),
            _ => None,
        }
    }
}

/// What a name says of a region that only its owner knows: a text.
#[doc(hidden)]
pub struct AnyArea;

/// What names an area: a constant of [`area`](crate::area), or a text.
#[diagnostic::on_unimplemented(
    message = "this is not the name of an area",
    note = "write a constant like `area::PLAYER`, or a text like `\"league-of-legends/match\"`"
)]
pub trait AreaName {
    /// What it is about.
    #[doc(hidden)]
    type About: ?Sized;
    #[doc(hidden)]
    fn name(&self) -> &str;
}

/// An area something can stand beside.
#[diagnostic::on_unimplemented(
    message = "nothing stands beside this area",
    note = "wrap it, and put yours beside its `original()`: `app.wrap(area, \"Title\", Self::view)`"
)]
pub trait TakesBeside: AreaName {}

/// An area something can stand instead of.
#[diagnostic::on_unimplemented(
    message = "this area cannot be replaced",
    note = "wrap it, or replace the area it lies in and put this one into yours: \
            `region(area::PLAYER_PICTURE)`"
)]
pub trait TakesInstead: AreaName {}

impl<S: ?Sized, const INSTEAD: bool> TakesBeside for AreaOf<S, true, INSTEAD> {}
impl<S: ?Sized, const BESIDE: bool> TakesInstead for AreaOf<S, BESIDE, true> {}
impl TakesBeside for &str {}
impl TakesInstead for &str {}
impl TakesBeside for String {}
impl TakesInstead for String {}
impl TakesBeside for &String {}
impl TakesInstead for &String {}

impl<S: ?Sized, const BESIDE: bool, const INSTEAD: bool> AreaName for AreaOf<S, BESIDE, INSTEAD> {
    type About = S;
    fn name(&self) -> &str {
        self.name
    }
}

impl AreaName for &str {
    type About = AnyArea;
    fn name(&self) -> &str {
        self
    }
}

impl AreaName for String {
    type About = AnyArea;
    fn name(&self) -> &str {
        self
    }
}

impl AreaName for &String {
    type About = AnyArea;
    fn name(&self) -> &str {
        self
    }
}

/// All of the player over the library: the picture, the timeline, the controls and the details.
pub const PLAYER: AreaOf<Clip, false> = AreaOf::named("backspin/player");
/// The picture of the player. It is wrapped, never replaced.
pub const PLAYER_PICTURE: AreaOf<Clip, false, false> = AreaOf::named("backspin/player/picture");
/// The strip of frames with the moments on it, the times above and the lanes below.
pub const PLAYER_TIMELINE: AreaOf<Clip> = AreaOf::named("backspin/player/timeline");
/// Play, the steps, the sound, the speed and full screen, in one row.
pub const PLAYER_CONTROLS: AreaOf<Clip> = AreaOf::named("backspin/player/controls");
/// The column beside the picture: the clip's name, its facts, its moments and its sound.
pub const PLAYER_DETAILS: AreaOf<Clip> = AreaOf::named("backspin/player/details");
/// The buttons below the details: delete, export, copy, show in the folder.
pub const PLAYER_ACTIONS: AreaOf<Clip, true, false> = AreaOf::named("backspin/player/actions");

/// All of the page that trims a clip, below its head: the way back stays where it is.
pub const TRIM: AreaOf<Clip, false> = AreaOf::named("backspin/trim");
/// The picture of the Trim page. It is wrapped, never replaced.
pub const TRIM_PICTURE: AreaOf<Clip, false, false> = AreaOf::named("backspin/trim/picture");
/// The line with the handles.
pub const TRIM_TIMELINE: AreaOf<Clip> = AreaOf::named("backspin/trim/timeline");
/// Play, the steps, the two ends and the saves, in one row, or in more where it is narrow.
pub const TRIM_CONTROLS: AreaOf<Clip> = AreaOf::named("backspin/trim/controls");
/// The column beside the picture: the ends, the length, the sound tracks and the new size.
pub const TRIM_DETAILS: AreaOf<Clip> = AreaOf::named("backspin/trim/details");

/// The row at the foot of a clip in full screen. It comes with the pointer and goes while the clip
/// plays, and everything there is dark, in the light theme too.
pub const FULL_SCREEN_CONTROLS: AreaOf<Clip, true, false> =
    AreaOf::named("backspin/full-screen/controls");
/// The row at the top of a clip in full screen, which comes and goes with the one at the foot.
pub const FULL_SCREEN_TITLE: AreaOf<Clip, true, false> =
    AreaOf::named("backspin/full-screen/title");
/// What stands there when a clip in full screen is over. Where yours replaces it, the next clip does
/// not open by itself.
pub const FULL_SCREEN_END: AreaOf<Clip> = AreaOf::named("backspin/full-screen/end");

/// All of the library: the list on the left, the clips, the details.
pub const LIBRARY: AreaOf<OnWall, false> = AreaOf::named("backspin/library");
/// The wall of clips.
pub const LIBRARY_CLIPS: AreaOf<OnWall> = AreaOf::named("backspin/library/clips");
/// The list on the left.
pub const LIBRARY_RAIL: AreaOf<OnWall> = AreaOf::named("backspin/library/rail");
/// The details of the clip that is picked.
pub const LIBRARY_DETAILS: AreaOf<Clip> = AreaOf::named("backspin/library/details");
/// What stands there while there is no clip.
pub const LIBRARY_EMPTY: AreaOf<()> = AreaOf::named("backspin/library/empty");
/// The row above the wall.
pub const LIBRARY_FILTERS: AreaOf<OnWall, true, false> = AreaOf::named("backspin/library/filters");
/// The bar that shows while clips are selected.
pub const LIBRARY_SELECTION: AreaOf<[Clip], true, false> =
    AreaOf::named("backspin/library/selection");

/// The quick settings.
pub const QUICK: AreaOf<(), false> = AreaOf::named("backspin/quick");
/// The settings page Recording.
pub const SETTINGS_RECORDING: AreaOf<()> = AreaOf::named("backspin/settings/recording");
/// The settings page Audio.
pub const SETTINGS_AUDIO: AreaOf<()> = AreaOf::named("backspin/settings/audio");
/// The settings page Keys.
pub const SETTINGS_KEYS: AreaOf<()> = AreaOf::named("backspin/settings/keys");
/// The settings page of a game, about the game's id.
pub const SETTINGS_GAMES: AreaOf<str> = AreaOf::named("backspin/settings/games");
/// The settings page Storage.
pub const SETTINGS_STORAGE: AreaOf<()> = AreaOf::named("backspin/settings/storage");
/// The settings page Export.
pub const SETTINGS_EXPORT: AreaOf<()> = AreaOf::named("backspin/settings/export");
/// The settings page General.
pub const SETTINGS_GENERAL: AreaOf<()> = AreaOf::named("backspin/settings/general");
/// The settings page About.
pub const SETTINGS_ABOUT: AreaOf<()> = AreaOf::named("backspin/settings/about");

/// What Backspin says after a clip was saved.
pub const SAVED: AreaOf<Clip, true, false> = AreaOf::named("backspin/saved");

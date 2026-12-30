//! What can follow the line that adds something.

use std::rc::Rc;

use backspin_contract::layer::Layer;
use backspin_contract::op::Track;
use backspin_contract::place::{COUNT, Contribution, Does, SelectionButton};
use backspin_contract::view::Icon;

use super::Added;
use crate::action::{Action, Handler, erase};
use crate::group::Group;

/// What was just added, to say more about it.
pub struct More<'a>(
    pub(super) &'a mut Contribution,
    pub(super) &'a mut bool,
    pub(super) &'a mut Option<Handler>,
);

#[expect(clippy::return_self_not_must_use, reason = "each says its word on the entry itself")]
impl<'a> More<'a> {
    pub(super) fn of<T>(added: &'a mut Vec<Added<T>>, new: Added<T>) -> Self {
        let at = added.len();
        added.push(new);
        #[expect(clippy::indexing_slicing, reason = "the entry pushed a line above")]
        let new = &mut added[at];
        Self(&mut new.contribution, &mut new.has_own_id, &mut new.closes)
    }

    /// One of the app's icons. The menus of clips and groups show words alone.
    pub fn icon(self, icon: Icon) -> Self {
        self.0.icon = Some(icon);
        self
    }

    /// What the user calls it, for what stands beside an area: `app.beside(..).title("Build tips")`.
    /// The app says it where the view itself is not to be seen, as in "More" and on a tab. Without
    /// one it says the add-on's name.
    pub fn title(self, title: &str) -> Self {
        title.clone_into(&mut self.0.title);
        self
    }

    /// Its words on a selection of several, from their number:
    /// `.for_many(|count| t!("tag_many", count))`. An entry with [`More::alone`] says them only
    /// where it stands alone.
    pub fn for_many(self, words: impl Fn(u32) -> String) -> Self {
        self.0.title_of_many = of_many(&words);
        self
    }

    /// A button too in the bar that shows while clips are selected, with the icon of
    /// [`More::icon`]. The key then also works on the selection. `name` is what a screen reader
    /// says, from the number of clips.
    pub fn on_selection(self, label: &str, hint: &str, name: impl Fn(u32) -> String) -> Self {
        self.0.on_selection = Some(SelectionButton {
            label: label.to_owned(),
            hint: hint.to_owned(),
            name_of_one: name(1),
            name_of_many: of_many(&name),
        });
        self
    }

    /// It changes the clips, so it rests while another change of them is being saved.
    pub fn changes_clip(self) -> Self {
        self.0.changes_clip = true;
        self
    }

    /// Entries about one clip alone: in the menu of a selection they are asked for with the clip
    /// the menu was opened on.
    pub fn one_clip(self) -> Self {
        self.0.one_clip = true;
        self
    }

    /// Only for this game: its clips, its page in the settings.
    pub fn game(self, game: &str) -> Self {
        self.0.game = Some(game.to_owned());
        self
    }

    /// Its key, `Ctrl+Shift+M`. The user can change it.
    pub fn key(self, key: &str) -> Self {
        self.0.key = Some(key.to_owned());
        self
    }

    /// What it does, by a name that stays. Entries of the add-on with the same one are one thing
    /// to the user and share one key, which one of them says; the key the user chose stays with the
    /// name. Without it that name is the entry's id.
    pub fn action(self, name: &str) -> Self {
        self.0.action = Some(name.to_owned());
        self
    }

    /// What it belongs to, so it stands with what is alike, of the app and of other add-ons:
    /// `.group(group::UPLOADS)`. [`mod@crate::group`] says which there are and how they look. An
    /// entry of a clip's menu without one stands last before Delete.
    pub fn group(self, group: Group) -> Self {
        self.0.group = Some(group.into());
        self
    }

    /// Its words while no other add-on is in its group, where no word of the group stands over it:
    /// "NAS" under Uploads, `.alone("Upload to the NAS")` in the menu itself. Without them the
    /// group stands with this entry alone. Whether an add-on is alone does not change from clip to
    /// clip: every one that is on and in the group counts.
    pub fn alone(self, words: impl Into<String>) -> Self {
        self.0.alone = words.into();
        self
    }

    /// What happens when the user left the place, as when they close the player: what is to start
    /// anew when they come back is put away here. What only the view itself knows
    /// ([`local`](crate::view::local)) goes without a word.
    #[track_caller]
    pub fn on_close<T: 'static, M: 'static>(self, action: impl Action<T, (), M>) -> Self {
        *self.2 = Some(erase(action));
        self
    }

    /// Before others when lower; zero says nothing.
    pub fn order(self, order: i32) -> Self {
        self.0.order = order;
        self
    }

    /// What the app's editor knows of a layer: where it stands until the user moves it, the values
    /// of its look and its pieces ([`layer`](backspin_contract::layer)).
    pub fn layer(self, layer: Layer) -> Self {
        self.0.layer = Some(Box::new(layer));
        self
    }

    /// Only for clips whose video lies on this PC.
    pub fn needs_video(self) -> Self {
        self.0.needs_video = true;
        self
    }

    /// Only for clips with this track of sound: `.needs_track(Track::Microphone)`.
    pub fn needs_track(self, track: Track) -> Self {
        self.0.needs_track = Some(track);
        self
    }

    /// A layer that draws from the clip's recorded mouse and keys: only for clips that have them.
    pub fn needs_input(self) -> Self {
        self.0.needs_input = true;
        self
    }

    /// A wall tool that works with [`OnWall::filter`]: it stands in the filter, above Clear all,
    /// and rests while nothing narrows the wall or the add-on's own list beside it has no menu,
    /// so takes no new line.
    pub fn needs_filter(self) -> Self {
        self.0.needs_filter = true;
        self
    }

    /// The name the app keeps the user's choices about it under. Without one it is made from the
    /// place, the method and the game if it has one, `clip-menu-send`; give it one before you rename the method, or when
    /// the handler is a closure.
    pub fn id(self, id: &str) -> Self {
        id.clone_into(&mut self.0.id);
        *self.1 = true;
        self
    }
}

/// `words` for several clips, with [`COUNT`] where their number stands. Every language of the app
/// has one form for them all, so any number shows it.
fn of_many(words: &impl Fn(u32) -> String) -> String {
    const ANY: u32 = 90_909;
    words(ANY).replace(&ANY.to_string(), COUNT)
}

/// A page that was just added, to say more about it.
pub struct AddedPage<'a, T>(pub(super) &'a mut Added<T>);

#[expect(clippy::return_self_not_must_use, reason = "each says its word on the page itself")]
impl<T> AddedPage<'_, T> {
    /// One of the app's icons.
    pub fn icon(self, icon: Icon) -> Self {
        self.0.contribution.icon = Some(icon);
        self
    }

    /// Which pages are one entry in the navigation, with a tab for each, also of several add-ons:
    /// `.group(group::MATCHES)`.
    pub fn group(self, group: Group) -> Self {
        self.0.contribution.group = Some(group.into());
        self
    }

    /// Its words in the navigation while no other page is in its group; its title without them.
    pub fn alone(self, words: impl Into<String>) -> Self {
        self.0.contribution.alone = words.into();
        self
    }

    /// Opens it from every page: `Ctrl+Shift+A`. The user can change it.
    pub fn key(self, key: &str) -> Self {
        self.0.contribution.key = Some(key.to_owned());
        self
    }

    /// Before others when lower; zero says nothing.
    pub fn order(self, order: i32) -> Self {
        self.0.contribution.order = order;
        self
    }

    /// Only in the navigation while this is so, for a page that has nothing to show at first. It
    /// is asked again when something it read changes: a value of the add-on, clips, settings.
    ///
    /// ```ignore
    /// app.page("matches", "Matches", Self::page).when(Self::has_matches);
    /// ```
    pub fn when(self, stands: impl Fn(&T) -> bool + 'static) -> Self {
        self.0.contribution.does = Does::Asks;
        self.0.stands = Some(Rc::new(stands));
        self
    }
}

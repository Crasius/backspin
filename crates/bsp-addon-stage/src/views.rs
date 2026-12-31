//! What the app has open of the add-ons, and what is shown again when clips change.

use backspin_contract::clip::ClipId;
use backspin_contract::link::{About, FromHost, ShownWall};
use backspin_contract::message::{Changed, ToAddon, ViewId};
use backspin_contract::place::{Content, Subject};
use backspin_contract::{Blob, encode};

use super::Stage;

/// A view the app has open.
pub(super) struct Open {
    pub addon: String,
    pub contribution: String,
    pub about: About,
    /// What it was shown with last.
    pub subject: Option<Subject>,
}

#[expect(clippy::multiple_inherent_impl, reason = "the stage's part for what is open")]
impl Stage {
    pub(super) fn show(&self, view: ViewId, addon: String, contribution: String, about: About) {
        let subject = self.0.clips.borrow().subject(&addon, about.clone());
        let id = addon.clone();
        let own =
            Open { addon, contribution: contribution.clone(), about, subject: subject.clone() };
        self.0.views.borrow_mut().insert(view, own);
        if let Some(subject) = subject {
            self.tell(&id, ToAddon::Show { view, contribution, subject });
            return;
        }
        // Its clip is gone.
        let content = Blob(encode(&Content::Nothing));
        self.say(FromHost::Shown { view, revision: 0, content });
    }

    /// Every view about clips that are another now is shown again with the clips as they are now, and everybody hears
    /// of it.
    pub(super) fn clips_changed(&self, clips: &[ClipId]) {
        let views: Vec<_> = {
            let views = self.0.views.borrow();
            let own = views.iter().map(|(view, open)| {
                (*view, open.addon.clone(), open.contribution.clone(), open.about.clone())
            });
            own.collect()
        };
        self.everybody_hears(&ToAddon::Changed(Changed::Clips(clips.to_vec())));
        for (view, addon, contribution, about) in views {
            // The input drawn on a frame is no part of what is said of the clip.
            if matches!(about, About::Frames { clip, .. } if clips.contains(&clip))
                && let Some(open) = self.0.views.borrow_mut().get_mut(&view)
            {
                open.subject = None;
            }
            let subject = self.0.clips.borrow().subject(&addon, about.clone());
            let is_as_before = self
                .0
                .views
                .borrow()
                .get(&view)
                .is_some_and(|open| open.subject.is_some() && open.subject == subject);
            if !is_as_before {
                self.show(view, addon, contribution, about);
            }
        }
    }

    pub(super) fn wall_shows(&self, shown: ShownWall) {
        self.0.clips.borrow_mut().wall_shows(shown);
        let views = self.0.views.borrow();
        let own = views.iter().filter(|(_, open)| open.about == About::Wall);
        let own: Vec<_> = own
            .map(|(view, open)| (*view, open.addon.clone(), open.contribution.clone()))
            .collect();
        drop(views);
        for (view, addon, contribution) in own {
            self.show(view, addon, contribution, About::Wall);
        }
    }

    pub(super) fn everybody_hears(&self, message: &ToAddon) {
        let addons = self.0.addons.borrow();
        let ids: Vec<_> = addons.iter().map(|own| own.state.borrow().package.id.clone()).collect();
        drop(addons);
        for id in ids {
            self.tell(&id, message.clone());
        }
    }
}

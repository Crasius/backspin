//! A link while it is made: the app makes and uploads the files it plays, then the service makes the
//! link. The clip's card names the step, and its menu stops it.
//!
//! **"Stop making the link"** ends the work at once while the app makes the files. Once the service
//! is asked for the link its answer is waited for, and the link it made ends
//! ([`Cloud::end_unwanted_link`]): nobody is told that there is no link before that is so.

use backspin::prelude::*;
use backspin::storage::{self, Making, MakingStep, Published, Quality};

use crate::Cloud;
use crate::links::{Sharer, copy_url, list};

/// A link the user asked for: what it is to play.
#[derive(Clone, Copy)]
pub struct NewLink {
    pub clip: ClipId,
    pub quality: Quality,
}

/// A link that is being made.
#[derive(Clone)]
pub struct LinkInMaking {
    clip: ClipId,
    task: Task,
    step: Step,
    /// The user wants no link any more, and the service is being asked for it.
    pub is_stopped: bool,
}

impl LinkInMaking {
    /// The step on the clip's card. While the clip's own upload waits for its turn the app says
    /// why, and this says nothing.
    pub fn badge(&self) -> Option<Badge> {
        let is_held = matches!(self.step, Step::Files(Making { does: MakingStep::Held, .. }));
        (!is_held).then(|| step_badge(self.step))
    }
}

/// What the making of a link is at.
#[derive(Clone, Copy)]
enum Step {
    Begun,
    /// The app makes and uploads its files.
    Files(Making),
    /// The service makes it: the last step of so many.
    Link {
        steps: u8,
    },
}

impl Cloud {
    pub(crate) fn share(&self, new_link: NewLink) {
        let clip = new_link.clip;
        if self.link_in_making(clip).is_some() {
            app::note(t!("link.being_made"));
            return;
        }
        let task = spawn(self.clone().make_link(new_link));
        let in_making = LinkInMaking { clip, task, step: Step::Begun, is_stopped: false };
        self.links_in_making.update(|links| links.push(in_making));
    }

    pub(crate) fn stop_making(&self, clip: ClipId) {
        match self.link_in_making(clip) {
            // `make_link` hears of it and says what came of it (module doc).
            Some(LinkInMaking { step: Step::Link { .. }, .. }) => {
                self.change_link_in_making(clip, |in_making| in_making.is_stopped = true);
            }
            Some(in_making) => {
                in_making.task.stop();
                app::note(t!("making.stopped"));
            }
            None => {}
        }
    }

    pub(crate) fn link_in_making(&self, clip: ClipId) -> Option<LinkInMaking> {
        self.links_in_making.read(|links| links.iter().find(|link| link.clip == clip).cloned())
    }

    fn change_link_in_making(&self, clip: ClipId, change: impl FnOnce(&mut LinkInMaking)) {
        self.links_in_making.update(|links| {
            if let Some(in_making) = links.iter_mut().find(|link| link.clip == clip) {
                change(in_making);
            }
        });
    }

    fn is_stopped(&self, clip: ClipId) -> bool {
        self.link_in_making(clip).is_some_and(|in_making| in_making.is_stopped)
    }

    async fn make_link(self, new_link: NewLink) -> Result {
        let clip = new_link.clip;
        let _in_making = InMakingUntilDropped { links: self.links_in_making.clone(), clip };
        let Some(Sharer { account, can_share }) = self.sharer() else {
            return Err(Error::new(t!("link.signed_out")));
        };
        if !can_share {
            return Err(Error::new(t!("link.not_allowed")));
        }

        let published = self.publish_files(new_link).await?;
        let url = self.link_to(&account, clip, published.clone()).await;
        let result = if self.is_stopped(clip) {
            self.end_unwanted_link(&account, &published.video).await
        } else {
            url.map(|url| copy_url(t!("link.shared"), url))
        };
        if self.links.read(|links| links.playing(&account, &published.video).is_none()) {
            storage::discard(&published);
        }
        // What was made for the link takes space.
        self.read_account();
        result
    }

    /// Has the app make and upload the files the link is to play.
    async fn publish_files(&self, NewLink { clip, quality }: NewLink) -> Result<Published> {
        let cloud = self.clone();
        let show_step = move |making| {
            cloud.change_link_in_making(clip, |in_making| in_making.step = Step::Files(making));
        };
        let published = storage::publish(clip, quality).progress(show_step).await?;
        self.change_link_in_making(clip, |in_making| {
            let steps = if let Step::Files(making) = in_making.step { making.of } else { 1 };
            in_making.step = Step::Link { steps };
        });
        // The service has two words: the clip as recorded, and a copy that plays everywhere.
        let is_encoded = published.is_encoded || quality != Quality::Original;
        Ok(Published { is_encoded, ..published })
    }

    /// The user stopped a link the service may have made: once this is `Ok` there is none.
    async fn end_unwanted_link(&self, account: &str, video: &str) -> Result {
        let link = || self.links.read(|links| links.playing(account, video).cloned());
        if link().is_none() {
            // Whether it was made before its answer was lost only the service knows.
            let listed = list(&self.links, account).await;
            listed.map_err(|error| Error::new(t!("link.unsure", error = error.to_string())))?;
        }
        if let Some(link) = link() {
            self.end(&link).await?;
        }
        app::note(t!("making.stopped"));
        Ok(())
    }

    /// The link that plays `published` for the clip, which takes the place of the one it has; its
    /// address.
    async fn link_to(&self, account: &str, clip: ClipId, published: Published) -> Result<String> {
        // One the edit left behind (module doc).
        let old_link = self.link_of(account, clip).filter(|link| link.video != published.video);
        if let Some(old_link) = old_link {
            self.end(&old_link).await?;
        }
        if self.is_stopped(clip) {
            return Err(Error::new(t!("making.stopped")));
        }
        self.publish(account, clip, published).await.map_err(|error| {
            if error.is(FaultKind::NotAllowed) {
                // The plan is another one than this PC knows.
                self.read_account();
                return Error::new(t!("link.not_allowed_none"));
            }
            Error::new(t!("link.not_made", error = error.to_string()))
        })
    }
}

/// The link to `clip` counts as one in making until this goes, however that ends.
struct InMakingUntilDropped {
    links: State<Vec<LinkInMaking>>,
    clip: ClipId,
}

impl Drop for InMakingUntilDropped {
    fn drop(&mut self) {
        self.links.update(|links| links.retain(|link| link.clip != self.clip));
    }
}

/// The step on the clip's card: "Re-encoding 42 %", and in whole words where there is room.
fn step_badge(step: Step) -> Badge {
    match step {
        Step::Begun => badge(Icon::LINK_SIMPLE)
            .text(t!("making.begun"))
            .long_text(t!("making.begun_long"))
            .hint(t!("making.begun_long"))
            .progress(0.0)
            .step(1, 1),
        Step::Link { steps } | Step::Files(Making { does: MakingStep::Linking, of: steps, .. }) => {
            let long_text = t!("making.link_long", at = steps, of = steps);
            badge(Icon::LINK_SIMPLE)
                .text(t!("making.link"))
                .long_text(&long_text)
                .hint(long_text)
                .progress(0.0)
                .step(steps, steps)
        }
        Step::Files(making) => files_badge(making),
    }
}

fn files_badge(making: Making) -> Badge {
    let Making { does, at, of, part } = making;
    let (icon, text, long_text) = match does {
        MakingStep::Downloading => {
            (Icon::ARROW_DOWN, t!("making.download"), t!("making.download_long", at, of))
        }
        MakingStep::Encoding => {
            (Icon::FILM_STRIP, t!("making.encode"), t!("making.encode_long", at, of))
        }
        MakingStep::Uploading => {
            (Icon::ARROW_UP, t!("making.upload"), t!("making.upload_long", at, of))
        }
        // Those that are no step of their own are drawn before this.
        MakingStep::Preparing | MakingStep::Held | MakingStep::Linking | MakingStep::Newer => {
            (Icon::FILM_STRIP, t!("making.prepare"), t!("making.prepare_long", at, of))
        }
    };
    // Never 100 before the end.
    let percent = (part.clamp(0.0, 1.0) * 100.0).floor();
    let long_text = format!("{long_text}: {percent} %");
    badge(icon)
        .text(format!("{text} {percent} %"))
        .long_text(&long_text)
        .hint(long_text)
        .progress(part)
        .step(at, of)
}

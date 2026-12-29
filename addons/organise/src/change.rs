//! Changes of clips, all of them as one, and what the user reads when a clip does not take its own:
//! a line for each that says why, with the clip's folder and a button to try it again.

use std::rc::Rc;

use backspin::clips::ClipOp;
use backspin::prelude::*;

/// What of a clip could not be changed.
#[derive(Clone, Copy)]
pub enum What {
    Tags,
    Collections,
}

impl What {
    fn failed(self, title: Option<&str>, reason: &str) -> String {
        let (named, title) = (title.is_some(), title.unwrap_or_default());
        match self {
            Self::Tags => t!("fail.tags", named, title, reason),
            Self::Collections => t!("fail.collections", named, title, reason),
        }
    }
}

/// Changes `ids` by what `of` makes of them, which is asked again when the user tries it again.
pub fn clips(ids: Vec<ClipId>, what: What, of: impl Fn(&[ClipId]) -> ClipOp + 'static) {
    spawn(async move {
        let Err(error) = clips::change(of(&ids)).await else { return Ok(()) };
        let of = Rc::new(of);
        if let [id] = ids[..] {
            return one(id, what, of, Some(error)).await;
        }
        // Each says its own reason; one that has its change keeps it.
        for id in ids {
            spawn(one(id, what, Rc::clone(&of), None));
        }
        Ok(())
    });
}

async fn one(
    id: ClipId,
    what: What,
    of: Rc<impl Fn(&[ClipId]) -> ClipOp>,
    mut failed: Option<Error>,
) -> Result {
    loop {
        let error = match failed.take() {
            Some(error) => error,
            None => match clips::change(of(&[id])).await {
                Ok(()) => return Ok(()),
                Err(error) => error,
            },
        };
        let can_retry = !error.is(FaultKind::Missing) && !error.is(FaultKind::Busy);
        let clip = clips::get(id);
        let words = what.failed(clip.as_ref().map(|clip| clip.title.as_str()), error.text());
        if !app::tell_failed(words, Some(Target::Folder(id)), can_retry).await {
            return Ok(());
        }
    }
}

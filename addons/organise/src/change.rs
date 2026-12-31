//! Changes of clips, all of them as one, and what the user reads when a clip does not take its own:
//! a line for each that says why, with the clip's folder and a button to try it again.

use std::rc::Rc;

use backspin::clips::ClipOp;
use backspin::prelude::*;

/// What of a clip is changed.
#[derive(Clone, Copy)]
pub enum ClipPart {
    Tags,
    Collections,
}

impl ClipPart {
    fn failure_text(self, title: Option<&str>, reason: &str) -> String {
        let named = title.is_some();
        let title = title.unwrap_or_default();
        match self {
            Self::Tags => t!("fail.tags", named, title, reason),
            Self::Collections => t!("fail.collections", named, title, reason),
        }
    }
}

/// Changes the clips by what `make_change` says for them, which is asked again when the user tries
/// it again.
pub fn change_clips(
    clip_ids: Vec<ClipId>,
    part: ClipPart,
    make_change: impl Fn(&[ClipId]) -> ClipOp + 'static,
) {
    spawn(async move {
        let Err(error) = clips::change(make_change(&clip_ids)).await else { return Ok(()) };
        let make_change = Rc::new(make_change);
        if let [clip_id] = clip_ids[..] {
            return retry_while_wanted(clip_id, part, make_change, error).await;
        }
        // Each says its own reason; one that has its change keeps it.
        for clip_id in clip_ids {
            spawn(change_clip(clip_id, part, Rc::clone(&make_change)));
        }
        Ok(())
    });
}

async fn change_clip(
    clip_id: ClipId,
    part: ClipPart,
    make_change: Rc<impl Fn(&[ClipId]) -> ClipOp>,
) -> Result {
    match clips::change(make_change(&[clip_id])).await {
        Ok(()) => Ok(()),
        Err(error) => retry_while_wanted(clip_id, part, make_change, error).await,
    }
}

/// Says why the clip did not take its change, and tries again for as long as the user asks for it.
async fn retry_while_wanted(
    clip_id: ClipId,
    part: ClipPart,
    make_change: Rc<impl Fn(&[ClipId]) -> ClipOp>,
    mut error: Error,
) -> Result {
    loop {
        let can_retry = !error.is(FaultKind::Missing) && !error.is(FaultKind::Busy);
        let clip = clips::get(clip_id);
        let title = clip.as_ref().map(|clip| clip.title.as_str());
        let text = part.failure_text(title, error.text());
        if !app::tell_failed(text, Some(Target::Folder(clip_id)), can_retry).await {
            return Ok(());
        }
        match clips::change(make_change(&[clip_id])).await {
            Ok(()) => return Ok(()),
            Err(next_error) => error = next_error,
        }
    }
}

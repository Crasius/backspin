//! The actions `Invoke` runs on an add-on that keeps copies in one place, checked before they run
//! ([`asked`]).
//!
//! [`UPLOAD_NOW`] on a clip sends it next, whatever its age; [`UPLOAD_EDITED`] is the same for a
//! video the app finished writing (its trim of a clip only on its copy); [`STOP_UPLOAD`] stops the
//! clip's copy and holds the clip back until the user asks again; [`RELOAD_SETTINGS`] reads the
//! settings again. The user's actions on a clip's copy ([`BRING_BACK`], [`FETCH_VIDEO`],
//! [`REMOVE_FROM_PC`], [`DELETE_REMOTE`]) and the app's [`CHECK_COPY`] are jobs of their own (`super::clip::actions`).

use bsp_addon::message::action::{
    BRING_BACK, CHECK_COPY, DELETE_REMOTE, FETCH_VIDEO, REMOVE_FROM_PC, STOP_UPLOAD, UPLOAD_EDITED,
    UPLOAD_NOW,
};
use bsp_i18n::{Kept, kept};
use bsp_model::ids::ClipId;

use super::Words;

/// The action that reads the settings again.
pub const RELOAD_SETTINGS: &str = "reload_settings";

/// An action `Invoke` asked for, checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    ReloadSettings,
    UploadNow(ClipId),
    /// [`UPLOAD_EDITED`]: as `UploadNow`, for a video the app finished writing.
    UploadEdited(ClipId),
    StopUpload(ClipId),
    /// An action on the clip's copy (`super::clip::actions`).
    OnCopy(OnCopy, ClipId),
}

/// The user's actions on a clip's copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnCopy {
    /// [`BRING_BACK`]: the video back to this PC, then the copy deleted at the place.
    BringBack,
    /// [`FETCH_VIDEO`]: the video to this PC for the app's trim.
    Fetch,
    RemoveFromPc,
    DeleteRemote,
    /// [`CHECK_COPY`]: whether the place holds the copy now, before the app deletes another one.
    Check,
}

/// The answer to a message the add-on does not serve.
pub(super) fn not_offered(words: &Words) -> Kept {
    kept!("asked.not_offered", addon = words.addon)
}

/// The action `action` on `clip`, or why it cannot run.
pub fn asked(words: &Words, action: &str, clip: Option<&str>) -> Result<Asked, Kept> {
    let on_copy = match action {
        BRING_BACK => Some(OnCopy::BringBack),
        FETCH_VIDEO => Some(OnCopy::Fetch),
        REMOVE_FROM_PC => Some(OnCopy::RemoveFromPc),
        DELETE_REMOTE => Some(OnCopy::DeleteRemote),
        CHECK_COPY => Some(OnCopy::Check),
        _ => None,
    };
    let clip_id = |clip: &str| {
        let no_id = |_unparsable| kept!("asked.no_id", clip = format!("{clip:?}"));
        clip.parse::<ClipId>().map_err(no_id)
    };
    match (action, clip, on_copy) {
        (RELOAD_SETTINGS, None, _) => Ok(Asked::ReloadSettings),
        (UPLOAD_NOW, Some(clip), _) => clip_id(clip).map(Asked::UploadNow),
        (UPLOAD_EDITED, Some(clip), _) => clip_id(clip).map(Asked::UploadEdited),
        (STOP_UPLOAD, Some(clip), _) => clip_id(clip).map(Asked::StopUpload),
        (_, Some(clip), Some(on_copy)) => clip_id(clip).map(|clip| Asked::OnCopy(on_copy, clip)),
        (UPLOAD_NOW | UPLOAD_EDITED | STOP_UPLOAD, None, _) | (_, None, Some(_)) => {
            Err(kept!("asked.needs_clip"))
        }
        _ => Err(kept!("asked.no_action", addon = words.addon, action = format!("{action:?}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::copies::test_support::WORDS;

    #[test]
    fn the_actions_are_checked_before_they_run() {
        let clip = ClipId::from_u128(0xab);
        let id = clip.to_string();
        let on = |action, clip| asked(&WORDS, action, clip);
        assert_eq!(on(UPLOAD_NOW, Some(&id)), Ok(Asked::UploadNow(clip)));
        assert_eq!(on(UPLOAD_EDITED, Some(&id)), Ok(Asked::UploadEdited(clip)));
        assert_eq!(on(STOP_UPLOAD, Some(&id)), Ok(Asked::StopUpload(clip)));
        assert_eq!(on(RELOAD_SETTINGS, None), Ok(Asked::ReloadSettings));
        assert_eq!(on(BRING_BACK, Some(&id)), Ok(Asked::OnCopy(OnCopy::BringBack, clip)));
        assert_eq!(on(FETCH_VIDEO, Some(&id)), Ok(Asked::OnCopy(OnCopy::Fetch, clip)));
        assert_eq!(on(DELETE_REMOTE, Some(&id)), Ok(Asked::OnCopy(OnCopy::DeleteRemote, clip)));
        for (action, clip) in [(UPLOAD_NOW, None), (UPLOAD_NOW, Some("x")), ("x", None)] {
            assert!(on(action, clip).is_err(), "{action} {clip:?}");
        }
    }
}

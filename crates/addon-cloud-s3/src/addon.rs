//! The add-on `cloud-s3`: its manifest, the one the program was built with, and the
//! actions `Invoke` runs.
//!
//! The base reads the file `addons\cloud-s3\addon.json` beside it ([`MANIFEST_JSON`], shipped
//! from this crate's folder) before it starts the program, and `Hello`'s answer repeats it
//! (`bsp_addon::message`, The first message): the program reads the same file ([`manifest`]).
//!
//! **Actions.** The upload's own: [`UPLOAD_NOW`] on a clip asks the plan for it;
//! [`STOP_UPLOAD`] stops the clip's upload that runs and holds the clip back until the user
//! asks for it again;
//! [`RELOAD_SETTINGS`] reads the base's and the add-on's settings again after the app changed
//! them; [`MEASURE_LINE`] measures the line before the next clip. Each ends its job at once
//! with `Done`, or with `Failed` and the reason. The user's actions on a clip's copy
//! ([`BRING_BACK`], [`REMOVE_FROM_PC`], [`DELETE_REMOTE`]) are jobs of their own
//! (`crate::clip::actions`). The app's own two for a trim of a clip only on its copy
//!: [`FETCH_VIDEO`] is such a job, and [`UPLOAD_EDITED`] is [`UPLOAD_NOW`] for a
//! video the app finished writing, which does not wait to settle.

use bsp_addon::manifest::Manifest;
use bsp_addon::message::action::{
    BRING_BACK, CHECK_COPY, DELETE_REMOTE, FETCH_VIDEO, REMOVE_FROM_PC, STOP_UPLOAD, UPLOAD_EDITED,
    UPLOAD_NOW,
};
use bsp_i18n::{Kept, Text, kept, text};
use bsp_model::ids::ClipId;

/// The manifest as the package ships it (module doc).
pub const MANIFEST_JSON: &str = include_str!("../addon.json");
/// The program's file name in the package; the ship renames cargo's `backspin-addon-cloud-s3.exe`
/// to it.
pub const EXE: &str = "Backspin S3 Storage.exe";
/// The settings page's view id.
pub const SETTINGS_VIEW: &str = "settings";
/// The action that reads the settings again.
pub(crate) const RELOAD_SETTINGS: &str = "reload_settings";
/// The action that measures the line again.
pub(crate) const MEASURE_LINE: &str = "measure_line";
/// What a message the add-on does not offer fails with.
pub(crate) const NOT_OFFERED: Text = text!("asked.not_offered");

/// An action `Invoke` asked for, checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    ReloadSettings,
    UploadNow(ClipId),
    /// [`UPLOAD_EDITED`]: as `UploadNow`, for a video the app finished writing.
    UploadEdited(ClipId),
    StopUpload(ClipId),
    MeasureLine,
    /// An action on the clip's copy (`crate::clip::actions`).
    OnCopy(OnCopy, ClipId),
}

/// The user's actions on a clip's copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OnCopy {
    /// [`BRING_BACK`]: the video back to this PC, then the copy out of the bucket.
    BringBack,
    /// [`FETCH_VIDEO`]: the video to this PC for the app's trim, through the stream's blocks.
    Fetch,
    RemoveFromPc,
    DeleteRemote,
    /// [`CHECK_COPY`]: whether the place holds the copy now, before the app deletes another one.
    Check,
}

/// The action `action` on `clip`, or why it cannot run.
pub(crate) fn asked(action: &str, clip: Option<&str>) -> Result<Asked, Kept> {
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
        (MEASURE_LINE, None, _) => Ok(Asked::MeasureLine),
        (UPLOAD_NOW, Some(clip), _) => clip_id(clip).map(Asked::UploadNow),
        (UPLOAD_EDITED, Some(clip), _) => clip_id(clip).map(Asked::UploadEdited),
        (STOP_UPLOAD, Some(clip), _) => clip_id(clip).map(Asked::StopUpload),
        (_, Some(clip), Some(on_copy)) => clip_id(clip).map(|clip| Asked::OnCopy(on_copy, clip)),
        (UPLOAD_NOW | UPLOAD_EDITED | STOP_UPLOAD, None, _) | (_, None, Some(_)) => {
            Err(kept!("asked.needs_clip"))
        }
        _ => Err(kept!("asked.no_action", action = format!("{action:?}"))),
    }
}

/// The manifest the program was built with (module doc).
pub fn manifest() -> Manifest {
    serde_json::from_str(MANIFEST_JSON).expect("the shipped addon.json is a manifest")
}

#[cfg(test)]
mod tests {
    use bsp_addon::CONTRACT;
    use bsp_addon::manifest::{Hosts, Standing};
    use bsp_model::addon::CLOUD_S3;

    use super::*;

    #[test]
    fn the_actions_are_checked_before_they_run() {
        let clip = ClipId::from_u128(0xab);
        let id = clip.to_string();
        assert_eq!(asked(UPLOAD_NOW, Some(&id)), Ok(Asked::UploadNow(clip)));
        assert_eq!(asked(STOP_UPLOAD, Some(&id)), Ok(Asked::StopUpload(clip)));
        assert!(asked(STOP_UPLOAD, None).is_err());
        assert_eq!(asked(RELOAD_SETTINGS, None), Ok(Asked::ReloadSettings));
        assert_eq!(asked(MEASURE_LINE, None), Ok(Asked::MeasureLine));
        assert_eq!(asked(BRING_BACK, Some(&id)), Ok(Asked::OnCopy(OnCopy::BringBack, clip)));
        assert_eq!(asked(FETCH_VIDEO, Some(&id)), Ok(Asked::OnCopy(OnCopy::Fetch, clip)));
        assert_eq!(asked(UPLOAD_EDITED, Some(&id)), Ok(Asked::UploadEdited(clip)));
        assert!(asked(UPLOAD_EDITED, None).is_err() && asked(FETCH_VIDEO, None).is_err());
        assert_eq!(asked(DELETE_REMOTE, Some(&id)), Ok(Asked::OnCopy(OnCopy::DeleteRemote, clip)));
        for (action, clip) in
            [(UPLOAD_NOW, None), (UPLOAD_NOW, Some("x")), ("delete", None), (BRING_BACK, None)]
        {
            assert!(asked(action, clip).is_err(), "{action} {clip:?}");
        }
    }

    /// The base accepts the shipped `addon.json`, which names this program, its version, its page
    /// and where it connects, and has a rule for everything it may do.
    #[test]
    fn the_shipped_manifest_is_the_programs_and_the_base_accepts_it() {
        let shipped = manifest();
        assert_eq!(shipped.problem(CLOUD_S3), None);
        assert_eq!(shipped.standing(), Standing::Usable);
        assert_eq!(
            (shipped.contract, shipped.version.as_str()),
            (CONTRACT, env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(shipped.exe.as_deref(), Some(EXE));
        assert!(shipped.view(SETTINGS_VIEW).is_some());
        assert_eq!(shipped.hosts, Hosts::Configured);
        assert!(shipped.rules("en").iter().all(|(_, rule)| rule.is_some()));
    }
}

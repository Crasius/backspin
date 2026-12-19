//! The add-on `share`: its manifest, the one the program was built with, and the
//! actions `Invoke` runs.
//!
//! The base reads the file `addons\share\addon.json` beside it ([`MANIFEST_JSON`], shipped from
//! this crate's folder) before it starts the program, and `Hello`'s answer repeats it. A test
//! holds the file and [`manifest`] to the same value, so the two never differ.
//!
//! **Actions**, as the S3 add-on's: [`UPLOAD_NOW`] on a clip moves it next, whatever its age;
//! [`UPLOAD_EDITED`] is the same for a video the app finished writing (its trim of a clip only
//! on its copy); [`STOP_UPLOAD`] stops the clip's copy and holds the clip back until the
//! user asks again; [`RELOAD_SETTINGS`] reads the settings again. The user's actions on a
//! clip's copy ([`BRING_BACK`], [`FETCH_VIDEO`], [`REMOVE_FROM_PC`], [`DELETE_REMOTE`]) are jobs
//! of their own (`crate::clip::actions`).

use bsp_addon::CONTRACT;
use bsp_addon::manifest::{
    Capability, Hosts, Manifest, PagePlace, Playback, TargetAbilities, TargetDecl, ViewDecl,
    ViewKind,
};
use bsp_addon::message::action::{
    BRING_BACK, DELETE_REMOTE, FETCH_VIDEO, REMOVE_FROM_PC, STOP_UPLOAD, UPLOAD_EDITED, UPLOAD_NOW,
};
use bsp_model::ids::ClipId;

use crate::settings::{PLACE_ID, SHARE};

/// The manifest as the package ships it (module doc).
pub const MANIFEST_JSON: &str = include_str!("../addon.json");
/// The program's file name in the package; the ship renames cargo's `backspin-addon-share.exe` to
/// it.
pub const EXE: &str = "Backspin Share.exe";
/// The settings page's view id.
pub const SETTINGS_VIEW: &str = "settings";
/// The action that reads the settings again.
pub(crate) const RELOAD_SETTINGS: &str = "reload_settings";
/// The answer to a message the add-on does not serve.
pub(crate) const NOT_OFFERED: &str = "The network share add-on does not offer this.";

/// An action `Invoke` asked for, checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    ReloadSettings,
    UploadNow(ClipId),
    /// [`UPLOAD_EDITED`]: as `UploadNow`, for a video the app finished writing.
    UploadEdited(ClipId),
    StopUpload(ClipId),
    /// An action on the clip's copy (`crate::clip::actions`).
    OnCopy(OnCopy, ClipId),
}

/// The user's actions on a clip's copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OnCopy {
    /// [`BRING_BACK`]: the video back to this PC, then the copy off the share.
    BringBack,
    /// [`FETCH_VIDEO`]: the video to this PC for the app's trim.
    Fetch,
    RemoveFromPc,
    DeleteRemote,
}

/// The action `action` on `clip`, or why it cannot run.
pub(crate) fn asked(action: &str, clip: Option<&str>) -> Result<Asked, String> {
    let on_copy = match action {
        BRING_BACK => Some(OnCopy::BringBack),
        FETCH_VIDEO => Some(OnCopy::Fetch),
        REMOVE_FROM_PC => Some(OnCopy::RemoveFromPc),
        DELETE_REMOTE => Some(OnCopy::DeleteRemote),
        _ => None,
    };
    let clip_id = |clip: &str| {
        clip.parse::<ClipId>().map_err(|_unparsable| format!("{clip:?} is not a clip's id."))
    };
    match (action, clip, on_copy) {
        (RELOAD_SETTINGS, None, _) => Ok(Asked::ReloadSettings),
        (UPLOAD_NOW, Some(clip), _) => clip_id(clip).map(Asked::UploadNow),
        (UPLOAD_EDITED, Some(clip), _) => clip_id(clip).map(Asked::UploadEdited),
        (STOP_UPLOAD, Some(clip), _) => clip_id(clip).map(Asked::StopUpload),
        (_, Some(clip), Some(on_copy)) => clip_id(clip).map(|clip| Asked::OnCopy(on_copy, clip)),
        (UPLOAD_NOW | UPLOAD_EDITED | STOP_UPLOAD, None, _) | (_, None, Some(_)) => {
            Err("This action needs a clip.".to_owned())
        }
        _ => Err(format!("The network share add-on has no action {action:?} for this.")),
    }
}

/// The manifest the program was built with (module doc).
pub fn manifest() -> Manifest {
    let share = TargetDecl {
        id: PLACE_ID.to_owned(),
        label: "Network share".to_owned(),
        abilities: TargetAbilities {
            reads_ranges: true,
            proves_copy: true,
            keeps_bytes: true,
            resumes: true,
            needs_sign_in: false,
            daily_count: false,
        },
        playback: Playback::OneTrack,
    };
    let page = ViewKind::Page {
        title: "Network share".to_owned(),
        icon: "hard_drives".to_owned(),
        place: PagePlace::Settings,
    };
    Manifest {
        id: SHARE.to_owned(),
        name: "Network share (NAS)".to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        author: "Backspin".to_owned(),
        contract: CONTRACT,
        exe: Some(EXE.to_owned()),
        background: true,
        hosts: Hosts::Configured,
        own_window: false,
        views: vec![ViewDecl { id: SETTINGS_VIEW.to_owned(), kind: page }],
        capabilities: vec![Capability::Target { targets: vec![share] }],
    }
}

#[cfg(test)]
mod tests {
    use bsp_addon::manifest::Standing;
    use bsp_cloud::target::Target as _;
    use bsp_cloud::target::share::ShareTarget;

    use super::*;

    #[test]
    fn the_actions_are_checked_before_they_run() {
        let clip = ClipId::from_u128(0xab);
        let id = clip.to_string();
        assert_eq!(asked(UPLOAD_NOW, Some(&id)), Ok(Asked::UploadNow(clip)));
        assert_eq!(asked(UPLOAD_EDITED, Some(&id)), Ok(Asked::UploadEdited(clip)));
        assert_eq!(asked(STOP_UPLOAD, Some(&id)), Ok(Asked::StopUpload(clip)));
        assert_eq!(asked(RELOAD_SETTINGS, None), Ok(Asked::ReloadSettings));
        assert_eq!(asked(BRING_BACK, Some(&id)), Ok(Asked::OnCopy(OnCopy::BringBack, clip)));
        assert_eq!(asked(FETCH_VIDEO, Some(&id)), Ok(Asked::OnCopy(OnCopy::Fetch, clip)));
        assert_eq!(asked(DELETE_REMOTE, Some(&id)), Ok(Asked::OnCopy(OnCopy::DeleteRemote, clip)));
        for (action, clip) in [(UPLOAD_NOW, None), (UPLOAD_NOW, Some("x")), ("x", None)] {
            assert!(asked(action, clip).is_err(), "{action} {clip:?}");
        }
    }

    /// The shipped `addon.json` is the manifest the program answers `Hello` with, the base
    /// accepts it, and its abilities are the share target's own.
    #[test]
    fn the_shipped_manifest_is_the_programs_and_says_what_the_target_can() {
        let shipped: Manifest = serde_json::from_str(MANIFEST_JSON).unwrap();
        assert_eq!(shipped, manifest());
        assert_eq!(shipped.problem(SHARE), None);
        assert_eq!(shipped.standing(), Standing::Usable);
        assert!(EXE.starts_with(bsp_model::exe::ADDON_PREFIX));
        let traits = ShareTarget::new(r"\\nas\clips", None).unwrap().traits();
        let Capability::Target { targets } = &shipped.capabilities[0] else { panic!() };
        let declared = targets[0].abilities;
        assert_eq!(
            (declared.reads_ranges, declared.proves_copy, declared.keeps_bytes, declared.resumes),
            (traits.reads_ranges, traits.proves_copy, traits.keeps_bytes, traits.resumes)
        );
        assert_eq!((declared.needs_sign_in, declared.daily_count), (false, false));
    }
}

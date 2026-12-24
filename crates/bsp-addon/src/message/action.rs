//! Actions on a clip: what an add-on offers in a clip's menu, and how one runs.
//!
//! The app asks when a menu opens ([`super::ToAddon::ClipActions`]) and shows its own entries
//! at once; the add-on's join when [`super::FromAddon::Actions`] arrives. The user's pick is
//! [`super::ToAddon::Invoke`] with a job number the app chose, and the add-on answers under
//! that number: `Started`, `Progress`, then `Done` or `Failed`.
//!
//! **One ask per menu.** The app asks each add-on once, under an ask number it chose: for the
//! clip whose menu opened, and on a clip of a multi-selection for every other selected clip too,
//! the clicked clip first, then the others in the wall's order. The add-on answers under that
//! number with one [`ClipOffer`] per clip it was asked about, an empty one for a clip it offers
//! nothing for, so the app knows when the ask is answered. Both sides keep each message inside
//! the pipe's frame of 1 MiB: an ask of more than [`MAX_ASKED`] clips goes in several
//! `ClipActions` under the same number, and an add-on cuts a long answer into several `Actions`
//! under it (`bsp_addon_kit::menu`). The app takes no offer of an older ask: a clip may have
//! changed since.
//!
//! **Well-known ids** ([`UPLOAD_NOW`], [`BRING_BACK`], [`REMOVE_FROM_PC`], [`DELETE_REMOTE`],
//! [`STOP_UPLOAD`]) are placed by the app in its own menus; [`FETCH_VIDEO`] and [`UPLOAD_EDITED`]
//! are the app's own: it invokes them itself, for a trim of a clip that is only on its copy; so is
//! [`CHECK_COPY`], for a move of clips to another add-on's place. Any other action appears in the clip's menu under the add-on's label.
//!
//! **What picking one does** ([`Does`]): it runs as a job, asks a confirmation first, opens the
//! add-on's sheet view over the app, or puts the entry's text on the clipboard. The last needs
//! no job and no window of the add-on's: the clipboard belongs to the app's window, so the app
//! copies the text the entry carries and says so in a toast.
//!
//! **A selection.** A well-known [`UPLOAD_NOW`] or [`BRING_BACK`] that runs at once
//! ([`Action::acts_on_selection`]) is an entry for the selection. The menu on a clip of a
//! multi-selection shows the clicked clip's entries and each entry for the selection that another
//! selected clip offers: an upload as soon as any of them can go up, a Bring back as soon as any
//! of them is away. Picked, the entry acts on every selected clip whose offer holds it, enabled:
//! the app sends one `Invoke`, under a job of its own, per clip, and none for a clip whose offer
//! lacks it. A clip whose offer has not come yet when the user picks gets the `Invoke` too, so
//! the add-on checks each clip as if its own menu had offered the entry: a clip it has nothing
//! to do for (an upload of a clip that is up or whose video is away, a Bring back of a clip whose
//! video is here) ends its job with `Done`, [`Outcome::Nothing`] and no sentence, never with
//! `Failed`. An add-on bounds how many of such jobs run at once itself and lets the others wait.
//! Every other entry acts on the one clip: removing or deleting stays a choice per clip.

use serde::{Deserialize, Serialize};

/// Copy the clip to the add-on's target now, whatever its age.
pub const UPLOAD_NOW: &str = "upload_now";
/// Bring the clip's video back to this PC.
pub const BRING_BACK: &str = "bring_back";
/// Fetch the clip's video to this PC for an edit the app makes on it (a trim of a clip only
/// on its copy): as [`BRING_BACK`], but the app asks for it itself, never a menu, and an add-on
/// may serve it while a game runs, paced as a stream of the clip is.
pub const FETCH_VIDEO: &str = "fetch_video";
/// Upload the clip now as [`UPLOAD_NOW`] does, for a video the app itself just finished
/// writing (its trim of a clip on a copy): an add-on that lets a changed video settle before it
/// uploads it does not wait for this one.
pub const UPLOAD_EDITED: &str = "upload_edited";
/// Take the clip's video off this PC; its copy stands for it.
pub const REMOVE_FROM_PC: &str = "remove_from_pc";
/// Delete the clip's copy on the target: the choice "also there" of the delete confirmation.
pub const DELETE_REMOTE: &str = "delete_remote";
/// Ask the add-on's place now, as it is set up now and with the account signed in now, whether it
/// holds its checked copy of the clip as the sidecar records it. The app asks right before it
/// deletes another copy, so no cache and no earlier answer counts. The job ends with `Done` in both
/// cases: [`Outcome::Nothing`] when the copy is there, [`Outcome::NotThere`] when the place answered
/// that it is not; [`UPLOAD_NOW`] then uploads the clip again. A place that does not answer is
/// `Failed`: nothing is known.
pub const CHECK_COPY: &str = "check_copy";
/// Stop the add-on's own upload of the clip that runs now; the clip waits until the user asks
/// for it again. An add-on offers it only while it uploads that clip.
pub const STOP_UPLOAD: &str = "stop_upload";

/// Clips one [`super::ToAddon::ClipActions`] names at most (our own bound): 4096 ids of 32 hex
/// digits are about 140 KiB of JSON, well inside a frame. A larger ask goes in parts under one
/// number (module doc, One ask per menu).
pub const MAX_ASKED: usize = 4096;

/// Pixels a side of an [`Icon::Mask`] has at most (our own).
pub const MAX_MASK_SIDE: u16 = 64;

/// What an add-on offers for one clip of an ask (module doc, One ask per menu): its entries,
/// none when it has nothing for the clip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipOffer {
    pub clip: String,
    pub actions: Vec<Action>,
}

/// One entry an add-on offers for a clip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<Icon>,
    /// `Some` says why the entry is shown disabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled: Option<String>,
    #[serde(default)]
    pub does: Does,
}

impl Action {
    /// Whether the entry, picked on a clip of a multi-selection, acts on every selected clip
    /// (module doc, A selection): [`UPLOAD_NOW`] and [`BRING_BACK`] when they run at once.
    pub fn acts_on_selection(&self) -> bool {
        matches!(self.id.as_str(), UPLOAD_NOW | BRING_BACK) && self.does == Does::Runs
    }
}

/// An entry's icon.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Icon {
    /// An icon of the app's own set, by name.
    App { name: String },
    /// A one-colour mask of the add-on's: `width * height` alpha values, row by row; the app
    /// tints it like its own icons. A side is at most [`MAX_MASK_SIDE`].
    Mask { width: u16, height: u16, alpha: Vec<u8> },
}

impl Icon {
    /// Whether a mask has the bytes its size says and stays inside [`MAX_MASK_SIDE`]; an icon
    /// of the app's set is checked against the set by the app.
    pub fn is_well_formed(&self) -> bool {
        match self {
            Self::App { name } => !name.is_empty(),
            Self::Mask { width, height, alpha } => {
                let sides =
                    (1..=MAX_MASK_SIDE).contains(width) && (1..=MAX_MASK_SIDE).contains(height);
                sides && alpha.len() == usize::from(*width) * usize::from(*height)
            }
        }
    }
}

/// What picking an entry does.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Does {
    /// It runs at once.
    #[default]
    Runs,
    /// The app asks first, in a dialog of its own, and sends the choice with the `Invoke`.
    Confirms { title: String, text: String, choices: Vec<Choice> },
    /// It opens the add-on's sheet view `view`.
    OpensSheet { view: String },
    /// It opens the add-on's own window (the manifest declares `own_window`); the app shows
    /// the sheet around it.
    OpensOwnWindow,
    /// The app puts `text` on the clipboard and toasts `sentence`, or its own words without
    /// one; nothing is sent to the add-on (module doc).
    CopiesText {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sentence: Option<String>,
    },
}

/// One button of a confirmation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub label: String,
    /// It destroys something: the app draws it as its own destructive buttons.
    #[serde(default)]
    pub destructive: bool,
}

/// What a finished job did to the clip, so the app knows what to read again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Nothing on this PC changed.
    #[default]
    Nothing,
    /// The clip's sidecar or video changed; the app reads the entry again.
    Changed,
    /// As [`Self::Changed`], but the job could not do all of what the user asked for (a Bring
    /// back whose copy stays in the bucket): the sentence says what stayed and why, and the app
    /// shows it as a warning, not as a success.
    ChangedInPart,
    /// The clip is gone from this PC.
    Deleted,
    /// The answer to [`CHECK_COPY`]: the place has no such copy.
    NotThere,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_action_reads_with_defaults_and_a_mask_is_held_to_its_size() {
        let plain: Action =
            serde_json::from_str(r#"{"id":"upload_now","label":"Upload now"}"#).unwrap();
        assert_eq!((plain.id.as_str(), &plain.does), (UPLOAD_NOW, &Does::Runs));
        assert_eq!(plain.disabled, None);
        assert!(plain.acts_on_selection(), "an upload that runs takes the selection");
        let in_part = serde_json::to_string(&Outcome::ChangedInPart).unwrap();
        assert_eq!(in_part, r#""changed_in_part""#);
        let sheet =
            Action { does: Does::OpensSheet { view: "upload".to_owned() }, ..plain.clone() };
        assert!(!sheet.acts_on_selection(), "a sheet is about one clip");
        let back = Action { id: BRING_BACK.to_owned(), ..plain.clone() };
        assert!(back.acts_on_selection(), "a Bring back that runs takes the selection");
        let remove = Action { id: REMOVE_FROM_PC.to_owned(), ..plain };
        assert!(!remove.acts_on_selection(), "removing stays a choice per clip");
        let asks = Action {
            id: DELETE_REMOTE.to_owned(),
            label: "Delete".to_owned(),
            icon: Some(Icon::App { name: "trash".to_owned() }),
            disabled: Some("The key may not delete.".to_owned()),
            does: Does::Confirms {
                title: "Delete the clip?".to_owned(),
                text: "It is also in your bucket.".to_owned(),
                choices: vec![Choice {
                    id: "also_there".to_owned(),
                    label: "Also there".to_owned(),
                    destructive: true,
                }],
            },
        };
        let json = serde_json::to_string(&asks).unwrap();
        assert_eq!(serde_json::from_str::<Action>(&json).unwrap(), asks);
        let mask = |width, height, len| Icon::Mask { width, height, alpha: vec![0; len] };
        assert!(mask(2, 3, 6).is_well_formed());
        assert!(!mask(2, 3, 5).is_well_formed());
        assert!(!mask(0, 3, 0).is_well_formed());
        assert!(!mask(MAX_MASK_SIDE + 1, 1, usize::from(MAX_MASK_SIDE) + 1).is_well_formed());
        assert!(!Icon::App { name: String::new() }.is_well_formed());
    }

    /// A copying entry carries its text on the wire, and its sentence only when it has one.
    #[test]
    fn a_copying_entry_carries_its_text() {
        let copies: Action = serde_json::from_str(
            r#"{"id":"copy_link","label":"Copy link",
                "does":{"kind":"copies_text","text":"https://example.invalid/v"}}"#,
        )
        .unwrap();
        let text = "https://example.invalid/v".to_owned();
        assert_eq!(copies.does, Does::CopiesText { text: text.clone(), sentence: None });
        let said = Does::CopiesText { text, sentence: Some("The link is copied.".to_owned()) };
        let json = serde_json::to_value(&said).unwrap();
        assert_eq!(json["kind"], "copies_text");
        assert_eq!(serde_json::from_value::<Does>(json).unwrap(), said);
    }
}

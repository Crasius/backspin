//! `addon.json`: what an add-on says about itself. The base reads it from `addons\<id>\` beside its
//! own executables before it starts anything, shows it on the add-ons page and holds the add-on to
//! it.
//!
//! - **Checked before use** ([`Manifest::problem`]): the id is the folder's name and spelt as
//!   an id ([`crate::is_id`]); the program is a bare file name with the [`EXE_PREFIX`], so
//!   nothing outside the folder is ever started and the game watcher never takes an add-on
//!   for a game; view ids are ids and unique.
//! - **Compatibility is one number** ([`Manifest::standing`]): a contract this build does not
//!   speak, or a capability or view kind it does not know, leaves the add-on listed and never
//!   started.
//! - **What it may do** ([`Manifest::rules`]): the add-on names each thing it does beyond drawing its
//!   views ([`Permission`]), of a fixed set of kinds and with its exact rule in its own words. The
//!   base has the kinds' names, so every add-on reads the same way. Connecting and working in the
//!   background also stand in `hosts` and `background`: the base lists them whether or not the
//!   add-on wrote a rule for them.
//! - **Additions are optional fields.** Every field but `id`, `name`, `version` and `contract`
//!   has a default, and a field this build does not know is ignored.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{is_id, speaks};

/// The manifest's file name inside the add-on's folder.
pub const MANIFEST_FILE: &str = "addon.json";
/// What the file name of every add-on program starts with.
pub const EXE_PREFIX: &str = "Backspin ";
/// Bytes a manifest file may have (our own bound; a real one is a few hundred bytes).
pub const MAX_MANIFEST_BYTES: u64 = 256 << 10;

/// Whether `file_name` is spelt as an add-on's program: [`EXE_PREFIX`], a name, `.exe`, and no
/// path separator. The comparison ignores ASCII case, as the file system does.
pub fn is_addon_exe(file_name: &str) -> bool {
    let bare = !file_name.contains(['/', '\\', ':']);
    let lower = file_name.to_ascii_lowercase();
    let named = lower
        .strip_prefix(&EXE_PREFIX.to_ascii_lowercase())
        .and_then(|rest| rest.strip_suffix(".exe"))
        .is_some_and(|name| !name.trim().is_empty());
    bare && named
}

/// One add-on's manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// Kebab-case; the folder's name, the key of the add-on's switch in the settings and of
    /// its entries in a sidecar's copies.
    pub id: String,
    /// What the user reads on the add-ons page.
    pub name: String,
    /// What it is for, in one sentence.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub version: String,
    #[serde(default)]
    pub author: String,
    /// The number of the contract the add-on is built for.
    pub contract: u32,
    /// The program's file name inside the folder; `None` for an add-on of data only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exe: Option<String>,
    /// It works without the app (uploads): the recorder starts it while it is switched on.
    #[serde(default)]
    pub background: bool,
    /// Where it connects, for the add-ons page.
    #[serde(default)]
    pub hosts: Hosts,
    /// What it may do, each kind at most once (module doc).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub permissions: Vec<Permission>,
    /// It may open one window of its own, for a sign-in.
    #[serde(default)]
    pub own_window: bool,
    /// The views it draws.
    #[serde(default)]
    pub views: Vec<ViewDecl>,
    /// What it brings.
    #[serde(default)]
    pub capabilities: Vec<Capability>,
    /// The manifest's words in other languages than English, by language tag: the base shows
    /// them before the add-on's program runs. The words the program itself says are its own.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub translations: BTreeMap<String, ManifestWords>,
}

/// The words of a manifest in one language; what is missing reads as the manifest says it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ManifestWords {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The titles of its pages by the view's id.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub titles: BTreeMap<String, String>,
    /// The labels of its targets by the target's id.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, String>,
    /// The rules of its permissions by the permission's kind, spelt as in `permissions`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub rules: BTreeMap<String, String>,
}

/// One thing an add-on may do, with its exact rule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Permission {
    pub kind: PermissionKind,
    /// When and to what, in a sentence of the add-on's own.
    pub rule: String,
}

/// The kinds of permission, in the order the base lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionKind {
    /// It connects to something outside this PC; [`Hosts`] says to what.
    Network,
    /// It reads clips and what the library knows about them.
    Clips,
    /// It deletes videos of clips from this PC.
    RemoveVideos,
    /// It keeps a key, a password or a sign-in.
    Credentials,
    /// It runs while the app's window is closed.
    Background,
    /// It opens pages in the user's browser.
    Browser,
    /// It encodes videos on the graphics card.
    GraphicsCard,
    /// A kind a newer base has a name for.
    #[serde(other)]
    Unknown,
}

impl PermissionKind {
    /// The kind as `addon.json` spells it.
    fn key(self) -> &'static str {
        match self {
            Self::Network => "network",
            Self::Clips => "clips",
            Self::RemoveVideos => "remove_videos",
            Self::Credentials => "credentials",
            Self::Background => "background",
            Self::Browser => "browser",
            Self::GraphicsCard => "graphics_card",
            Self::Unknown => "",
        }
    }
}

/// Where an add-on's program connects. A promise the add-on's own tests hold; anything but
/// [`Hosts::Nowhere`] and [`Hosts::Loopback`] binds it to the game clause of the contract: while a
/// game runs it uploads nothing by itself. Everything else goes on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Hosts {
    #[default]
    Nowhere,
    /// This PC only.
    Loopback,
    /// The endpoint the user configures in the add-on's settings.
    Configured,
    /// These hosts and no other.
    List { hosts: Vec<String> },
}

impl Hosts {
    /// The servers to show the user: a host and everything under it (`*.host`) are one entry.
    pub fn servers(&self) -> impl Iterator<Item = &str> {
        let hosts = match self {
            Self::List { hosts } => hosts.as_slice(),
            Self::Nowhere | Self::Loopback | Self::Configured => &[],
        };
        let is_named = |host: &str| hosts.iter().any(|other| other == host);
        hosts
            .iter()
            .map(String::as_str)
            .filter(move |host| !host.strip_prefix("*.").is_some_and(is_named))
    }
}

/// One view an add-on draws.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewDecl {
    /// The id `OpenView` names.
    pub id: String,
    #[serde(flatten)]
    pub kind: ViewKind,
}

/// The kinds of view.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum ViewKind {
    /// A page: in the settings, or a place of its own.
    Page {
        title: String,
        /// The name of an icon of the app's set.
        #[serde(default)]
        icon: String,
        #[serde(default)]
        place: PagePlace,
    },
    /// A sheet or dialog over the app.
    Sheet,
    /// Drawn over or beside the Viewer's picture.
    ViewerOverlay,
    /// One view for the whole grid, one anchor per card in view.
    CardOverlay,
    /// A group of rows inside the app's own page `page`.
    RowGroup { page: String },
    /// A kind a newer contract added.
    #[serde(other)]
    Unknown,
}

/// Where a page appears.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PagePlace {
    /// Among the settings' pages.
    #[default]
    Settings,
    /// A place of its own in the app's sidebar.
    Sidebar,
}

/// What an add-on brings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Capability {
    /// Places a clip's video can be copied to: cloud storage and video platforms.
    Target {
        /// The kinds of target the add-on offers.
        targets: Vec<TargetDecl>,
    },
    /// A kind a newer contract added.
    #[serde(other)]
    Unknown,
}

/// One kind of target.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetDecl {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub abilities: TargetAbilities,
    #[serde(default)]
    pub playback: Playback,
}

/// What a kind of target can do.
#[expect(clippy::struct_excessive_bools, reason = "six independent yes-or-no facts of a target")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TargetAbilities {
    /// It returns any range of a stored object.
    pub reads_ranges: bool,
    /// It reports the size and a checksum of the bytes it holds.
    pub proves_copy: bool,
    /// It stores the bytes as they were sent (a video platform re-encodes).
    pub keeps_bytes: bool,
    /// An upload goes on after a pause or a crash.
    pub resumes: bool,
    /// The user signs in in a browser instead of entering keys.
    pub needs_sign_in: bool,
    /// The target counts uploads per day.
    pub daily_count: bool,
}

/// How a copy on a target plays in the app's player.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Playback {
    /// It does not.
    #[default]
    None,
    /// One MP4.
    OneTrack,
    /// A video and an audio rendition, each a track of its own.
    TwoTracks,
}

/// Why a manifest is not one the base accepts. Who shows it brings the words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ManifestProblem {
    /// The id is not spelt as an id.
    BadId,
    /// The id is not the name of the folder the manifest lies in.
    IdIsNotFolder { folder: String },
    /// The name is empty.
    NoName,
    /// The program is not a bare file name with the prefix.
    BadExe,
    /// A view's id is not spelt as an id, or two views share one.
    BadViewId(String),
    /// It works in the background or opens a window, and has no program.
    NeedsExe,
}

/// Whether the base can run an add-on. Who shows it brings the words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Usable,
    /// Its contract is not one this build speaks; its switch stays disabled.
    NeedsUpdate,
    /// It brings a capability or a view of a kind this build does not know.
    NeedsNewerBase,
}

impl Manifest {
    /// The first reason the base does not accept the manifest found in the folder named
    /// `folder` (module doc, Checked before use).
    pub fn problem(&self, folder: &str) -> Option<ManifestProblem> {
        if !is_id(&self.id) {
            return Some(ManifestProblem::BadId);
        }
        if self.id != folder {
            return Some(ManifestProblem::IdIsNotFolder { folder: folder.to_owned() });
        }
        if self.name.trim().is_empty() {
            return Some(ManifestProblem::NoName);
        }
        match &self.exe {
            Some(exe) if !is_addon_exe(exe) => return Some(ManifestProblem::BadExe),
            None if self.background || self.own_window || !self.views.is_empty() => {
                return Some(ManifestProblem::NeedsExe);
            }
            _ => {}
        }
        let mut seen = Vec::with_capacity(self.views.len());
        for view in &self.views {
            if !is_id(&view.id) || seen.contains(&view.id.as_str()) {
                return Some(ManifestProblem::BadViewId(view.id.clone()));
            }
            seen.push(view.id.as_str());
        }
        None
    }

    /// Whether this build can run the add-on (module doc, Compatibility is one number).
    pub fn standing(&self) -> Standing {
        let unknown = self.capabilities.contains(&Capability::Unknown)
            || self.views.iter().any(|view| view.kind == ViewKind::Unknown);
        if !speaks(self.contract) {
            Standing::NeedsUpdate
        } else if unknown {
            Standing::NeedsNewerBase
        } else {
            Standing::Usable
        }
    }

    /// The add-on's name in the language `tag`.
    pub fn name_in(&self, tag: &str) -> &str {
        self.words(tag).and_then(|words| words.name.as_deref()).unwrap_or(&self.name)
    }

    /// The title of the page `view` in the language `tag`; `None` for a view that is no page.
    pub fn title_in(&self, view: &str, tag: &str) -> Option<&str> {
        let ViewKind::Page { title, .. } = &self.view(view)?.kind else { return None };
        let told = self.words(tag).and_then(|words| words.titles.get(view));
        Some(told.unwrap_or(title))
    }

    /// The label of the kind of target `target` in the language `tag`.
    pub fn label_in(&self, target: &str, tag: &str) -> Option<&str> {
        let declared = self.targets().find(|declared| declared.id == target)?;
        let told = self.words(tag).and_then(|words| words.labels.get(target));
        Some(told.unwrap_or(&declared.label))
    }

    /// What the add-on is for in the language `tag`; empty when it does not say.
    pub fn description_in(&self, tag: &str) -> &str {
        let told = self.words(tag).and_then(|words| words.description.as_deref());
        told.unwrap_or(&self.description)
    }

    /// Everything the add-on may do in the language `tag`, in the kinds' order (module doc). A kind
    /// without a rule is one the add-on's `hosts` or `background` say and its `permissions` do not.
    pub fn rules(&self, tag: &str) -> Vec<(PermissionKind, Option<&str>)> {
        let words = self.words(tag);
        let told = |permission: &'_ Permission| {
            words.and_then(|words| words.rules.get(permission.kind.key())).map(String::as_str)
        };
        let mut rules: Vec<(PermissionKind, Option<&str>)> = self
            .permissions
            .iter()
            .map(|permission| {
                (permission.kind, Some(told(permission).unwrap_or(permission.rule.as_str())))
            })
            .collect();
        for (is_so, kind) in [
            (self.hosts != Hosts::Nowhere, PermissionKind::Network),
            (self.background, PermissionKind::Background),
        ] {
            if is_so && !rules.iter().any(|(declared, _)| *declared == kind) {
                rules.push((kind, None));
            }
        }
        rules.sort_by_key(|(kind, _)| *kind);
        rules
    }

    fn words(&self, tag: &str) -> Option<&ManifestWords> {
        self.translations.get(tag)
    }

    /// The declared view with `id`.
    pub fn view(&self, id: &str) -> Option<&ViewDecl> {
        self.views.iter().find(|view| view.id == id)
    }

    /// The kinds of target the add-on offers; empty without the `target` capability.
    pub fn targets(&self) -> impl Iterator<Item = &TargetDecl> {
        self.capabilities.iter().flat_map(|capability| match capability {
            Capability::Target { targets } => targets.as_slice(),
            Capability::Unknown => &[],
        })
    }
}

#[cfg(test)]
#[path = "manifest_tests.rs"]
mod tests;

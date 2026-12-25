//! Backspin Cloud for the threads that serve the app ([`CloudPlaces`]): the way to a clip's copy
//! for a stream, a Bring back or a delete. What the control thread knows of the account reaches
//! them through [`Standing`].
//!
//! A clip of another account than the one signed in is not reached: its id says nothing to this
//! one's service, and its copy stays in the sidecar for the day the user signs in there again.

use std::sync::{Arc, Mutex, PoisonError};

use bsp_addon_kit::copies::own::Own;
use bsp_addon_kit::copies::{Place, Words};
use bsp_cloud::source::StreamState;
use bsp_cloud::target::Target;
use bsp_cloud::{CloudCopy, TargetId};
use bsp_model::addon::AddonId;
use bsp_store::library::ClipEntry;

use crate::addon::{BACKSPIN_CLOUD, LABEL, WORDS, addon_id};
use crate::share::{Quality, Shares};
use crate::target::{CloudTarget, Ways};

const SIGN_IN: &str = "Sign in to Backspin Cloud in the settings to use this clip.";

/// What the control thread knows, for the other threads.
#[derive(Clone, Debug, Default)]
pub(crate) struct Standing {
    /// The account the copies are looked for under (`crate::settings`).
    pub(crate) account: Option<TargetId>,
    /// Signed in and a plan runs: clips can go up.
    pub(crate) takes_clips: bool,
    /// The plan includes links to clips.
    pub(crate) can_share: bool,
    /// What a link plays unless the user picks the other quality.
    pub(crate) link_quality: Quality,
}

/// Backspin Cloud for the threads that serve the app (module doc).
pub(crate) struct CloudPlaces {
    ways: Ways,
    standing: Arc<Mutex<Standing>>,
    shares: Arc<Shares>,
}

impl CloudPlaces {
    pub(crate) fn new(ways: Ways, standing: Arc<Mutex<Standing>>, shares: Arc<Shares>) -> Self {
        Self { ways, standing, shares }
    }

    fn standing(&self) -> Standing {
        self.standing.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Place for CloudPlaces {
    fn addon(&self) -> AddonId {
        addon_id()
    }

    fn words(&self) -> &'static Words {
        &WORDS
    }

    fn takes_clips(&self) -> Option<String> {
        self.standing().takes_clips.then(|| LABEL.to_owned())
    }

    fn may_delete(&self) -> bool {
        true
    }

    /// The copy of the account signed in, or else one of another account, which [`Self::reach`]
    /// then names.
    fn copy_of(&self, entry: &ClipEntry) -> Option<CloudCopy> {
        let account = self.standing().account;
        let own = |copy: &CloudCopy| Some(&copy.target) == account.as_ref();
        let copies = || CloudCopy::all_of(&entry.sidecar, BACKSPIN_CLOUD);
        copies().find(own).or_else(|| copies().next())
    }

    fn current_copy(&self, entry: &ClipEntry) -> Result<Option<CloudCopy>, String> {
        let account = self.standing().account.filter(|_| self.ways.tokens.is_signed_in());
        let account = account.ok_or_else(|| SIGN_IN.to_owned())?;
        Ok(CloudCopy::on_addon(&entry.sidecar, BACKSPIN_CLOUD, &account))
    }

    fn reach(&self, copy: &CloudCopy) -> Result<Arc<dyn Target>, String> {
        if !self.ways.tokens.is_signed_in() {
            return Err(SIGN_IN.to_owned());
        }
        if self.standing().account.as_ref() != Some(&copy.target) {
            return Err("This clip is in another Backspin Cloud account.".to_owned());
        }
        Ok(Arc::new(CloudTarget::new(self.ways.clone())))
    }

    fn own(&self) -> Option<&dyn Own> {
        Some(self.shares.as_ref())
    }

    fn ended(&self, state: StreamState) -> Option<&'static str> {
        match state {
            StreamState::Ready | StreamState::Buffering => None,
            StreamState::Lost => {
                Some("Backspin Cloud cannot be reached. Check the connection and try again.")
            }
            StreamState::Replaced => {
                Some("This clip was replaced in Backspin Cloud and cannot be played from there.")
            }
            StreamState::Gone => Some("This clip is no longer in Backspin Cloud."),
            StreamState::Refused => {
                Some("Backspin Cloud did not give the clip. Look at its page in the settings.")
            }
            StreamState::CacheFailed => {
                Some("The folder for clips that play from the cloud could not be written.")
            }
        }
    }
}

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
use bsp_i18n::{Kept, Text, kept, text};
use bsp_model::addon::AddonId;
use bsp_store::library::ClipEntry;

use crate::addon::{BACKSPIN_CLOUD, LABEL, WORDS, addon_id};
use crate::share::{Quality, Shares};
use crate::target::{CloudTarget, Ways};

const SIGN_IN: Text = text!("place.sign_in");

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

    fn current_copy(&self, entry: &ClipEntry) -> Result<Option<CloudCopy>, Kept> {
        let account = self.standing().account.filter(|_| self.ways.tokens.is_signed_in());
        let account = account.ok_or(SIGN_IN)?;
        Ok(CloudCopy::on_addon(&entry.sidecar, BACKSPIN_CLOUD, &account))
    }

    fn reach(&self, copy: &CloudCopy) -> Result<Arc<dyn Target>, Kept> {
        if !self.ways.tokens.is_signed_in() {
            return Err(SIGN_IN.into());
        }
        if self.standing().account.as_ref() != Some(&copy.target) {
            return Err(kept!("place.other_account"));
        }
        Ok(Arc::new(CloudTarget::new(self.ways.clone())))
    }

    fn own(&self) -> Option<&dyn Own> {
        Some(self.shares.as_ref())
    }

    fn ended(&self, state: StreamState) -> Option<Text> {
        match state {
            StreamState::Ready | StreamState::Buffering => None,
            StreamState::Lost => Some(text!("stream.lost")),
            StreamState::Replaced => Some(text!("stream.replaced")),
            StreamState::Gone => Some(text!("stream.gone")),
            StreamState::Refused => Some(text!("stream.refused")),
            StreamState::CacheFailed => Some(text!("stream.cache_failed")),
        }
    }
}

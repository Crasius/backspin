//! An add-on's place as an end of a move ([`PlaceEnd`], `crate::carry`): the same place its own loop
//! sends clips to and the app plays them from.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use backspin_contract::storage::Target as Said;
use bsp_cloud::CloudCopy;
use bsp_cloud::target::Target;
use bsp_cloud::wait::StopSignal;
use bsp_i18n::{Kept, text};
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_store::library::ClipEntry;
use bsp_store::library::clip_move::order::Pin;

use super::links::{LinkFiles, stays_in_use};
use super::place::{Reach, Reached, Way};
use crate::beside::StaysInUse;
use crate::carry::ends::{End, Takes};
use crate::claims::Claim;
use crate::copies::clip::Site;
use crate::copies::{Files, Place as _};

/// Clips that go to a bucket at once at most (our own): small ones need more than there are
/// connections, for most of a clip's time passes between its calls.
pub(crate) const TO_A_BUCKET: usize = 192;
/// The same for a service that signs addresses (our own): ours lets 64 uploads of an account be open
/// \[docs\], and another PC of the user's may send too.
const TO_A_SERVICE: usize = 32;
/// The same for a folder in the network (our own): more files at once make its drive seek.
const TO_A_FOLDER: usize = 8;

pub(super) struct PlaceEnd {
    way: Way,
    place: Reached,
    files: Files,
    site: Arc<Site>,
    /// The files of its public links.
    links: Arc<LinkFiles>,
}

impl PlaceEnd {
    pub(super) fn new(way: Way, site: Arc<Site>, links: Arc<LinkFiles>) -> Self {
        let files = Files::new(&site.paths, &way.id);
        Self { place: Reached::new(way.clone()), way, files, site, links }
    }
}

impl End for PlaceEnd {
    fn addon(&self) -> AddonId {
        self.way.id.clone()
    }

    fn name(&self) -> String {
        (self.way.title)()
    }

    fn gives(&self, leave: bool) -> Result<(), Kept> {
        let standing = self.way.standing();
        if let Some(why) = standing.why_not() {
            return Err(why);
        }
        match standing.can_delete() {
            Some(false) if leave => Err(self.place.words().no_delete()),
            None if leave => Err(text!("storage.testing").into()),
            _ => Ok(()),
        }
    }

    fn pin(&self) -> Result<Pin, Kept> {
        let (id, reach) = self.way.named()?;
        Ok(Pin { target: id.as_str().to_owned(), place: reach.target().place() })
    }

    fn meets(&self, folder: &Path) -> Result<bool, Kept> {
        self.way.reach()?.target().meets(folder).map_err(|error| error.what)
    }

    /// What lies at a service counts for the user's storage and has to belong to a clip.
    fn words(&self) -> Option<Arc<dyn Target>> {
        let (_, reach) = self.way.named().ok()?;
        (!matches!(reach, Reach::Signed(_))).then(|| reach.into_target())
    }

    fn takes(&self) -> Result<Takes, Kept> {
        let (label, checksum) = {
            let standing = self.way.standing();
            if let Some(why) = standing.takes_none() {
                return Err(why);
            }
            let check = standing.memory.check();
            (standing.said.name.clone(), check.is_some_and(|check| check.stores_crc64nvme))
        };
        let (id, reach) = self.way.named()?;
        Ok(Takes { target: reach.into_target(), id, label, checksum })
    }

    fn copy_of(&self, entry: &ClipEntry) -> Result<Option<CloudCopy>, Kept> {
        self.place.current_copy(entry)
    }

    fn reach(&self, copy: &CloudCopy) -> Result<Arc<dyn Target>, Kept> {
        self.place.reach(copy)
    }

    fn keeps(&self, entry: &ClipEntry) -> Option<Kept> {
        self.place.keeps(entry).map(Into::into)
    }

    fn unshare(&self, clip: ClipId, copy: &CloudCopy) -> Result<(), Kept> {
        self.place.unshare(clip, copy)
    }

    fn stays_in_use(&self) -> Arc<StaysInUse> {
        stays_in_use(&self.way, &self.links)
    }

    fn forget(&self, clip: ClipId) {
        self.site.cache().forget(clip);
    }

    fn journal(&self, clip: ClipId) -> PathBuf {
        self.files.journal_file(clip)
    }

    fn map(&self, clip: ClipId) -> PathBuf {
        self.files.download_file(clip)
    }

    fn at_once(&self) -> usize {
        match self.way.standing().said.target {
            Said::S3(_) => TO_A_BUCKET,
            Said::Folder(_) => TO_A_FOLDER,
            Said::Signed(_) => TO_A_SERVICE,
        }
    }

    fn place_current(&self) {
        self.site.facts.threads.place_current();
    }

    fn claim(&self, clip: ClipId, stop: &StopSignal) -> Option<Claim> {
        self.site.facts.claims.take(clip, stop)
    }
}

//! Which file it is: the recorded one, held against what it holds (`super`, Proof and Deleting), and the
//! same one under another name of the share, such as a mapped drive.

use std::fs::File;
use std::path::Path;

use bsp_i18n::{Text, text};
use bsp_model::units::ByteSize;
use bsp_store::library::{FileIdentity, HeldFile};

use super::errors::problem_of;
use super::files::{self, Going};
use super::{ShareTarget, mark_of};
use crate::target::{Hold, Problem, Recorded, RemoteStat, TargetError};
use crate::transfer::PartPlan;
use crate::verify::{bare_etag, expected_etag, md5_kind};

#[expect(clippy::multiple_inherent_impl, reason = "which file on the share it is")]
impl ShareTarget {
    /// The recorded file `own`, held so that nobody writes to it or takes its name (module doc,
    /// Deleting); [`Problem::Replaced`] when another one has the name.
    pub(super) fn held_as(&self, own: &Recorded, what: Text) -> Result<HeldFile, TargetError> {
        self.held_if(own, what, |_file| true)
    }

    /// The same for a file that `may_be` it, which is asked before any of it is read back.
    pub(super) fn held_if(
        &self,
        own: &Recorded,
        what: Text,
        may_be: impl Fn(&File) -> bool,
    ) -> Result<HeldFile, TargetError> {
        let path = self.path_of(&own.object)?;
        let failed = |error| self.failed(&error, what);
        let held = HeldFile::open(&path).map_err(failed)?;
        let len = held.file().metadata().map_err(failed)?.len();
        let may_be = len == own.stat.size.as_bytes() && may_be(held.file());
        let version = files::version_of(held.file()).filter(|_| may_be);
        let is_known = version.is_some() && version == own.stat.version;
        let is_it =
            is_known || may_be && own.stat.matches(&self.read_back(&path, Some(&own.stat.etag))?);
        if is_it {
            return Ok(held);
        }
        Err(TargetError::of_call(Problem::Replaced, what, text!("s3.replaced")))
    }

    /// What the file at `path` holds, all of it read back past Windows' cache (module doc, Proof),
    /// named the way `etag` is.
    pub(super) fn read_back(
        &self,
        path: &Path,
        etag: Option<&str>,
    ) -> Result<RemoteStat, TargetError> {
        let failed = |error| self.failed(&error, text!("share.read_back"));
        let going = Going { limit: &self.limits.down, is_hung_up: &self.hung_up() };
        let file = File::open(path).map_err(failed)?;
        let version = files::version_of(&file);
        // A copy of an earlier build is named by the MD5s of its parts.
        let is_by_md5 = etag.is_some_and(|etag| md5_kind(&bare_etag(etag)));
        let size = ByteSize::from_bytes(file.metadata().map_err(failed)?.len());
        let plan = PartPlan::cut(size, self.part_size);
        let cut = is_by_md5.then(|| plan.part_size().as_bytes());
        let back = files::read_back(path, cut, &going)
            .map_err(|error| self.stepped(&error, text!("share.read_back")))?;
        let etag = if is_by_md5 {
            expected_etag(&back.parts, plan.is_single())
        } else {
            mark_of(back.crc64nvme)
        };
        let size = ByteSize::from_bytes(back.size);
        Ok(RemoteStat { size, etag, crc64nvme: Some(back.crc64nvme), version, written: None })
    }

    /// The file `own` was recorded of, held, once all of it was read back from the share's disk; `None`
    /// when it is not there or holds something else.
    pub(super) fn proves(&self, own: &Recorded) -> Result<Option<Hold>, TargetError> {
        let what = text!("share.read_back");
        let path = self.path_of(&own.object)?;
        let held = match HeldFile::open(&path).map_err(|error| self.failed(&error, what)) {
            Ok(held) => held,
            Err(error) if error.is(Problem::Missing) => return Ok(None),
            Err(error) => return Err(error),
        };
        let now = self.read_back(&path, Some(&own.stat.etag))?;
        Ok(own.stat.matches(&now).then_some(Hold { file: Some(held) }))
    }

    /// The file at `path`, whatever name leads to it; `None` when there is none.
    pub(super) fn which(&self, path: &Path) -> Result<Option<FileIdentity>, TargetError> {
        match FileIdentity::at(path) {
            Ok(own) => Ok(Some(own)),
            Err(error) if problem_of(&error) == Problem::Missing => Ok(None),
            Err(error) => Err(self.failed(&error, text!("share.read"))),
        }
    }

    /// Whether the folder `one` is `other` or lies in it. False when `other` is not there.
    pub(super) fn lies_in(&self, one: &Path, other: &Path) -> Result<bool, TargetError> {
        let Some(other) = self.which(other)? else { return Ok(false) };
        // A part of the path that nobody may ask about is not the other one for all we know.
        let is_it = |above: &Path| FileIdentity::at(above).is_ok_and(|own| own == other);
        Ok(one.ancestors().any(is_it))
    }
}

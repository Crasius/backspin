//! The files beside the videos of several clips, read from the cloud ([`Files`]): the service signs
//! the addresses of the small ones in one call and leaves the larger ones out; those, the input
//! tracks of long recordings, are read as a video is.

use std::collections::HashMap;

use bsp_cloud::target::{ErrorClass, read_whole};
use bsp_i18n::Kept;

use crate::service::answers::{ObjectAddress, Stored};
use crate::target::{CloudTarget, LARGEST_SMALL};

/// The largest file that is read (our own): the input track of a day.
const LARGEST: u64 = 256 << 20;

/// Files that can be read (module doc).
pub(super) struct Files<'a> {
    target: &'a CloudTarget,
    addresses: HashMap<String, ObjectAddress>,
}

impl<'a> Files<'a> {
    /// Asks for the addresses of the small ones of `wanted`.
    pub(super) fn of<'s>(
        target: &'a CloudTarget,
        wanted: impl Iterator<Item = &'s Stored>,
    ) -> Result<Self, Kept> {
        let small = wanted.filter(|stored| stored.size <= LARGEST_SMALL);
        let ids: Vec<String> = small.map(|stored| stored.id.clone()).collect();
        let addresses = if ids.is_empty() {
            HashMap::new()
        } else {
            target.addresses(&ids).map_err(|error| error.what)?
        };
        Ok(Self { target, addresses })
    }

    /// The bytes of `file`; `None` when there is none, or it is not given out. A large one the store
    /// cannot give is not there; only a line or a service that does not answer is an error.
    pub(super) fn read(&self, file: Option<&Stored>) -> Result<Option<Vec<u8>>, Kept> {
        let Some(file) = file else { return Ok(None) };
        if file.size <= LARGEST_SMALL {
            let Some(address) = self.addresses.get(&file.id) else { return Ok(None) };
            return self.target.fetch(address).map(Some).map_err(|error| error.what);
        }
        match read_whole(self.target, &file.id, LARGEST) {
            Err(error) if matches!(error.class(), ErrorClass::Later | ErrorClass::Refused) => {
                Err(error.what)
            }
            Err(error) => {
                tracing::warn!("A file beside {} is not brought back: {error}", file.name);
                Ok(None)
            }
            read => read.map_err(|error| error.what),
        }
    }
}

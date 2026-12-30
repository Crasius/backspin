//! What each [`Op`](crate::op::Op) answers with, said once for both ends.
//!
//! An answer travels as bytes, so the compiler cannot see whether the host writes what the SDK
//! reads. Here each kind of answer has one name with its type: the host and a test write it with
//! [`Kind::write`], the SDK reads it with [`Kind::read`], and neither encodes an answer by hand.
//!
//! ```
//! use backspin_contract::{Blob, answer};
//!
//! let sent = answer::FILE.write(&Blob(b"[]".to_vec()));
//! assert_eq!(answer::FILE.read(&sent).unwrap().0, b"[]");
//! ```

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::clip::ClipId;
use crate::op::{HttpReply, Media, Offer, Samples};
use crate::point::Gift;
use crate::storage::{Making, Published};
use crate::{Blob, Malformed, decode, encode};

/// One kind of answer.
pub struct Kind<T> {
    write: fn(&T) -> Vec<u8>,
    read: fn(&[u8]) -> Result<T, Malformed>,
}

impl<T> Clone for Kind<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Kind<T> {}

impl<T> Kind<T> {
    pub fn write(self, value: &T) -> Blob {
        Blob((self.write)(value))
    }

    pub fn read(self, sent: &Blob) -> Result<T, Malformed> {
        (self.read)(&sent.0)
    }
}

const fn kind<T: Serialize + DeserializeOwned>() -> Kind<T> {
    Kind { write: encode::<T>, read: decode::<T> }
}

/// `Op::ReadFile`: what is in the file.
pub const FILE: Kind<Blob> = kind();
/// `Op::ListFiles`.
pub const NAMES: Kind<Vec<String>> = kind();
/// `Op::PickFolder`: nothing when the user picked none.
pub const FOLDER: Kind<Option<String>> = kind();
/// `Op::Http`.
pub const REPLY: Kind<HttpReply> = kind();
/// `MediaOp::Compose` and `MediaOp::CopyWithSound`: the clip that was made.
pub const CLIP: Kind<ClipId> = kind();
/// `MediaOp::Portable`: the file that was made.
pub const MEDIA: Kind<Media> = kind();
/// `MediaOp::ReadSound`.
pub const SOUND: Kind<Samples> = kind();

/// `Op::Tell`: whether the user wants it tried again.
pub const AGAIN: Kind<bool> = kind();

/// `StorageOp::Publish`.
pub const PUBLISHED: Kind<Published> = kind();
/// `StorageOp::ClipsOf`: each file that is a clip's, with the clip.
pub const CLIPS_OF: Kind<Vec<(String, ClipId)>> = kind();
/// `StorageOp::BringBack`: how many clips came back.
pub const COUNT: Kind<u32> = kind();

/// On the way of anything that takes long: how much of it is done, 0 to 1.
pub const PART: Kind<f32> = kind();
/// On the way of `StorageOp::Publish`.
pub const MAKING: Kind<Making> = kind();
/// On the way of `Op::Offer`: it is there to fetch now.
pub const OFFER: Kind<Offer> = kind();
/// On the way of `Op::Point`: everything that is given to it now.
pub const GIFTS: Kind<Vec<Gift>> = kind();
/// On the way of `RecorderOp::Record`: it records now.
pub const RECORDS: Kind<bool> = kind();

/// The answer of whatever has nothing to say but that it is done.
pub fn nothing() -> Blob {
    Blob::default()
}

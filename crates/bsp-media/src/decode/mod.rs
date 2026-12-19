//! The crate's one decoder, for the sound: AAC through symphonia ([`AudioDecoder`]), off the UI
//! thread (rule `ui`, Player and editor). No video decoder lives here: every video frame is
//! decoded by the graphics card through its vendor's SDK (`bsp-decode`), and [`Frame`] is
//! the picture it hands over.

mod audio;
pub(crate) mod frame;

pub use audio::AudioDecoder;
pub use frame::{Frame, Plane, PlaneRef};

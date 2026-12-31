//! The network: requests ([`http`]) and where the user said yes to them ([`places`]), a sign-in at a
//! service ([`sign_in`]), a clip for another device at home ([`offer`]), and the newer versions of our
//! add-ons ([`updates`]).

pub(crate) mod http;
pub(crate) mod offer;
pub(crate) mod places;
pub(crate) mod sign_in;
pub(crate) mod updates;

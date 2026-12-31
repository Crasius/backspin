//! The network: requests ([`http`]) and where the user said yes to them ([`places`]), a sign-in at a
//! service ([`sign_in`]), and a clip for another device at home ([`offer`]).

pub(crate) mod http;
pub(crate) mod offer;
pub(crate) mod places;
pub(crate) mod sign_in;

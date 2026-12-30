//! What the card answers later, looked at and never waited for: the slots of results that are read
//! back ([`pending`]), the things its passes still read ([`reads`]) and the time a pass took
//! ([`timer`]).

pub(crate) mod pending;
pub(crate) mod reads;
pub(crate) mod timer;

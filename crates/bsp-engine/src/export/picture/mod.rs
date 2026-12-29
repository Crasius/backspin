//! What happens to a decoded frame before it is encoded: it is copied into memory and blended with
//! the layers add-ons draw over it ([`blend`], [`layers`]), and made smaller ([`scale`]).

pub(crate) mod blend;
pub(crate) mod layers;
pub(crate) mod scale;

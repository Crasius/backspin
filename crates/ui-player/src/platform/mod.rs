//! The player's only `unsafe` code (RS-DONT-03): the glow calls of the YUV renderer. The
//! decoder's own calls live in bsp-decode.

pub(crate) mod gl;

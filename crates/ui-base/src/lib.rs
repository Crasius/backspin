//! The app's window and what runs behind its views, on the `ui-theme` theme. `ui-theme` holds what
//! egui code needs without a window (the theme, text, zoom, keys, the pointer rules, the toasts'
//! model, the caption facts) and `ui-widgets` builds the atoms on it; this crate adds what only the
//! app's own process has: its window through `eframe`, its worker threads and its caches. `bsp-app`
//! and the `ui-*` feature crates use all three. Nothing here talks to the recorder, the library on
//! disk or any service: data comes in, pixels and responses go out.
//!
//! # What lives where
//!
//! - [`platform`]: the Windows glue. The integrated caption (the title row is the Windows
//!   caption, with its own caption buttons, `WM_NCHITTEST` answered from the rects the row
//!   published last frame, and Snap Layouts; it writes `ui-theme`'s caption facts every pass),
//!   window placement restore, start without activation (UI-11), the system's reduced-motion
//!   and text-scale settings, the shell's pickers and Explorer, and the counting global
//!   allocator. All `unsafe` lives under `platform/`.
//! - [`runtime`]: background work on std threads ([`runtime::Background`], [`runtime::Task`]),
//!   [`runtime::Load`] and [`runtime::Live`], the memory caches ([`runtime::BoundedCache`],
//!   [`runtime::TextureMemory`], [`runtime::Holder`]) and the disk tier ([`runtime::ColdTier`]).
//! - [`frame_stats`]: the Ctrl+Shift+F overlay against the 165 Hz and 240 Hz budgets; a tool for
//!   developers, in English in every language.
//!
//! # Cache policy
//!
//! A cache earns its bytes by how often its entries are asked for again times what a miss costs
//! then (UM-01). Budgets are our numbers; revisit rates and miss costs are our estimates until a
//! release build measures them. Hot is memory, cold is the disk tier ([`runtime::ColdTier`], one
//! budget for every kind, least recently used first). A crate that adds a cache adds its row here
//! and counts its bytes under a [`runtime::Holder`], so the frame stats overlay shows them.
//!
//! | Cache | Holds | Revisit | Miss costs | Budget | Goes when | Tier |
//! |---|---|---|---|---|---|---|
//! | galleys ([`ui_theme::text::line`]) | laid-out single lines drawn every frame: row titles, times, counts | every frame the line shows | one layout, microseconds per line | two passes: the lines drawn in this pass and the last | not drawn for a whole pass; all of them when egui rebuilds the font atlas (UR-01) | hot |
//! | textures ([`runtime::TextureMemory`], one per store) | decoded thumbnails and strips as GPU textures | while on screen | a decode in the background, from the cold tier when it holds the file | set by each store | unseen for [`runtime::UNSEEN_TEXTURE_SECONDS`]; never one the last frame drew (US-05) | hot; the encoded image is cold |
//! | bounded ([`runtime::BoundedCache`], one per owner) | derived values weighed in bytes | set by each owner | set by each owner | set by each owner | least recently used beyond the budget; an entry over half the budget is not kept | hot |
//! | cold tier ([`runtime::ColdTier`]) | encoded derived results: thumbnails, timeline strips, waveform peaks | after a restart, on scrolling back | decoding or analysing the clip again, background | [`runtime::COLD_BUDGET_BYTES`] for all kinds | least recently used by file time, at start and after each write; another version or a damaged file at once | cold |
//! | font atlas (egui's) | rasterised glyphs | every frame | a rasterisation | egui's | egui rebuilds it at a new zoom or when it is full | GPU |

pub mod frame_stats;
pub mod platform;
pub mod runtime;

bsp_i18n::catalog!("en", "de", "es");

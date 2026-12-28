//! The Clips page, on the sheet of the app's frame: a head with the title, the search and one
//! Favourites scope toggle, then one virtualised grid of 16:9 clip cards grouped by local day,
//! newest first. A card shows its picture with the event markers as ticks, its title and one meta
//! line ("THE FINALS, 0:31, 22:38"); while the pointer rests on it a muted preview plays with a
//! scrub line and the time, and two quick actions (Favourite, More) sit on its picture. A click or
//! Enter opens the clip in the editor, which the app shows as the full view; the More menu renames,
//! shows, copies the path of and deletes it. A clip that cannot play is greyed, says why and where,
//! and offers its folder. Without cards the page shows the empty library (the hotkey, the length a
//! save keeps, the folder and Change folder), no favourites or no match, each with its way on.
//!
//! # Model and view
//!
//! The page is split in two: [`logic`] is the model, plain data and pure functions with no egui in
//! them (the library as scanned, the user's edits on top, filters, search, days and the words cards
//! show), so its rules are tested without a `Context`. [`ui`] draws from it and records what the
//! user did: [`View`] carries what one frame borrows from the app (the background pool, the toasts,
//! the settings it shows) and collects the [`Action`]s the app carries out after the frame (open a
//! clip, show it in Explorer, copy its path, open a settings section, load a clip ahead).
//! [`Library`] owns both and is the page the app shell holds.
//!
//! The library's own writes stay inside the page, because the optimistic state lives here: a
//! favourite, a rename or a delete shows at once, dimmed while its write runs, and reverts with a
//! notice when the write fails. Each write is stamped with a write epoch, and a scan that started
//! before the write finished never undoes it (UW-05, [`logic::Model`]). The page still reports
//! each change as an action, so the app can update what else shows the clip. Clips that change
//! elsewhere come in one at a time, without a scan: [`Library::add_saved`] for the recorder's
//! saved clip, [`Library::put`] and [`Library::remove`] for the editor's.
//!
//! # Threads
//!
//! Nothing here blocks the UI thread (RS-DONT-06). Every disk touch runs on the app's
//! [`ui_base::runtime::Background`] pool, below normal priority: the scan
//! (`bsp_store::library::scan`, one at a time; a refresh asked for while one runs follows it), the
//! user's writes (one at a time in the order given, so two quick edits of one clip land in that
//! order), and the thumbnail jobs (at most [`thumbs::JOBS`] at once, one picture each, the backfill
//! of older clips' pictures counted among them, so a scan or a write waits behind two pictures at
//! most). A finished job wakes the UI once after its result is stored (UR-05); an idle library asks
//! for no frame.
//!
//! # Caches
//!
//! Thumbnails come in two tiers ([`thumbs`]) over the picture each clip keeps beside its video,
//! and the derived views in one:
//!
//! | Cache | Holds | Revisit | Miss costs | Budget (our own) | Goes when | Tier |
//! |---|---|---|---|---|---|---|
//! | thumbnail textures ([`thumbs::ThumbStore`], holder `library thumbnails`) | one GPU texture per clip, at the width the card needs | every frame the card shows; scrolling back | a read and a JPEG decode of the clip's stored picture (milliseconds) | [`thumbs::MEMORY_BUDGET`] 128 MiB: about 100 cards at 2x | unseen for `UNSEEN_TEXTURE_SECONDS`, then the least recently drawn beyond the budget; never one the last frame drew (US-05) | hot |
//! | stored pictures (`bsp_store::library::picture`, `<stem>.jpg` beside the clip) | the picture the recorder made at save, or the app once for an older clip | after a restart, and for every texture that left memory | an AV1 keyframe decode, a JPEG encode and a write, once per clip | one file of up to about 60 KB per clip, part of the clip | with the clip (rename, delete) | the clip's own file |
//! | thumbnail files (`bsp_store::cache::DiskCache` in `AppPaths::thumbs_dir`) | the same pictures, only for clips whose folder takes no file | as the stored pictures | as the stored pictures | `bsp_store::cache::THUMBS_LIMIT` 512 MiB | least recently used | cold |
//! | derived view ([`logic::derived::Derived`]) | the filtered order, the day sections, each clip's title, meta line and search text | every frame | one pass over the library | one copy, about 200 bytes per clip | the library, the filter, the day or the language changes | hot |
//!
//! Keys name the clip's own content (US-09): its id plus the video's size and modified time, the
//! moment the picture shows and the width bucket, so a rename or a favourite reloads nothing and
//! a re-encoded file or a new in point never serves a stale picture (the stored picture carries
//! the same moment and size as its stamp).
//!
//! # Seams
//!
//! - The pictures: a [`PictureSource`], `bsp_decode::stills::thumbnail` in [`Sources::on_disk`], called
//!   only for a clip without its stored picture; tests pass synthetic pictures and count them.
//! - The writes: [`Writes`] (on disk: [`DiskWrites`], `bsp_store`'s atomic operations); tests pass
//!   writes that block or fail, so pending and reverted states are checked without a real delete.
//! - The hover preview: [`HoverPreview`], where a muted `ui_player::Player` plays inside the
//!   card's picture once the pointer rested on it and tells the moment it shows; without one the
//!   card shows its thumbnail.
//! - Why a clip cannot play: [`Unplayable`], the decoder's error in the user's words.
//! - Clips on a copy elsewhere: [`Copies`], what the app's add-ons say about a clip in plain words;
//!   the page marks, filters and offers from it and hands the user's picks back as
//!   [`Action::Addon`].
#![forbid(unsafe_code)]

pub mod logic;
mod page;
mod shelf;
mod sources;
pub mod thumbs;
pub mod ui;

bsp_i18n::catalog!("en", "de", "es");

pub use page::Library;
pub use sources::{DiskWrites, PictureSource, Sources, Unplayable, Writes};
pub use ui::{
    Action, AddonAsk, Answer, Confirm, Copies, DELETE_REMOTE, DrawnCard, Group, HEAD_DRAG_ROOM,
    HoverPreview, Live, Offer, Panes, Played, RailDrawn, SettingsSection, SharedClip, Upload,
    Variant, View, portrait, upload_icon,
};

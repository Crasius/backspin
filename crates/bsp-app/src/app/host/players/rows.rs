//! The rows of pictures of the clips on a page, made as those of the clip viewer are.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};

use backspin_contract::clip::ClipId;
use bsp_store::library::ClipEntry;
use egui::Context;
use ui_editor::strips::{self, Made, Stores, StripKey, Strips};
use ui_view::Strip;

use super::super::library_id;
use crate::app::App;

/// The rows, and what makes them.
pub(super) struct Rows {
    strips: Strips,
    stores: Stores,
    /// The clips of this frame, and what is made for each.
    asked: Vec<ClipId>,
    keys: HashMap<ClipId, StripKey>,
    tick: (u64, f64),
    send: Sender<Made>,
    came: Receiver<Made>,
}

impl Rows {
    pub(super) fn new(stores: Stores) -> Self {
        let (send, came) = mpsc::channel();
        let (strips, asked, keys) = (Strips::default(), Vec::new(), HashMap::new());
        Self { strips, stores, asked, keys, tick: (0, 0.0), send, came }
    }

    pub(super) fn of(&mut self, clip: ClipId) -> Strip {
        self.asked.push(clip);
        let own = self.keys.get(&clip).and_then(|key| self.strips.drawn(key, self.tick));
        own.map(|own| Strip { cells: own.cells.clone(), aspect: own.aspect }).unwrap_or_default()
    }

    /// Lets the pictures go; those that are drawn next are made anew.
    pub(super) fn clear(&mut self) {
        self.strips.clear();
    }

    /// How many it holds.
    #[cfg(test)]
    pub(super) fn held(&self) -> usize {
        self.strips.held()
    }

    /// Takes the pictures that came since the last frame.
    pub(super) fn begin(&mut self, ctx: &Context) {
        self.tick = (ctx.cumulative_pass_nr(), ctx.input(|input| input.time));
        while let Ok(made) = self.came.try_recv() {
            self.strips.arrived(ctx, made, self.tick);
        }
    }

    /// Has the rows of this frame's clips made, and lets the others go.
    pub(super) fn end(app: &mut App, ctx: &Context) {
        let own = &mut app.players.rows;
        own.keys.clear();
        let entry = |clip| Some((clip, app.library.entry(library_id(clip)?)?));
        let mut asked: Vec<_> = own.asked.drain(..).filter_map(entry).collect();
        asked.sort_by_key(|(clip, _)| *clip);
        asked.dedup_by_key(|(clip, _)| *clip);
        let size = |(_, entry): &(ClipId, &ClipEntry)| {
            [entry.sidecar.video.width, entry.sidecar.video.height]
        };
        let sizes: Vec<_> = asked.iter().map(size).collect();
        let height = strips::height_of_all(&sizes, ctx.pixels_per_point());
        for (clip, entry) in asked {
            let (key, send) = (StripKey::of(entry, height), own.send.clone());
            own.keys.insert(clip, key);
            // Nobody listens once the app is gone.
            let deliver = move |made| drop(send.send(made));
            let from = (&own.stores, app.library.is_here(entry.id), None);
            let spawner = app.background.spawner();
            own.strips.want(key, &entry.video_path, (&spawner, deliver), from);
        }
        let keys: Vec<StripKey> = own.keys.values().copied().collect();
        own.strips.keep_only(&keys, own.tick);
    }
}

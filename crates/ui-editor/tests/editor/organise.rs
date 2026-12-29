//! The add-on for collections and tags at work beside the player (`bsp_addon_stage`), over the clips
//! in the rig's folder: what it writes into the open clip's file comes back to the stage as the
//! library reads it.

use backspin_contract::clip::Time;
use bsp_addon_stage::Stage;
use bsp_model::clip::Sidecar;
use bsp_model::collection::CollectionId;
use bsp_store::AppPaths;
use bsp_store::library;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_editor::Editor;

use crate::file::{ClipFilter, Collections};
use crate::fixture;
use crate::rig::Rig;

#[expect(clippy::multiple_inherent_impl, reason = "the add-on's part of the rig stands beside it")]
impl Rig {
    /// Brings the add-on, with the collections `held` in the user's file.
    pub fn organise(&mut self, held: &Collections) {
        let root = self.dir.path();
        let paths = AppPaths::new(root.join("config"), root.join("local"), root.to_path_buf());
        held.save(&paths);
        let stage = Stage::new(paths, Time(fixture::NOW.as_unix_millis()));
        let stage = stage.with::<organise::TheAddon>("organise", "Collections and tags", "stack");
        let shell = self.harness.state_mut();
        shell.added = Some(stage.places());
        shell.stage = Some(stage);
        self.settle_tree("what the add-on shows", |tree| {
            tree.query_by_label("Collections").is_some()
        });
    }

    /// Changes the open clip's file, as before the stage read it.
    fn rewrite(&mut self, change: impl FnOnce(&mut Sidecar)) {
        let entry = library::update_sidecar(self.shell().editor().clip().unwrap(), change);
        self.editor().follow(&entry.unwrap());
    }
}

/// The start of a frame: the open clip as the add-on left its file.
pub fn follow(places: &ui_view::Places, editor: &mut Editor) {
    assert_eq!(places.take_failed(), []);
    let has_changed = places.take_changed_clips().is_some();
    if let Some(clip) = editor.clip().filter(|_| has_changed) {
        let entry = library::read_entry(&clip.video_path).unwrap();
        editor.follow(&entry);
    }
}

/// Show the assigned chips, quick suggestions, manual folders and a matching rule together.
pub fn with_organization(rig: &mut Rig) {
    let mut tree = Collections::new();
    let highlights: CollectionId = tree.create("Highlights", None);
    tree.create("Clutch plays", None);
    tree.create("Weekly picks", None);
    let auto = tree.create("CS2 rounds", None);
    let game = rig.shell().editor().clip().unwrap().sidecar.game.clone();
    tree.get_mut(auto).set_filter(ClipFilter { games: vec![game], ..ClipFilter::default() });
    let other = fixture::clip_entry(rig.dir.path(), "Another round", 0x77);
    let tags = ["clutch", "headshot", "entry"].map(str::to_owned);
    library::update_sidecar(&other, |sidecar| sidecar.tags = tags.into()).unwrap();
    rig.rewrite(|sidecar| sidecar.collections.push(highlights));
    rig.organise(&tree);
    rig.harness.run_steps(3);
    let automatic = rig.harness.get_by_role_and_label(Role::CheckBox, "CS2 rounds");
    assert!(automatic.accesskit_node().is_disabled());
    assert!(rig.harness.query_by_role_and_label(Role::Button, "+ clutch").is_some());
}

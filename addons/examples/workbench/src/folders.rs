//! Folders in folders, to pick, rename, delete and move.
//! Shows `item` with its `menu`, `walk`, `renaming`, and `drags` that `refuses` a bad place.

use backspin::prelude::*;

use crate::lists::{Selection, insert_beside, is_carried};
use crate::page_intro;

#[derive(Clone, Debug)]
pub struct Folder {
    id: String,
    name: String,
    /// The id of the folder it lies in; `None` at the top level.
    parent: Option<String>,
    clip_count: u32,
    starts_closed: bool,
}

fn first_folders() -> Vec<Folder> {
    vec![
        folder("highlights", "Highlights", None, 24),
        folder("aces", "Aces", Some("highlights"), 9),
        folder("clutches", "Clutches", Some("highlights"), 11),
        folder("flicks", "Flicks", Some("highlights"), 4),
        Folder { starts_closed: true, ..folder("matches", "Matches", None, 18) },
        folder("ranked", "Ranked", Some("matches"), 12),
        folder("scrims", "Scrims", Some("matches"), 6),
        folder("archive", "Archive", None, 31),
    ]
}

fn folder(id: &str, name: &str, parent: Option<&str>, clip_count: u32) -> Folder {
    Folder {
        id: id.to_owned(),
        name: name.to_owned(),
        parent: parent.map(str::to_owned),
        clip_count,
        starts_closed: false,
    }
}

/// The tree of folders, and a line about what was done last.
#[component]
pub struct ClipFolders {
    #[default(first_folders())]
    folders: State<Vec<Folder>>,
    #[default(Selection::only("highlights"))]
    selection: State<Selection>,
    /// The id of the folder that is being renamed.
    renaming: State<Option<String>>,
    note: State<Option<String>>,
}

impl Component for ClipFolders {
    fn view(&self) -> View {
        let intro = page_intro(
            "Clip Folders",
            "Organise nested clip folders with keyboard arrows, inline rename and drag-and-drop.",
        );
        let note = self.note.get().map(|note| small(note).muted());
        scroll(
            column((intro, self.toolbar(), self.folder_tree(), note))
                .gap(Space::Medium)
                .pad(Space::Large),
        )
    }
}

impl ClipFolders {
    fn toolbar(&self) -> View {
        let picked_count = self.selection.get().ids.len();
        let help =
            "· Click, Ctrl+click, Shift+click, right-click menu, F2 to rename, drag to move.";
        row((
            small(format!("{picked_count} selected")).strong(),
            small(help).muted().grow(),
            button("New folder").quiet().icon(Icon::PLUS).on_click(Self::add_top_folder),
        ))
        .gap(Space::Small)
        .when(narrow(520.0), Roomed::down)
    }

    fn folder_tree(&self) -> View {
        let folders = self.folders.get();
        walk(Walk::Down, column(self.folder_items(&folders, None)).gap(2.0))
            .pad(Space::Small)
            .corners(Corners::Card)
            .fill(Color::Surface)
            .edge(1.0, Color::Line)
            .takes_items("Move to top level", Self::move_folders_to_top)
            .when(DropOver, |look| look.edge(2.0, Tone::Accent))
    }

    /// An item for each folder that lies in `parent`.
    fn folder_items(&self, folders: &[Folder], parent: Option<&str>) -> Vec<View> {
        folders
            .iter()
            .filter(|folder| folder.parent.as_deref() == parent)
            .map(|folder| self.folder_item(folder, folders))
            .collect()
    }

    fn folder_item(&self, folder: &Folder, folders: &[Folder]) -> View {
        let id = &folder.id;
        let selection = self.selection.get();
        let is_renaming = self.renaming.get().as_ref() == Some(id);
        let folder_icon =
            if folder.starts_closed { Icon::FOLDER_SIMPLE } else { Icon::FOLDER_OPEN };

        let view = item(&folder.name, self.folder_items(folders, Some(id)))
            .icon(folder_icon)
            .trailing(folder.clip_count)
            .selected(selection.contains(id))
            .renaming(is_renaming)
            .on_rename(Self::rename_folder.with(id.clone()))
            .drags(id)
            .drags_with(&selection.ids)
            .takes_items(
                format!("Move into {}", folder.name),
                Self::move_folders_to.with(id.clone()),
            )
            .takes_beside("Move here")
            .refuses(ids_within(folders, id), None, "Cannot move a folder into itself")
            .when(DropOver, |look| {
                look.fill(Color::Tone(Tone::Accent).faded(0.16)).edge(1.5, Tone::Accent)
            })
            .on(Click.alone(), Self::pick_folder.with(id.clone()))
            .on(Click.ctrl(), Self::toggle_folder.with(id.clone()))
            .on(Click.shift(), Self::pick_folders_up_to.with(id.clone()))
            .on(Key::F2, Self::start_renaming.with(id.clone()))
            .menu(folder_menu(id))
            .key(id);
        if folder.starts_closed { view.closed() } else { view }
    }

    fn pick_folder(&self, id: String) {
        self.renaming.set(None);
        self.selection.set(Selection::only(&id));
    }

    fn toggle_folder(&self, id: String) {
        self.selection.update(|selection| selection.toggle(&id));
    }

    fn pick_folders_up_to(&self, id: String) {
        let ids: Vec<String> = self.folders.get().into_iter().map(|folder| folder.id).collect();
        self.selection.update(|selection| selection.extend_to(&id, &ids));
    }

    fn start_renaming(&self, id: String) {
        self.renaming.set(Some(id));
    }

    fn rename_folder(&self, id: String, typed_name: String) {
        self.renaming.set(None);
        let new_name = typed_name.trim();
        if new_name.is_empty() {
            return;
        }
        self.folders.update(|folders| {
            if let Some(renamed) = folders.iter_mut().find(|folder| folder.id == id) {
                new_name.clone_into(&mut renamed.name);
            }
        });
        self.note.set(Some(format!("Renamed folder to \"{new_name}\"")));
    }

    fn add_top_folder(&self) {
        self.add_folder(None);
    }

    fn add_subfolder(&self, parent: String) {
        self.add_folder(Some(&parent));
    }

    fn add_folder(&self, parent: Option<&str>) {
        self.folders.update(|folders| {
            let number = folders.len() + 1;
            let id = format!("folder-{number}");
            let name = format!("New folder {number}");
            folders.push(folder(&id, &name, parent, 0));
        });
    }

    fn delete_folder(&self, id: String) {
        self.folders.update(|folders| {
            let deleted_ids = ids_within(folders, &id);
            folders.retain(|folder| !deleted_ids.contains(&folder.id));
        });
        self.selection.update(|selection| selection.remove(&id));
    }

    fn move_folders_to_top(&self, carried: Carried) {
        self.folders.update(|folders| move_into(folders, &carried, None));
    }

    /// Into the folder they were dropped on, or beside it.
    fn move_folders_to(&self, target_id: String, carried: Carried) {
        self.folders.update(|folders| {
            let is_into_itself =
                carried.all().any(|id| ids_within(folders, id).contains(&target_id));
            if is_into_itself {
                return;
            }
            match carried.spot {
                Spot::On => move_into(folders, &carried, Some(&target_id)),
                Spot::Before | Spot::After => move_beside(folders, &carried, &target_id),
            }
        });
        let moved_count = carried.all().count();
        self.note.set(Some(format!("Moved {moved_count} folder(s)")));
    }
}

fn folder_menu(id: &str) -> [Entry; 4] {
    let id = id.to_owned();
    [
        entry("New subfolder", ClipFolders::add_subfolder.with(id.clone())).icon(Icon::PLUS),
        entry("Rename", ClipFolders::start_renaming.with(id.clone()))
            .icon(Icon::PENCIL_SIMPLE)
            .key("F2"),
        separator(),
        entry("Delete", ClipFolders::delete_folder.with(id)).icon(Icon::TRASH).danger(),
    ]
}

/// The folder's own id and those of all that lie in it, however deep.
fn ids_within(folders: &[Folder], folder_id: &str) -> Vec<String> {
    let mut ids = vec![folder_id.to_owned()];
    for child in folders.iter().filter(|folder| folder.parent.as_deref() == Some(folder_id)) {
        ids.extend(ids_within(folders, &child.id));
    }
    ids
}

fn move_into(folders: &mut [Folder], carried: &Carried, parent: Option<&str>) {
    for folder in folders.iter_mut().filter(|folder| is_carried(carried, &folder.id)) {
        folder.parent = parent.map(str::to_owned);
    }
}

/// Puts the carried folders before or after the target, in the folder the target lies in.
fn move_beside(folders: &mut Vec<Folder>, carried: &Carried, target_id: &str) {
    let target = folders.iter().find(|folder| folder.id == target_id);
    let Some(parent) = target.map(|folder| folder.parent.clone()) else { return };
    let moved_folders = folders
        .extract_if(.., |folder| is_carried(carried, &folder.id))
        .map(|folder| Folder { parent: parent.clone(), ..folder })
        .collect();
    insert_beside(folders, moved_folders, carried.spot, |folder| folder.id == target_id);
}

#[cfg(test)]
mod tests {
    use backspin::contract::view::Spot;
    use backspin::prelude::Click;
    use backspin::test::TestApp;

    use crate::Workbench;

    #[test]
    fn folders_multiselect_rename_menu_and_drag() {
        let mut app = TestApp::<Workbench>::new();
        let mut page = app.page("folders");
        assert!(page.sees("Highlights"));
        assert!(page.sees("Aces"));
        assert!(page.sees("Archive"));
        page.shot("folders");
        page.sized(380.0, 760.0).shot("folders-narrow");

        page.sized(1100.0, 760.0);
        page.by_hand("Aces", Click.alone());
        page.by_hand("Flicks", Click.ctrl());
        assert!(page.sees("2 selected"));
        page.shot("folders-multi");

        page.by_hand("Clutches", Click.shift());
        assert!(page.sees("2 selected"));

        page.renames("Aces", "Top Aces");
        assert!(page.sees("Top Aces"));

        assert!(page.drag("Top Aces", Spot::On, "Archive").is_ok());
        assert!(page.sees("Moved"));

        page.click_in("Archive", "New subfolder");
        assert!(page.sees("New folder"));
    }
}

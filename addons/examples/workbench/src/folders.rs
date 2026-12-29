//! Folders in folders, to pick, rename, delete and move.
//! Shows `item` with its `menu`, `walk`, `renaming`, and `drags` that `refuses` a bad place.

use backspin::prelude::*;

use crate::Workbench;

#[derive(Clone, Debug)]
pub struct Folder {
    pub id: String,
    pub name: String,
    pub parent: Option<String>,
    pub clips: u32,
    pub starts_closed: bool,
}

pub fn initial_folders() -> Vec<Folder> {
    vec![
        Folder {
            id: "highlights".into(),
            name: "Highlights".into(),
            parent: None,
            clips: 24,
            starts_closed: false,
        },
        Folder {
            id: "aces".into(),
            name: "Aces".into(),
            parent: Some("highlights".into()),
            clips: 9,
            starts_closed: false,
        },
        Folder {
            id: "clutches".into(),
            name: "Clutches".into(),
            parent: Some("highlights".into()),
            clips: 11,
            starts_closed: false,
        },
        Folder {
            id: "flicks".into(),
            name: "Flicks".into(),
            parent: Some("highlights".into()),
            clips: 4,
            starts_closed: false,
        },
        Folder {
            id: "matches".into(),
            name: "Matches".into(),
            parent: None,
            clips: 18,
            starts_closed: true,
        },
        Folder {
            id: "ranked".into(),
            name: "Ranked".into(),
            parent: Some("matches".into()),
            clips: 12,
            starts_closed: false,
        },
        Folder {
            id: "scrims".into(),
            name: "Scrims".into(),
            parent: Some("matches".into()),
            clips: 6,
            starts_closed: false,
        },
        Folder {
            id: "archive".into(),
            name: "Archive".into(),
            parent: None,
            clips: 31,
            starts_closed: false,
        },
    ]
}

fn descendants(all: &[Folder], root: &str) -> Vec<String> {
    let mut out = vec![root.to_owned()];
    let mut i = 0;
    while i < out.len() {
        let cur = out[i].clone();
        for f in all {
            if f.parent.as_deref() == Some(cur.as_str()) && !out.contains(&f.id) {
                out.push(f.id.clone());
            }
        }
        i += 1;
    }
    out
}

impl Workbench {
    pub fn folders_page(&self) -> View {
        let all = self.folders.get();
        let picked = self.folders_picked.get();
        let renaming = self.folders_renaming.get();
        let status = self.folders_status.get();

        let roots: Vec<View> = all
            .iter()
            .filter(|f| f.parent.is_none())
            .map(|f| Self::folder_node(f, &all, &picked, renaming.as_deref()))
            .collect();

        let tree = walk(Walk::Down, column(roots).gap(2.0))
            .pad(Space::Small)
            .corners(Corners::Card)
            .fill(Color::Surface)
            .edge(1.0, Color::Line)
            .takes_items("Move to top level", Self::folder_drop_root)
            .when(DropOver, |own| own.edge(2.0, Tone::Accent));

        let info_bar = row((
            small(format!("{} selected", picked.len())).strong(),
            small(
                "· Click, Ctrl+click, Shift+click, right-click menu, F2 to rename, drag to move.",
            )
            .muted()
            .grow(),
            button("New folder").quiet().icon(Icon::PLUS).on_click(Self::folder_add_root),
        ))
        .gap(Space::Small)
        .when(narrow(520.0), Roomed::down);

        scroll(
            column((
                column((
                    title("Clip Folders"),
                    small("Organise nested clip folders with keyboard arrows, inline rename and drag-and-drop.")
                        .muted(),
                ))
                .gap(2.0),
                info_bar,
                tree,
                status.map(|note| small(note).muted()),
            ))
            .gap(Space::Medium)
            .pad(Space::Large),
        )
    }

    fn folder_node(
        folder: &Folder,
        all: &[Folder],
        picked: &[String],
        renaming: Option<&str>,
    ) -> View {
        let children: Vec<View> = all
            .iter()
            .filter(|f| f.parent.as_deref() == Some(folder.id.as_str()))
            .map(|child| Self::folder_node(child, all, picked, renaming))
            .collect();

        let is_picked = picked.contains(&folder.id);
        let is_renaming = renaming == Some(folder.id.as_str());
        let id = folder.id.clone();
        let blocked = descendants(all, &folder.id);

        let mut node = item(&folder.name, children)
            .icon(if folder.starts_closed { Icon::FOLDER_SIMPLE } else { Icon::FOLDER_OPEN })
            .trailing(folder.clips)
            .selected(is_picked)
            .renaming(is_renaming)
            .renamed(Self::folder_commit_rename.with(id.clone()))
            .drags(id.clone())
            .drags_with(picked.to_vec())
            .takes_items(
                format!("Move into {}", folder.name),
                Self::folder_drop_on.with(id.clone()),
            )
            .takes_beside("Move here")
            .refuses(blocked, None, "Cannot move a folder into itself")
            .when(DropOver, |own| {
                own.fill(Color::Tone(Tone::Accent).faded(0.16)).edge(1.5, Tone::Accent)
            })
            .on(Click.alone(), Self::folder_pick.with(id.clone()))
            .on(Click.ctrl(), Self::folder_ctrl_pick.with(id.clone()))
            .on(Click.shift(), Self::folder_shift_pick.with(id.clone()))
            .on(Key::F2, Self::folder_start_rename.with(id.clone()))
            .menu([
                entry("New subfolder", Self::folder_add_child.with(id.clone())).icon(Icon::PLUS),
                entry("Rename", Self::folder_start_rename.with(id.clone()))
                    .icon(Icon::PENCIL_SIMPLE)
                    .key("F2"),
                separator(),
                entry("Delete", Self::folder_delete.with(id.clone())).icon(Icon::TRASH).danger(),
            ])
            .key(id);

        if folder.starts_closed {
            node = node.closed();
        }
        node
    }

    fn folder_pick(&self, id: String) {
        self.folders_renaming.set(None);
        self.folders_picked.set(vec![id.clone()]);
        self.folders_anchor.set(Some(id));
    }

    fn folder_ctrl_pick(&self, id: String) {
        self.folders_picked.update(|picked| {
            if let Some(pos) = picked.iter().position(|x| x == &id) {
                picked.remove(pos);
            } else {
                picked.push(id.clone());
            }
        });
        self.folders_anchor.set(Some(id));
    }

    fn folder_shift_pick(&self, id: String) {
        let all = self.folders.get();
        let anchor = self.folders_anchor.get().unwrap_or_else(|| id.clone());
        let a = all.iter().position(|f| f.id == anchor).unwrap_or(0);
        let b = all.iter().position(|f| f.id == id).unwrap_or(a);
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        let range: Vec<String> = all[lo..=hi].iter().map(|f| f.id.clone()).collect();
        self.folders_picked.set(range);
    }

    fn folder_start_rename(&self, id: String) {
        self.folders_renaming.set(Some(id));
    }

    fn folder_commit_rename(&self, id: String, new_name: String) {
        let clean = new_name.trim().to_owned();
        if !clean.is_empty() {
            self.folders.update(|all| {
                if let Some(f) = all.iter_mut().find(|own| own.id == id) {
                    f.name.clone_from(&clean);
                }
            });
            self.folders_status.set(Some(format!("Renamed folder to \"{clean}\"")));
        }
        self.folders_renaming.set(None);
    }

    fn folder_add_root(&self) {
        self.folder_add(None);
    }

    fn folder_add_child(&self, parent: String) {
        self.folder_add(Some(parent));
    }

    fn folder_add(&self, parent: Option<String>) {
        self.folders.update(|all| {
            let n = all.len() + 1;
            all.push(Folder {
                id: format!("folder-{n}"),
                name: format!("New folder {n}"),
                parent,
                clips: 0,
                starts_closed: false,
            });
        });
    }

    fn folder_delete(&self, id: String) {
        self.folders.update(|all| {
            let drop_ids = descendants(all, &id);
            all.retain(|f| !drop_ids.contains(&f.id));
        });
        self.folders_picked.update(|picked| picked.retain(|x| x != &id));
    }

    fn folder_drop_root(&self, carried: Carried) {
        let moving: Vec<String> = carried.all().map(str::to_owned).collect();
        self.folders.update(|all| {
            for f in all.iter_mut() {
                if moving.contains(&f.id) {
                    f.parent = None;
                }
            }
        });
    }

    fn folder_drop_on(&self, target_id: String, carried: Carried) {
        let moving: Vec<String> = carried.all().map(str::to_owned).collect();
        self.folders.update(|all| {
            if moving.iter().any(|m| descendants(all, m).contains(&target_id)) {
                return;
            }
            let target_parent =
                all.iter().find(|f| f.id == target_id).and_then(|f| f.parent.clone());
            match carried.spot {
                Spot::On => {
                    for f in all.iter_mut() {
                        if moving.contains(&f.id) {
                            f.parent = Some(target_id.clone());
                        }
                    }
                }
                Spot::Before | Spot::After => {
                    let mut pulled = Vec::new();
                    all.retain(|f| {
                        if moving.contains(&f.id) {
                            let mut moved = f.clone();
                            moved.parent.clone_from(&target_parent);
                            pulled.push(moved);
                            false
                        } else {
                            true
                        }
                    });
                    if let Some(pos) = all.iter().position(|f| f.id == target_id) {
                        let at = if carried.spot == Spot::After { pos + 1 } else { pos };
                        for (i, item) in pulled.into_iter().enumerate() {
                            all.insert(at + i, item);
                        }
                    } else {
                        all.extend(pulled);
                    }
                }
            }
        });
        self.folders_status.set(Some(format!("Moved {} folder(s)", moving.len())));
    }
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

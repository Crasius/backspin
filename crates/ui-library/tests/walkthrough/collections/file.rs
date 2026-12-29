//! `collections.json` as the Backspin before the add-ons writes and reads it: what the user had is
//! written here, and what the add-on makes of it is read here.

use bsp_model::collection::CollectionId;
use bsp_model::game::GameId;
use bsp_model::time::WallTime;
use bsp_store::{AppPaths, atomic};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub struct Collections {
    version: u32,
    collections: Vec<Collection>,
}

#[derive(Serialize, Deserialize)]
pub struct Collection {
    id: CollectionId,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<CollectionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    filter: Option<ClipFilter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    used: Option<WallTime>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClipFilter {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub games: Vec<GameId>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<EventRule>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favourite: Option<bool>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventRule {
    pub kind: String,
    pub at_least: u32,
}

impl Collections {
    pub fn new() -> Self {
        Self { version: 1, collections: Vec::new() }
    }

    pub fn create(&mut self, name: &str, parent: Option<CollectionId>) -> CollectionId {
        let id = CollectionId::from_u128(0x100 + self.collections.len() as u128);
        let own = Collection { id, name: name.to_owned(), parent, filter: None, used: None };
        self.collections.push(own);
        id
    }

    pub fn get_mut(&mut self, id: CollectionId) -> &mut Collection {
        self.collections.iter_mut().find(|held| held.id == id).unwrap()
    }

    pub fn save(&self, paths: &AppPaths) {
        atomic::write_json(&paths.config_dir().join("collections.json"), self).unwrap();
    }

    pub fn load(paths: &AppPaths) -> Self {
        let bytes = std::fs::read(paths.config_dir().join("collections.json")).unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    pub fn all(&self) -> &[Collection] {
        &self.collections
    }

    pub fn get(&self, id: CollectionId) -> Option<&Collection> {
        self.collections.iter().find(|held| held.id == id)
    }

    pub fn contains(&self, id: CollectionId) -> bool {
        self.get(id).is_some()
    }

    pub fn children(&self, parent: Option<CollectionId>) -> impl Iterator<Item = &Collection> {
        self.collections.iter().filter(move |held| held.parent == parent)
    }
}

impl Collection {
    pub fn set_filter(&mut self, filter: ClipFilter) {
        self.filter = Some(filter);
    }

    pub fn mark_used(&mut self, at: WallTime) {
        self.used = Some(at);
    }

    pub fn id(&self) -> CollectionId {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn parent(&self) -> Option<CollectionId> {
        self.parent
    }

    pub fn filter(&self) -> Option<&ClipFilter> {
        self.filter.as_ref()
    }

    pub fn used(&self) -> Option<WallTime> {
        self.used
    }
}

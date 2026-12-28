//! What the player had at the end of a League match: the augments, the items and the damage dealt to
//! champions. The names and pictures come from the client's own lists on this PC, in its language.
//! A Deadlock match has the same without augments, from other sources ([`crate::deadlock`]).

use bsp_i18n::{language, t};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use bsp_addon::message::slot::Portrait;
use serde::{Deserialize, Serialize};

use crate::portraits;

const AUGMENTS: &str = "/lol-game-data/assets/v1/cherry-augments.json";
const ITEMS: &str = "/lol-game-data/assets/v1/items.json";
/// Where every picture of the client's lists lies.
const PICTURES: &str = "/lol-game-data/assets/";

/// The folder of the items' pictures.
const ITEM_SET: &str = "items";

/// A match's build (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Build {
    /// In the order they were taken.
    augments: Vec<Piece>,
    items: Vec<Piece>,
    /// To champions.
    damage: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Piece {
    id: i64,
    name: String,
}

/// The augments and items the client knows, by id.
pub struct Shelf {
    augments: HashMap<i64, Thing>,
    items: HashMap<i64, Thing>,
}

#[derive(Deserialize)]
struct Thing {
    id: i64,
    #[serde(alias = "nameTRA")]
    name: String,
    /// Its picture's path in the client's API.
    #[serde(alias = "augmentSmallIconPath", alias = "iconPath")]
    icon: String,
}

type Get<'a> = &'a dyn Fn(&str) -> Result<Vec<u8>, String>;

/// Whether the client keeps a picture at `path`. Into a request's first line goes only what a path
/// is made of.
pub fn is_picture(path: &str) -> bool {
    path.starts_with(PICTURES) && path.bytes().all(|byte| byte.is_ascii_graphic())
}

/// The client's lists.
pub fn shelf(get: Get<'_>) -> Result<Shelf, String> {
    let list = |path| {
        let list: Vec<Thing> =
            serde_json::from_slice(&get(path)?).map_err(|error| format!("{path}: {error}"))?;
        Ok::<_, String>(list.into_iter().map(|thing| (thing.id, thing)).collect())
    };
    Ok(Shelf { augments: list(AUGMENTS)?, items: list(ITEMS)? })
}

/// The build in a player's `stats` of the client's match; what `shelf` does not know is left out.
pub fn read(stats: &serde_json::Value, shelf: &Shelf) -> Build {
    let number = |field: &str| stats.get(field).and_then(serde_json::Value::as_i64);
    let pieces = |fields: &mut dyn Iterator<Item = String>, of: &HashMap<i64, Thing>| {
        let known = fields.filter_map(|field| of.get(&number(&field)?));
        known.map(|thing| Piece { id: thing.id, name: thing.name.clone() }).collect()
    };
    let damage = number("totalDamageDealtToChampions");
    Build {
        augments: pieces(&mut (1..=6).map(|at| format!("playerAugment{at}")), &shelf.augments),
        items: pieces(&mut (0..=6).map(|at| format!("item{at}")), &shelf.items),
        damage: damage.and_then(|damage| damage.try_into().ok()).unwrap_or_default(),
    }
}

impl Build {
    /// Of a game without augments: the items by id and name.
    pub fn of(damage: u64, items: impl Iterator<Item = (i64, String)>) -> Self {
        let items = items.map(|(id, name)| Piece { id, name }).collect();
        Self { items, damage, ..Self::default() }
    }

    /// The ids of its items.
    pub fn items(&self) -> impl Iterator<Item = i64> {
        self.items.iter().map(|piece| piece.id)
    }

    /// Its pieces by the folder of their pictures.
    fn sets(&self) -> [(&'static str, &[Piece]); 2] {
        [("augments", &self.augments), (ITEM_SET, &self.items)]
    }

    /// Copies its pictures that are not in the add-on's `folder` yet.
    pub fn fetch(&self, folder: &Path, lists: &Shelf, get: Get<'_>) {
        for ((set, pieces), of) in self.sets().into_iter().zip([&lists.augments, &lists.items]) {
            for thing in pieces.iter().filter_map(|piece| of.get(&piece.id)) {
                let file = file(folder, set, thing.id);
                if is_picture(&thing.icon) && !file.is_file() {
                    portraits::keep(&file, &thing.icon, get);
                }
            }
        }
    }

    /// The pictures that are in the add-on's `folder`, the augments and then the items.
    pub fn pictures(&self, folder: &Path) -> Vec<Vec<Portrait>> {
        shown(folder, &self.sets())
    }

    /// [`Self::pictures`] of the items alone: a row of the match history.
    pub fn item_pictures(&self, folder: &Path) -> Vec<Vec<Portrait>> {
        shown(folder, &[(ITEM_SET, &self.items)])
    }

    /// "32.4k damage"; `None` where the client told none.
    pub fn damage(&self) -> Option<String> {
        match self.damage {
            0 => None,
            few @ ..1_000 => Some(t!("damage.few", amount = few)),
            many => {
                let sign = language().decimal;
                let amount = format!("{}{sign}{}", many / 1_000, many % 1_000 / 100);
                Some(t!("damage.many", amount))
            }
        }
    }
}

/// The pictures of `sets` that are in the add-on's `folder`.
fn shown(folder: &Path, sets: &[(&str, &[Piece])]) -> Vec<Vec<Portrait>> {
    let picture = |set: &str, piece: &Piece| {
        let file = Some(file(folder, set, piece.id)).filter(|file| file.is_file())?;
        Some(Portrait { file, words: piece.name.clone() })
    };
    let set = |(set, pieces): &(&str, &[Piece])| -> Vec<Portrait> {
        pieces.iter().filter_map(|piece| picture(set, piece)).collect()
    };
    sets.iter().map(set).filter(|set| !set.is_empty()).collect()
}

/// Where the picture of the item `id` is once it was copied.
pub fn item_file(folder: &Path, id: i64) -> PathBuf {
    file(folder, ITEM_SET, id)
}

fn file(folder: &Path, set: &str, id: i64) -> PathBuf {
    folder.join(set).join(format!("{id}.png"))
}

#[cfg(test)]
pub mod tests {
    use std::cell::RefCell;

    use super::*;

    /// As the client writes its lists, with more fields than are read.
    pub fn shelf() -> Shelf {
        super::shelf(&|path| {
            let body = match path {
                AUGMENTS => {
                    r#"[{"id":1141,"augmentNameId":"ARAM_AllForYou","nameTRA":"Todo para ti",
                         "rarity":"kGold","augmentLargeIconPath":"/lol-game-data/assets/L.png",
                         "augmentSmallIconPath":"/lol-game-data/assets/ASSETS/All_small.png"},
                        {"id":9,"nameTRA":"Strange","augmentSmallIconPath":"/lol-login/v1/session"}]"#
                }
                ITEMS => {
                    r#"[{"id":3026,"name":"Guardian Angel","price":500,
                         "iconPath":"/lol-game-data/assets/ASSETS/3026.png"},
                        {"id":2052,"name":"Poro-Snax",
                         "iconPath":"/lol-game-data/assets/a b\r\nX: y"}]"#
                }
                _ => return Err("404".to_owned()),
            };
            Ok(body.as_bytes().to_vec())
        })
        .unwrap()
    }

    pub fn build(shelf: &Shelf) -> Build {
        let stats = serde_json::json!({
            "playerAugment1": 1141, "playerAugment2": 777, "playerAugment3": 9, "playerAugment4": 0,
            "item0": 3026, "item1": 0, "item5": 3026, "item6": 2052,
            "totalDamageDealtToChampions": 32_449, "win": true
        });
        read(&stats, shelf)
    }

    #[test]
    fn a_build_has_its_names_and_copies_each_picture_once() {
        let folder = std::env::temp_dir().join(format!("bsp-build-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&folder));
        let shelf = shelf();
        let build = build(&shelf);
        let names = |pieces: &[Piece]| pieces.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&build.augments), ["Todo para ti", "Strange"], "777 is not known");
        assert_eq!(names(&build.items), ["Guardian Angel", "Guardian Angel", "Poro-Snax"]);
        assert_eq!(build.pictures(&folder), Vec::<Vec<Portrait>>::new());
        let asked = RefCell::new(Vec::new());
        for _ in 0..2 {
            build.fetch(&folder, &shelf, &|path| {
                asked.borrow_mut().push(path.to_owned());
                Ok(b"\x89PNG\r\n\x1a\n".to_vec())
            });
        }
        let pictures =
            ["ASSETS/All_small.png", "ASSETS/3026.png"].map(|p| format!("{PICTURES}{p}"));
        assert_eq!(asked.into_inner(), pictures, "nothing but pictures of the client");
        let one = |set: &str, id: &str, name: &str| Portrait {
            file: folder.join(set).join(id),
            words: name.to_owned(),
        };
        let angel = one("items", "3026.png", "Guardian Angel");
        let augment = one("augments", "1141.png", "Todo para ti");
        let items = vec![angel.clone(), angel];
        assert_eq!(
            build.item_pictures(&folder),
            std::slice::from_ref(&items),
            "without the augments"
        );
        assert_eq!(build.pictures(&folder), [vec![augment], items]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_damage_reads_short() {
        let said = |damage| Build { damage, ..Build::default() }.damage();
        assert_eq!(said(0), None);
        assert_eq!(said(950).as_deref(), Some("950 damage"));
        assert_eq!(said(32_449).as_deref(), Some("32.4k damage"));
        assert_eq!(said(104_090).as_deref(), Some("104.0k damage"));
        assert_eq!(read(&serde_json::json!({}), &shelf()), Build::default(), "nothing told");
    }
}

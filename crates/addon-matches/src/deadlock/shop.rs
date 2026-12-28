//! What Deadlock sells: the names and pictures of its items, as the service of [`super::summary`]
//! lists them in one language. Asked for once, and again when a match has an item the list lacks or
//! the app speaks another language.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::summary::{Get, spoken};

/// An item, by the place of its picture in the game's package ([`super::art`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub name: String,
    /// "items/weapon/ricochet"; empty for one without.
    pub picture: String,
}

/// Everything a match's list of items may name; `None` for what is no item (a hero's ability).
pub type Items = BTreeMap<i64, Option<Item>>;

/// The items in the language `tag`.
pub fn items(get: Get<'_>, tag: &str) -> Result<Items, String> {
    let list = get(&format!("/assets/items?language={}", spoken(tag)))?;
    let list: Vec<Listed> = serde_json::from_slice(&list).map_err(|error| error.to_string())?;
    let item = |of: Listed| {
        let picture = [of.shop_image, of.image].into_iter().flatten().find_map(|url| place(&url));
        let item = Item { name: of.name, picture: picture.unwrap_or_default() };
        (of.id, (of.kind == "upgrade").then_some(item))
    };
    Ok(list.into_iter().map(item).collect())
}

/// ".../images/items/weapon/ricochet.png" is "items/weapon/ricochet" in the package.
fn place(url: &str) -> Option<String> {
    let place = url.split_once("/images/")?.1.strip_suffix(".png")?;
    let is_place = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'/');
    place.bytes().all(is_place).then(|| place.to_owned())
}

#[derive(Deserialize)]
struct Listed {
    id: i64,
    #[serde(default)]
    name: String,
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    shop_image: Option<String>,
    #[serde(default)]
    image: Option<String>,
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The items of [`super::super::summary::tests::MATCH`] and one of its abilities.
    pub fn shop() -> Items {
        let item = |name: &str| Some(Item { name: name.to_owned(), picture: String::new() });
        [(7, item("Mystic Shot")), (8, item("Ricochet")), (9, None)].into()
    }

    #[test]
    fn the_items_are_told_from_the_abilities_and_name_their_pictures() {
        let list = r#"[
            {"id": 8, "type": "upgrade", "name": "Rebote", "cost": 6200,
             "image": "https://x/images/upgrades/mods_weapon/ricochet.png",
             "shop_image": "https://x/images/items/weapon/ricochet.png"},
            {"id": 5, "type": "upgrade", "name": "Old", "shop_image": null,
             "image": "https://x/images/upgrades/old.png"},
            {"id": 6, "type": "upgrade", "name": "Odd", "image": "https://x/images/../a b.png"},
            {"id": 9, "type": "ability", "name": "Owl", "image": "https://x/images/abilities/o.png"}]"#;
        let get = |path: &str| {
            assert_eq!(path, "/assets/items?language=latam");
            Ok(list.as_bytes().to_vec())
        };
        let items = items(&get, "es").unwrap();
        let read = |id: i64| items[&id].as_ref().map(|of| (of.name.as_str(), of.picture.as_str()));
        assert_eq!(read(8), Some(("Rebote", "items/weapon/ricochet")), "as the shop shows it");
        assert_eq!(read(5), Some(("Old", "upgrades/old")));
        assert_eq!((read(6), read(9)), (Some(("Odd", "")), None));
        assert!(super::items(&|_| Ok(b"<html>".to_vec()), "en").is_err());
    }
}

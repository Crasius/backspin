//! Pictures of champions and items from Riot's public picture server, Data Dragon
//! (`developer.riotgames.com/docs/lol#data-dragon`). Each is fetched once and kept on this PC.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use backspin::prelude::*;
use kit_matches::Thing;
use serde::Deserialize;

const SERVER: &str = "https://ddragon.leagueoflegends.com";

/// The server, with what it said about its newest set.
#[derive(Default)]
pub struct Server(RefCell<Option<Rc<Set>>>);

/// The pictures of a version of the game.
struct Set {
    version: String,
    /// The names of the champions' files, by [`Thing::key`].
    champions: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Champions {
    /// By the name of the file.
    data: BTreeMap<String, serde::de::IgnoredAny>,
}

impl Server {
    /// The picture of a champion or an item; `None` for one the server does not have.
    pub async fn get(&self, of: &Thing) -> Result<Option<Vec<u8>>> {
        let set = self.set().await?;
        let path = match of.key.split_once('-') {
            Some(("champion", _)) => match set.champions.get(&of.key) {
                Some(file) => format!("champion/{file}"),
                None => return Ok(None),
            },
            Some(("item", id)) => format!("item/{id}"),
            _ => return Ok(None),
        };
        let address = format!("{SERVER}/cdn/{}/img/{path}.png", set.version);
        let reply = http::get(address).any_status().await?;
        match reply.status() {
            200 => Ok(Some(reply.bytes().to_vec())),
            // It answers so for a file it does not have, such as an item of another mode.
            403 | 404 => Ok(None),
            status => bail!("The picture server answered {status}"),
        }
    }

    async fn set(&self) -> Result<Rc<Set>> {
        let known = self.0.borrow().clone();
        if let Some(set) = known {
            return Ok(set);
        }
        let versions: Vec<String> =
            http::get(format!("{SERVER}/api/versions.json")).await?.json()?;
        let version = versions.into_iter().next().context("There is no version of the game")?;
        let list = format!("{SERVER}/cdn/{version}/data/en_US/champion.json");
        let Champions { data } = http::get(list).await?.json()?;
        let named = |file: String| (crate::live::champion(&file, "").key, file);
        let champions = data.into_keys().map(named).collect();
        let set = Rc::new(Set { version, champions });
        self.0.replace(Some(Rc::clone(&set)));
        Ok(set)
    }
}

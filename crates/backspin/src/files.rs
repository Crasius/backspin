//! Files of a game or a program, to read; the folders are the ones `setup` asked for. And the
//! home network, to hand a clip to another device.
//!
//! ```ignore
//! app.may(Permission::Files("steam:730/game/csgo".into()), "to show its map pictures");
//! let bytes = files::read("steam:730/game/csgo", "maps/de_mirage.png").await?;
//! ```

use backspin_contract::answer;
use backspin_contract::op::Op;
use serde::de::DeserializeOwned;

use crate::error::{Context, Error, Result};
use crate::media::File;
use crate::run::{self, Ask};
use crate::words::t;

/// A file below a folder.
pub async fn read(root: &str, path: &str) -> Result<Vec<u8>> {
    let (root, path) = (root.to_owned(), path.to_owned());
    run::work(Op::ReadFile { root, path }, answer::FILE).await.map(|blob| blob.0)
}

/// A file below a folder that holds JSON, as your own type.
pub async fn read_json<T: DeserializeOwned>(root: &str, path: &str) -> Result<T> {
    let bytes = read(root, path).await?;
    serde_json::from_slice(&bytes).context(format!("`{path}` cannot be read"))
}

/// The names in a folder.
pub async fn list(root: &str, path: &str) -> Result<Vec<String>> {
    let (root, path) = (root.to_owned(), path.to_owned());
    run::work(Op::ListFiles { root, path }, answer::NAMES).await
}

/// A file on offer in the home network, until it is dropped.
#[must_use = "dropping it ends the offer"]
pub struct Offered {
    ask: Ask<()>,
    url: String,
    _file: File,
}

/// Offers a file to other devices at home.
pub async fn offer(file: impl Into<File>, title: impl Into<String>) -> Result<Offered> {
    let file = file.into();
    let mut ask = run::work_only(Op::Offer { file: file.media.clone(), title: title.into() });
    if let Some(offer) = ask.progress(answer::OFFER).await {
        return Ok(Offered { ask, url: offer.url, _file: file });
    }
    ask.await?;
    Err(Error::new(t!("no.home_network")))
}

impl Offered {
    /// Its address for the other device.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Waits until somebody fetched it.
    pub async fn fetched(&mut self) -> Result {
        (&mut self.ask).await
    }
}

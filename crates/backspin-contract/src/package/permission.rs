//! What an add-on may do once the user knows of it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::Matter;
use super::address::{host_of, origin_of};

/// Whether `host` is a host's name, or its address in numbers, in the one way it is written here:
/// small letters, no dot at its end.
pub(crate) fn is_host(host: &str) -> bool {
    let is_letter =
        |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_');
    let is_label = |own: &str| (1..=63).contains(&own.len()) && own.bytes().all(is_letter);
    host.len() <= 253 && host.split('.').all(is_label)
}

/// Whether `path` is one of plain names, each as the user would read it: no way up, and no second
/// spelling of another folder (`Name.`, `NAME~1`).
fn is_folder(path: &str) -> bool {
    let is_letter = |c: char| c.is_alphanumeric() || " -_.,&'()+".contains(c);
    let is_name =
        |own: &str| !own.is_empty() && !own.ends_with(['.', ' ']) && own.chars().all(is_letter);
    path.split(['/', '\\']).all(is_name)
}

/// The addresses that stand in an add-on's settings because the user entered them: the setting's
/// key and the address's [origin](origin_of).
pub type Entered = BTreeMap<String, String>;

/// Whether an add-on with the permissions `own` may send a request to the whole address `url`.
///
/// A host the package names is reached over `https`, or on this PC itself; an address the user
/// entered as they entered it.
pub fn reaches(own: &[Permission], entered: &Entered, url: &str) -> bool {
    let (Some(host), Some(origin)) = (host_of(url), origin_of(url)) else { return false };
    let is_safe = origin.starts_with("https:") || is_this_pc(&host);
    let host = Permission::Internet(host);
    own.iter().any(|own| match own {
        Permission::Entered(key) => entered.get(key) == Some(&origin),
        own => is_safe && own.covers(&host),
    })
}

/// What a request to `url` says that no permission in `setup` covers.
pub fn missing_for(entered: &Entered, url: &str) -> String {
    let (Some(host), Some(origin)) = (host_of(url), origin_of(url)) else {
        return "A request needs a whole address, `https://example.com/..`".to_owned();
    };
    let is_plain = origin.starts_with("http:") && !is_this_pc(&host);
    let named = Permission::Internet(host);
    match entered.iter().find(|(_, own)| **own == origin) {
        Some((key, _)) if is_plain => Permission::Entered(key.clone()).missing(),
        Some((key, _)) => format!(
            "{}, or {} if everybody has this host",
            Permission::Entered(key.clone()).missing(),
            named.asked_with("to ..")
        ),
        None if is_plain => "`http://` is for this PC and for an address at home that the user \
                             entered; every other one begins with `https://`"
            .to_owned(),
        None => named.missing(),
    }
}

/// Whether a host is this PC itself, where a game or another program answers.
pub fn is_this_pc(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost")
}

/// A permission with the reason the user reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wish {
    pub permission: Permission,
    pub reason: String,
}

/// What an add-on may do beyond showing things and keeping its own data.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Permission {
    /// A host by its name, `discord.com`; `*.example.com` for all below it, with at least two words
    /// behind the `*.`.
    Internet(String),
    /// The address the user entered into this setting of the add-on, a text or a secret, by its key:
    /// that scheme, host and port and no other, as it stands there at the moment of the request.
    /// Only the user can change that setting. `http` works where the address is one at home.
    Entered(String),
    /// Send a clip's video or picture to the hosts it may reach. An add-on that ever used
    /// [`Permission::Sound`] or [`Permission::Input`] needs it for each request, whatever is in it.
    /// The user is asked once for every place it sends to.
    SendClips,
    /// Read a folder: `steam:730/game/csgo` for a game's install, `riot:league_of_legends` for
    /// one of Riot's by its product name, `appdata:Name` for another program's data. Never
    /// written.
    Files(String),
    /// Offer a clip to other devices at home.
    HomeNetwork,
    /// Titles, tags, favourites, pictures.
    ChangeClips,
    /// Put new clips into the library.
    MakeClips,
    DeleteClips,
    /// Start and stop recordings of its own.
    Record,
    /// Say what happens in the game it brings.
    Game,
    /// Keep copies of clips in the place the user sets up, and take a video off this PC once its
    /// copy is checked and the user wants that.
    Storage,
    /// See which keys were pressed and how the mouse moved while a clip was recorded.
    Input,
    /// Hear the sound of clips, the user's own voice too, and put another in its place in a copy.
    Sound,
}

impl Permission {
    /// What a rule of an add-on with this permission is about; none for one that has a line of its
    /// own.
    pub fn matter(&self) -> Option<Matter> {
        match self {
            Self::Internet(_) | Self::Entered(_) | Self::HomeNetwork | Self::Storage => {
                Some(Matter::Network)
            }
            Self::SendClips | Self::ChangeClips | Self::MakeClips => Some(Matter::Clips),
            Self::DeleteClips => Some(Matter::RemoveVideos),
            Self::Files(_) | Self::Record | Self::Game | Self::Input | Self::Sound => None,
        }
    }

    /// What an operation that needs it says while `setup` does not ask for it: the line to add.
    pub fn missing(&self) -> String {
        format!("`setup` does not ask for it yet; add {}", self.asked_with("to .."))
    }

    /// The line of `setup` that asks for it.
    pub(super) fn asked_with(&self, reason: &str) -> String {
        match self {
            Self::Internet(host) => format!("app.may_reach(\"{host}\", \"{reason}\")"),
            Self::Entered(key) => format!("app.may_reach_entered(\"{key}\", \"{reason}\")"),
            Self::Files(root) => {
                format!("app.may(Permission::Files(\"{root}\".into()), \"{reason}\")")
            }
            own => format!("app.may(Permission::{own:?}, \"{reason}\")"),
        }
    }

    /// Whether it gives an add-on something of the user themselves: what they said, what they
    /// typed. What follows from it stands at [`Permission::SendClips`].
    pub fn tells_of_user(&self) -> bool {
        matches!(self, Self::Sound | Self::Input)
    }

    /// What is wrong with how it is written: the user reads it as it stands, so it may not mean
    /// more than it says.
    pub(super) fn problem(&self) -> Option<String> {
        let is_right = match self {
            Self::Internet(host) => match host.strip_prefix("*.") {
                Some(domain) => is_host(domain) && domain.contains('.'),
                None => is_host(host),
            },
            Self::Files(root) => match root.split_once(':') {
                Some(("appdata", path)) => {
                    let start = path.get(..8).unwrap_or_default();
                    is_folder(path) && !start.eq_ignore_ascii_case("backspin")
                }
                Some(("steam", place)) => {
                    let (app, path) = place.split_once('/').unwrap_or((place, "game"));
                    app.parse::<u32>().is_ok() && is_folder(path)
                }
                Some(("riot", product)) => is_host(product) && !product.contains('.'),
                _ => false,
            },
            _ => true,
        };
        (!is_right).then(|| {
            format!(
                "{self:?} says more, or less, than it means: a host is `example.com`, \
                 `*.example.com` or, without a port, `127.0.0.1`, a folder `appdata:Name`, `steam:730/game` or `riot:valorant`"
            )
        })
    }

    /// Whether this one, granted, covers `asked`.
    pub fn covers(&self, asked: &Self) -> bool {
        match (self, asked) {
            (Self::Internet(own), Self::Internet(host)) => match own.strip_prefix("*.") {
                Some(domain) => host.strip_suffix(domain).is_some_and(|rest| rest.ends_with('.')),
                None => own == host,
            },
            _ => self == asked,
        }
    }
}

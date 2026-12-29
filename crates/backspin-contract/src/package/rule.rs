//! What an add-on says it does and does not do: a line each on the Add-ons page.

use serde::{Deserialize, Serialize};

use super::{Package, Permission};

/// What a rule is about. Backspin has its name in every language, so every add-on reads the same
/// way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Matter {
    /// It connects to something outside this PC.
    #[default]
    Network,
    /// It reads clips and what the library knows about them.
    Clips,
    /// It deletes videos of clips from this PC.
    RemoveVideos,
    /// It keeps a key, a password or a sign-in.
    Credentials,
    /// It works while Backspin's window is closed.
    Background,
    /// It opens pages in the user's browser.
    Browser,
    /// It converts videos on the graphics card.
    GraphicsCard,
}

/// When and to what an add-on does it, in a sentence of its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub about: Matter,
    pub rule: String,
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
}

impl Package {
    /// The hosts it may reach: one and everything below it (`*.example.com`) is one.
    pub fn servers(&self) -> impl Iterator<Item = &str> {
        let hosts = || {
            self.setup.permissions.iter().filter_map(|wish| match &wish.permission {
                Permission::Internet(host) => Some(host.as_str()),
                _ => None,
            })
        };
        let is_named = move |host: &str| hosts().any(|other| other == host);
        hosts().filter(move |host| !host.strip_prefix("*.").is_some_and(is_named))
    }
}

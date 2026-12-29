//! What the recorder needs of the add-on host, from the packages that are on. The recorder keeps its
//! line to the host by it, and the app tells the recorder to look again when it changed: both ask
//! here, so neither misses what the other goes by.

use backspin_contract::package::Package;

/// The more is needed, the greater.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Needs {
    /// None has code.
    #[default]
    Nothing,
    /// The line while a game runs.
    Games,
    /// The line all the time: one works in the background.
    Always,
}

impl Needs {
    /// What the packages need that are on.
    pub fn of<'a>(on: impl IntoIterator<Item = &'a Package>) -> Self {
        let of_one = |own: &Package| match own {
            own if own.setup.works_in_background => Self::Always,
            own if own.has_code => Self::Games,
            _ => Self::Nothing,
        };
        on.into_iter().map(of_one).max().unwrap_or_default()
    }
}

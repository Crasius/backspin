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

#[cfg(test)]
mod tests {
    use backspin_contract::package::Setup;

    use super::*;

    /// The host runs all the time while an add-on that works in the background is on, beside a game
    /// while one with a game's code is, and never without one: what is off, or was refused, is not
    /// among the packages this is asked with (`bsp_store::packages::switched_on`).
    #[test]
    fn only_background_add_ons_that_are_switched_on_and_run_here_start() {
        let package = |has_code, works_in_background| Package {
            has_code,
            setup: Setup { works_in_background, ..Setup::default() },
            ..Package::default()
        };
        let [data, game, storage] =
            [package(false, false), package(true, false), package(true, true)];
        for (on, expected) in [
            (vec![], Needs::Nothing),
            (vec![&data], Needs::Nothing),
            (vec![&data, &game], Needs::Games),
            (vec![&storage, &game, &data], Needs::Always),
        ] {
            assert_eq!(Needs::of(on), expected);
        }
    }
}

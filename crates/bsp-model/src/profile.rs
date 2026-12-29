//! Which Backspin this is: the installed product, or another one beside it that shares nothing.
//!
//! [`BACKSPIN_PROFILE`](VARIABLE) names a second Backspin on the same PC. [`profile`] is the one
//! place that reads it, and [`named`] the one that puts it into a name: the data folders and the
//! clips folder (`bsp_store::AppPaths`), every pipe and single-instance name (`bsp-ipc`), the
//! app's window, the credentials (`bsp-cloud`, the add-on host). A child process inherits the
//! variable, so the programs of one profile find each other and nobody else.
//!
//! Programs built with `BACKSPIN_BUILT_FOR=v2` have that profile without the variable too: however
//! a prototype is started (`scripts/v2.ps1`), it is never the user's own Backspin. A ship and a
//! release are built without it.
//!
//! With a profile nothing outside its own folders is written: the recorder neither starts with
//! Windows nor puts a file into a game's folder, and it leaves the keys of the installed one
//! alone (`bsp-recorder`, module `beside`).
//!
//! Characters a name cannot hold become `-`. So a mistyped profile is still another Backspin and
//! never the user's own.

use std::sync::OnceLock;

/// The environment variable that names the profile.
pub const VARIABLE: &str = "BACKSPIN_PROFILE";

/// The profile of this process, read once; `None` for the product.
pub fn profile() -> Option<&'static str> {
    static PROFILE: OnceLock<Option<String>> = OnceLock::new();
    let read = || {
        let named = std::env::var_os(VARIABLE);
        chosen(
            named.map(|name| name.to_string_lossy().into_owned()),
            option_env!("BACKSPIN_BUILT_FOR"),
        )
    };
    PROFILE.get_or_init(read).as_deref()
}

/// The profile named at the start, else the one the program was built for.
fn chosen(named: Option<String>, built_for: Option<&str>) -> Option<String> {
    named.as_deref().and_then(spelled).or_else(|| built_for.and_then(spelled))
}

/// `Backspin` for the product, `Backspin-v2` with the profile `v2`: what every name of ours that
/// others on this PC could meet starts with.
pub fn named() -> String {
    with("Backspin", profile())
}

/// `name` of the profile `profile`.
pub fn with(name: &str, profile: Option<&str>) -> String {
    match profile {
        Some(profile) => format!("{name}-{profile}"),
        None => name.to_owned(),
    }
}

/// A profile as names hold it: at most 24 small letters, digits and `-`; `None` for no name.
fn spelled(name: &str) -> Option<String> {
    let spell = |c: char| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' };
    let spelled: String = name.trim().chars().take(24).map(spell).collect();
    (!spelled.is_empty()).then_some(spelled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_is_never_the_product_however_it_is_spelled() {
        for (given, name) in [
            ("v2", "Backspin-v2"),
            (" V2 ", "Backspin-v2"),
            (r"..\x", "Backspin----x"),
            ("\u{fc}", "Backspin--"),
        ] {
            assert_eq!(with("Backspin", spelled(given).as_deref()), name, "{given:?}");
        }
        assert_eq!(with("Backspin", spelled("  ").as_deref()), "Backspin");
    }

    #[test]
    fn a_prototype_is_never_the_product_however_it_is_started() {
        let named = |name: &str| Some(name.to_owned());
        assert_eq!(chosen(None, Some("v2")).as_deref(), Some("v2"), "started by hand");
        assert_eq!(chosen(named(" "), Some("v2")).as_deref(), Some("v2"));
        assert_eq!(chosen(named("test"), Some("v2")).as_deref(), Some("test"));
        assert_eq!(chosen(None, None), None, "the product");
    }
}

//! Which Backspin this is: the installed product, or another one beside it that shares nothing.
//!
//! [`BACKSPIN_PROFILE`](VARIABLE) names a second Backspin on the same PC. [`profile`] is the one
//! place that reads it, and [`named`] the one that puts it into a name: the data folders and the
//! clips folder (`bsp_store::AppPaths`), every pipe and single-instance name (`bsp-ipc`), the
//! app's window, the credentials (`bsp-cloud`, the add-on host). A child process inherits the
//! variable, so the programs of one profile find each other and nobody else.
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
    let read = || std::env::var_os(VARIABLE).and_then(|name| spelled(&name.to_string_lossy()));
    PROFILE.get_or_init(read).as_deref()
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
}

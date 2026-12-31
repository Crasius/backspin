//! The id something is kept under, made from its place and its handler, and what the author calls it.

use backspin_contract::name_of;
use backspin_contract::place::{Place, Stands};

/// Where the id of a contribution comes from.
pub(super) struct Name {
    /// The one the add-on gave; without it one is made from the handler.
    pub(super) id: Option<String>,
    /// The path of the handler, `discord::Discord::badge`.
    pub(super) handler: String,
}

/// `clip-menu-send`: one method can stand in several places. In an area it is the hand it is added
/// with: `replace-backspin-player-coach`.
pub(super) fn joined(place: &Place, stands: Stands, handler: &str) -> String {
    let word = match (place, stands) {
        (_, Stands::Around) => "Wrap",
        (_, Stands::Instead) => "Replace",
        (Place::Region(_), _) => "Beside",
        _ => &name_of(place),
    };
    let mut id = dashed(word);
    let region = match place {
        Place::Region(name) => name.as_str(),
        // Without its version: it is the same thing the user knows.
        Place::Point(point) => point.title(),
        _ => "",
    };
    let parts = [region, handler].into_iter().flat_map(|part| part.split(['_', '/', '.']));
    for part in parts.filter(|part| !part.is_empty()) {
        id.push('-');
        id.push_str(&part.to_ascii_lowercase());
    }
    id
}

pub(super) fn named<F>(_: &F) -> Name {
    Name { id: None, handler: plain_path(std::any::type_name::<F>()) }
}

pub(super) fn given<F>(id: &str, handler: &F) -> Name {
    Name { id: Some(id.to_owned()), ..named(handler) }
}

/// The path of a handler in its type's name, without the types it works on.
fn plain_path(mut name: &str) -> String {
    // `Self::open.with(id)`: the method is the first of the two types in it.
    while let Some(bound) = name.strip_prefix("backspin::action::Bound<") {
        name = bound;
    }
    let mut depth = 0_u32;
    let mut plain = String::new();
    for letter in name.chars() {
        match letter {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => break,
            _ if depth == 0 => plain.push(letter),
            _ => {}
        }
    }
    plain
}

/// A method's own name in its path: `discord::Discord::badge` as `badge`, and what makes a
/// component, `league::MatchNotes::new`, as `match-notes`. A closure has none; one written in
/// `install` is called after that, one written in `setup` stays without.
pub(super) fn handler_name(path: &str) -> String {
    let mut parts = path.rsplit("::").filter(|part| !part.is_empty() && !part.starts_with('{'));
    match parts.next() {
        None | Some("setup") => String::new(),
        Some("new") => dashed(parts.next().unwrap_or_default()),
        Some(own) => own.to_owned(),
    }
}

/// `ClipMenu` as `clip-menu`.
fn dashed(word: &str) -> String {
    let mut words = String::new();
    for letter in word.chars() {
        if letter.is_ascii_uppercase() && !words.is_empty() {
            words.push('-');
        }
        words.push(letter.to_ascii_lowercase());
    }
    words
}

/// A method as its author searches it: `glow::Glow::details` as `Glow::details`; empty for a
/// closure.
pub(super) fn method_name(path: &str) -> String {
    let parts: Vec<&str> = path.split("::").filter(|part| !part.is_empty()).collect();
    match parts.as_slice() {
        [.., last] if last.starts_with('{') => String::new(),
        [.., of, last] => format!("{of}::{last}"),
        _ => parts.concat(),
    }
}

#[cfg(test)]
mod tests {
    use super::{Place, Stands, handler_name, joined, method_name, plain_path};

    #[test]
    fn an_id_is_made_from_the_place_and_the_method_and_never_from_words() {
        let cases = [
            ("discord::Discord::send_it", "clip-menu-send-it"),
            ("<league::League as backspin::Addon>::setup::{{closure}}", "clip-menu"),
            ("kit::install<league::League, i32>::{{closure}}", "clip-menu-install"),
            ("backspin::action::Bound<a::A::open, alloc::vec::Vec<u8>>", "clip-menu-open"),
            ("<a::A as kit::Card<b::B>>::face", "clip-menu-face"),
            ("league::notes::MatchNotes::new", "clip-menu-match-notes"),
        ];
        for (name, id) in cases {
            let path = plain_path(name);
            let joined = joined(&Place::ClipMenu, Stands::Beside, &handler_name(&path));
            assert_eq!(joined, id, "{name}");
        }
        let region = Place::Region("league/match".into());
        assert_eq!(joined(&region, Stands::Beside, "view"), "beside-league-match-view");
        assert_eq!(joined(&region, Stands::Around, "view"), "wrap-league-match-view");
        assert_eq!(joined(&region, Stands::Instead, "view"), "replace-league-match-view");
    }

    #[test]
    fn a_method_is_told_as_it_is_written_and_a_closure_has_none() {
        assert_eq!(method_name(&plain_path("glow::Glow::details")), "Glow::details");
        let bound = "backspin::action::Bound<a::b::A::open, u8>";
        assert_eq!(method_name(&plain_path(bound)), "A::open");
        assert_eq!(method_name(&plain_path("a::A::setup::{{closure}}")), "");
    }
}

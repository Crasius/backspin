//! What is said of a module whose stack is full.
//!
//! A module has two of them. What lies in the variables of its functions stands in its own memory,
//! at the start of it, in as much room as it was linked with (`addons/.cargo/config.toml`, the tool
//! `backspin`); its calls take the engine's ([`STACK`](crate::STACK)). The first is full long before
//! the second, and going over its end is an access outside of the memory, which safe Rust does in no
//! other way. So both ends mean the same to an author, and neither of the engine's words says it.
//!
//! What fills a stack is, but for a very large array, a function that calls itself too often: a view
//! that stands in itself, a tree with a circle in it. Its frames are counted, and the author reads its
//! name.

use std::collections::HashMap;
use std::num::NonZeroUsize;

use rustc_demangle::demangle;
use wasmtime::{Error, FrameInfo, Trap, WasmBacktrace};

/// The most frames that are looked at when a call ended; the engine's stack holds hardly more.
pub(crate) const MOST_FRAMES: NonZeroUsize = NonZeroUsize::new(1 << 14).expect("more than none");
/// Whose functions an author did not write.
const LIBRARIES: [&str; 6] = ["core", "alloc", "std", "hashbrown", "backspin", "backspin_contract"];

/// Why a call that ended with `error` did, when its stack was full.
pub(crate) fn is_full(error: &Error) -> Option<String> {
    let Some(Trap::StackOverflow | Trap::MemoryOutOfBounds) = error.downcast_ref() else {
        return None;
    };
    let frames = error.downcast_ref().map_or(&[][..], WasmBacktrace::frames);
    let name_of = |frame: &FrameInfo| Some(format!("{:#}", demangle(frame.func_name()?)));
    let names = frames.iter().map(|frame| (frame.func_index(), name_of(frame)));
    says(&names.collect::<Vec<_>>())
}

/// `frames` are the functions that had not returned, by number and name, the last one first. A
/// package has no names.
fn says(frames: &[(u32, Option<String>)]) -> Option<String> {
    let mut times: HashMap<u32, usize> = HashMap::new();
    for (function, _) in frames {
        *times.entry(*function).or_default() += 1;
    }
    let most = *times.values().max()?;
    // Where several call each other in a circle, all of them stand there about as often. The author
    // knows their own, and of those the one with the others in it by its shorter name.
    let often = frames.iter().filter(|(function, _)| times[function] * 2 > most);
    let named = often.filter_map(|(function, name)| Some((name.as_deref()?, times[function])));
    let found = named.min_by_key(|(name, _)| (is_of_a_library(name), name.len()));
    Some(match found {
        None if most < 3 => "its stack is full: a large array belongs into a `Vec`".to_owned(),
        None => format!(
            "its stack is full, because one of its functions called itself {most} times: \
             `backspin dev` says which"
        ),
        Some((name, 1 | 2)) => {
            format!("its stack is full in `{name}`: a large array belongs into a `Vec`")
        }
        Some((name, count)) if is_of_a_library(name) => format!(
            "its stack is full, because something in it lies {count} deep in itself (`{name}`)"
        ),
        Some((name, count)) => {
            format!("its stack is full, because `{name}` called itself {count} times")
        }
    })
}

/// `<core::iter::Map<..> as Iterator>::fold` is one of `core`.
fn is_of_a_library(name: &str) -> bool {
    let path = name.trim_start_matches(['<', '&']);
    LIBRARIES.iter().any(|own| path.strip_prefix(own).is_some_and(|rest| rest.starts_with("::")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(names: &[&str]) -> Vec<(u32, Option<String>)> {
        let number = |name: &str| names.iter().position(|own| *own == name).unwrap_or_default();
        let number = |name: &str| u32::try_from(number(name)).unwrap_or_default();
        names.iter().map(|name| (number(name), Some((*name).to_owned()))).collect()
    }

    #[test]
    fn of_a_circle_the_authors_own_function_is_named() {
        let circle = [
            "core::ops::FnOnce::call_once",
            "coach::Coach::thread::{closure#0}",
            "backspin::view::live::each",
            "coach::Coach::thread",
        ];
        let mut frames = vec!["dlmalloc::malloc"];
        frames.extend(circle.repeat(9));
        frames.push("backspin::run::handle");
        let mut frames = named(&frames);
        let said = says(&frames).expect("frames");
        assert_eq!(said, "its stack is full, because `coach::Coach::thread` called itself 9 times");

        for (_, name) in &mut frames {
            *name = None;
        }
        let said = says(&frames).expect("frames");
        assert!(said.contains("one of its functions called itself 9 times"), "{said}");
    }

    #[test]
    fn a_function_that_did_not_call_itself_holds_too_much() {
        let said = says(&named(&["coach::table", "backspin::run::handle"])).expect("frames");
        assert!(said.starts_with("its stack is full in `coach::table`"), "{said}");
    }

    #[test]
    fn an_implementation_belongs_to_its_type() {
        assert!(is_of_a_library("<core::iter::Map<I, F> as Iterator>::fold"));
        assert!(is_of_a_library("<&backspin::view::View as backspin::view::IntoView>::into_view"));
        assert!(!is_of_a_library("<coach::NoteRow as backspin::component::Component>::view"));
        assert!(!is_of_a_library("corner::View::view"));
    }
}

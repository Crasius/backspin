//! Components made of the building blocks alone: `kit::knob(..)`, `kit::rating(..)`, `kit::foldout(..)`.
//!
//! Nothing here can do more than your own code can: read a file as an example, copy it, change it.
//! Most are functions that return a view. What has handlers of its own is a component: [`Chart`].
//!
//! # A new one
//!
//! One file with the function and its words for authors, and a specimen in the gallery
//! (`addons/examples/gallery/src/kit.rs`): a function that makes one, and its line in `ALL`. From
//! that come its place in `backspin preview`, its pictures in every state, its line in the
//! reference, and the tests that a screen reader can name it and the keyboard can use it.

mod avatar;
mod banner;
mod bars;
mod breadcrumb;
mod carousel;
mod chart;
mod compare;
mod counted;
mod feed;
mod foldout;
mod keycaps;
mod knob;
mod rating;
mod ring;
mod shares;
mod spark;
mod steps;
mod swatches;
mod tiles;
mod track;

pub use avatar::{avatar, presence};
pub use banner::banner;
pub use bars::bars;
pub use breadcrumb::{breadcrumb, crumb};
pub use carousel::carousel;
pub use chart::{Chart, chart};
pub use compare::compare;
pub use counted::counted;
pub use feed::{Happened, feed, happened};
pub use foldout::foldout;
pub use keycaps::keycaps;
pub use knob::knob;
pub use rating::rating;
pub use ring::ring;
pub use shares::shares;
pub use spark::spark;
pub use steps::steps;
pub use swatches::swatches;
pub use tiles::{Tile, tile, tiles};
pub use track::track;

#[cfg(test)]
mod tests {
    use std::path::Path;

    #[test]
    fn every_file_of_the_kit_is_in_the_gallery() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let gallery = here.join("../../addons/examples/gallery/src/kit.rs");
        let gallery = std::fs::read_to_string(gallery).expect("the gallery is read");
        let files = std::fs::read_dir(here.join("src/view/kit")).expect("the kit is there");
        let files = files.map(|own| own.expect("it is read").path());
        let modules = files.filter(|own| own.extension().is_some_and(|ending| ending == "rs"));
        let names = modules.filter_map(|own| Some(own.file_stem()?.to_str()?.to_owned()));
        for name in names.filter(|own| own != "mod") {
            assert!(
                gallery.contains(&format!("specimen!({name},")),
                "the gallery shows no `{name}`"
            );
        }
    }
}

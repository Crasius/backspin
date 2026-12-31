//! What the reading of packages and their proofs costs (`super`).
//! `cargo test --release -p bsp-store --lib proof::measure -- --ignored --nocapture`

use std::fs;

use bsp_model::time::{Clock, QpcClock};
use bsp_signed::listed;
use bsp_signed::testing::sign;

use super::super::{COMPILED_FILE, SHIPPED_FOLDER, find};
use super::*;
use crate::scratch::Scratch;

/// The packages in `BSP_PACKAGES`, copied without their machine code: as they come with Backspin, with
/// an update of one, and with one of each.
#[test]
#[ignore = "measure: the reading of the packages in BSP_PACKAGES"]
fn measure_the_reading_of_packages_and_their_updates() {
    let from = PathBuf::from(std::env::var_os("BSP_PACKAGES").expect("a folder of packages"));
    let packages: Vec<_> = fs::read_dir(from).unwrap().map(|own| own.unwrap().path()).collect();
    let copy = |package: &Path, root: &Path| {
        let to = root.join(package.file_name().unwrap());
        for file in listed(package).unwrap().iter().filter(|own| own.path != COMPILED_FILE) {
            let copy = to.join(&file.path);
            fs::create_dir_all(copy.parent().unwrap()).unwrap();
            fs::copy(package.join(&file.path), copy).unwrap();
        }
        to
    };
    for updates in [0, 1, packages.len()] {
        let scratch = Scratch::new(&format!("proof-measure-{updates}"));
        let (paths, programs) = (scratch.paths(), scratch.paths().local_dir().join("programs"));
        for (at, package) in packages.iter().enumerate() {
            copy(package, &programs.join(SHIPPED_FOLDER));
            if at < updates {
                sign(&copy(package, &paths.user_packages_dir()));
            }
        }
        for what in ["first", "again", "again"] {
            let start = QpcClock.now();
            let found = find(&paths, &programs);
            let took = QpcClock.now().since(start).as_secs_f64() * 1e3;
            assert!(found.len() == packages.len() && found.iter().all(|own| own.is_ours));
            println!("{} packages, {updates} updates, {what}: {took:.2} ms", found.len());
        }
    }
}

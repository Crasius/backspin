//! What a clip costs a move beside its transfer: tiny clips through add-ons that answer at once, for
//! each goal, with the delete. The test's folders are scratch, so the flushes to the disk are not in
//! it (`bsp_model::scratch`).

use std::time::Instant;

use super::yard::*;

const CLIPS: u128 = 200;

#[test]
#[ignore = "measure: prints the time a clip takes beside its transfer"]
#[expect(clippy::disallowed_methods, reason = "a measurement reads the clock")]
fn a_clip_beside_its_transfer() {
    for goal in [CLOUD_NAME, THIS_PC, "Folder"] {
        let (world, yard) = (world("moving-measure", &[S3, CLOUD]), Yard::new());
        for n in 1..=CLIPS {
            yard.clip(&world, n, S3, false);
        }
        let folder = world.scratch.paths().local_dir().with_file_name("nas");
        std::fs::create_dir_all(&folder).unwrap();
        let (mut stage, _) = start_with(world, &yard, &[S3, CLOUD], |parts| picks(parts, &folder));
        begin(&mut stage, goal, true);
        let started = Instant::now();
        until_says(&mut stage, MOVED);
        let took = started.elapsed().as_secs_f64() * 1000.0;
        println!("{goal}: {:.1} ms a clip", took / f64::from(u32::try_from(CLIPS).unwrap()));
    }
}

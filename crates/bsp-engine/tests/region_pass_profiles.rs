//! Regression (rule `testing`, RS-TEST-03): the GPU region pass holds every shipped game profile,
//! each HUD language of each game, at the common capture sizes. It refused THE FINALS banner
//! once, because it spent one thread group per cell and capped the cells at D3D11's 65,535
//! groups, a limit per dispatch dimension.
//!
//! The test lives here because bsp-engine is the one crate that sees both the games' profiles
//! (`bsp-games`, read through `bsp-detect`'s loader) and `bsp-gpu` (rule `rust`, Workspace); no
//! profile number is copied, and it needs no GPU.

use bsp_detect::profile::Profile;
use bsp_gpu::RegionStats;
use bsp_model::units::FrameSize;

#[test]
fn region_pass_holds_every_shipped_profile_at_1080p_1440p_and_2160p() {
    let frames =
        [FrameSize::new(1920, 1080), FrameSize::new(2560, 1440), FrameSize::new(3840, 2160)];
    let mut checked_any = false;
    for game in bsp_games::games() {
        for language in game.hud.iter().flat_map(|hud| hud.languages) {
            let profile = Profile::for_game(game, Some(language.code)).unwrap();
            for frame in frames {
                let checked = RegionStats::check(profile.regions(), profile.classes(), frame);
                assert!(
                    checked.is_ok(),
                    "{} hud/{} at {frame}: {checked:?}",
                    game.id,
                    language.code
                );
            }
            checked_any = true;
        }
    }
    assert!(checked_any, "the build ships profiles");
}

//! What the detector costs a frame (`super`): the region pass's GPU time and the tick's CPU time
//! at 1440p, printed beside our budgets (rule `detect`, DT-04: a mean pass of 100 us, a tick of
//! 200 us). It needs a D3D11 device; run it optimised when no game runs:
//! `cargo test --release -p bsp-engine -- --ignored detector_gpu_cost --nocapture`.

use bsp_model::time::QpcClock;

use super::*;

/// Passes per run: 60 s at 10 Hz.
const COST_PASSES: usize = 600;
/// Runs of the same sequence; a tick's fastest run is its cost (bsp-detect's tick bench).
const COST_RUNS: usize = 3;

#[test]
#[ignore = "measure: the detector's cost a frame; a D3D11 device on the high-performance adapter"]
fn detector_gpu_cost_of_the_region_pass_and_the_tick_at_1440p() {
    let profile = finals_profile();
    let device = gpu();
    let crops = crops(&profile);
    let pool = CapturePool::new(&device, FRAME, CaptureFormat::Bgra8, crops.len()).unwrap();
    let leases: Vec<_> = crops
        .iter()
        .map(|crop| capture(&device, &pool, &banner_frame(&profile, crop, FRAME)))
        .collect();
    let (mut gpu_us, mut events) = (Vec::new(), 0);
    let mut runs = vec![vec![TimeSpan::ZERO; COST_PASSES]; COST_RUNS];
    for ticks in &mut runs {
        let (wiring, links) = wiring(CONTROL_MESSAGES, SharedClock::new(Arc::new(QpcClock)));
        let mut detector =
            setup(&finals(), finals_hud(), |profile| GpuRegions::open(&device, profile), wiring)
                .unwrap();
        // Each crop holds for 20 passes, so banners fire, clear and re-arm.
        for (k, tick) in (0_i64..).zip(ticks.iter_mut()) {
            let lease = &leases[usize::try_from(k / 20).unwrap() % leases.len()];
            assert!(detector.submit_due(lease.texture(), pass_at(k)));
            // The pass before's timer is read at this submit.
            gpu_us.extend(detector.pass.take_mean_gpu_us());
            await_gpu(&device);
            assert!(detector.poll(), "the pass finished on the GPU");
            *tick = detector.slowest.take().unwrap();
        }
        events += detected(&links.events).len();
    }
    let us = |span: TimeSpan| span.as_secs_f64() * 1e6;
    let mean = |values: &[f64]| {
        values.iter().sum::<f64>() / f64::from(u32::try_from(values.len()).unwrap())
    };
    let cost: Vec<TimeSpan> =
        (0..COST_PASSES).map(|i| runs.iter().map(|run| run[i]).min().unwrap()).collect();
    let mean_tick = mean(&cost.iter().map(|&t| us(t)).collect::<Vec<_>>());
    let worst_tick = cost.iter().copied().max().unwrap();
    let wall_worst = runs.iter().flatten().copied().max().unwrap();
    let mean_gpu = mean(&gpu_us.iter().map(|&t| f64::from(t)).collect::<Vec<_>>());
    let max_gpu = gpu_us.iter().copied().max().unwrap();
    println!(
        "region pass at {FRAME} ({} samples): mean {mean_gpu:.1} us, max {max_gpu} us GPU time\n\
         tick ({COST_PASSES} ticks, fastest of {COST_RUNS} runs): mean {mean_tick:.1} us, worst \
         {:.1} us; wall-clock worst {:.1} us; {events} events",
        gpu_us.len(),
        us(worst_tick),
        us(wall_worst),
    );
    assert!(events >= COST_RUNS * 3, "every run fires its banners");
}

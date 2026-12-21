use luxury_core::FixedClock;
use std::{num::NonZeroU32, time::Duration};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut clock = FixedClock::new(
        Duration::from_nanos(16_666_667),
        Duration::from_millis(250),
        NonZeroU32::new(8).ok_or("invalid step cap")?,
    )?;
    let mut ticks = 0;
    for frame in [16, 17, 16, 1000, 17] {
        let plan = clock.advance(Duration::from_millis(frame));
        ticks += plan.steps;
        println!(
            "frame={frame}ms steps={} alpha={:.3} dropped={:?}",
            plan.steps, plan.alpha, plan.dropped
        );
    }
    println!(
        "LuxuryEngine timing smoke complete: {ticks} ticks (no graphics; MCP is a separate host)"
    );
    Ok(())
}

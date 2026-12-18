//! Deterministic dashboard replay. No worker, deployment input or output files.
use super::*;
use halite::{Deployment, FOUNDRY, Goal, Job, Rank, engine::Device};

fn advance(p: &mut Progress) -> Event {
    if p.paused {
        return Event::Tick;
    }
    p.elapsed += Duration::from_millis(50);
    let t = p.elapsed.as_secs_f64();
    p.cpu += (5_000_000. * (1. + 0.06 * (t * 1.5).sin())) as u128;
    p.gpu += (12_500_000. * (1. + 0.08 * (t * 0.8).cos())) as u128;
    let (positions, device): (&[usize], _) = match p.elapsed.as_millis() {
        50 => (&[2, 7, 11], Device::Cpu),
        2000 => (&[2, 7, 11, 15], Device::Gpu),
        6000 => (&[2, 7, 18, 19], Device::Cpu),
        12000 => (&[2, 7, 11, 18, 19], Device::Gpu),
        18000 => (&[0, 1, 17, 18, 19], Device::Cpu),
        24000 => (&[0, 1, 8, 17, 18, 19], Device::Gpu),
        _ => return Event::Tick,
    };
    let mut address = [
        0x73, 0x9e, 0x1c, 0x45, 0x38, 0xb3, 0x22, 0x47, 0xf4, 0x81, 0xe2, 0xbb, 0xcd, 0x53, 0xa9,
        0xd8, 0x7a, 0xc2, 0x66, 0x34,
    ];
    for &i in positions {
        address[i] = 0;
    }
    p.best = Some(Record {
        counter: p.total() as u64,
        address,
        rank: Rank::of(&address),
        device,
    });
    Event::Record
}

pub fn run(style: CurveStyle, theme: Theme) -> Result<()> {
    let plan = Plan {
        job: Job {
            deployment: Deployment {
                deployer: FOUNDRY,
                init_code_hash: [0xab; 32],
            },
            salt_prefix: [0x45; 24],
        }
        .into(),
        goal: Goal::default(),
        target: Default::default(),
        limits: halite::engine::Limits {
            duration: Some(Duration::from_secs(30)),
            ..Default::default()
        },
    };
    let mut ui = Dashboard::enter(&plan, style, theme, None)?
        .ok_or_else(|| anyhow::anyhow!("--mock requires an interactive terminal"))?;
    let mut p = Progress::default();
    // Start with populated charts, then replay the full session on each loop.
    for _ in 0..200 {
        if advance(&mut p) == Event::Record {
            ui.view.record(&plan, &p, p.best.unwrap());
        }
        ui.view.stats.sample(&p);
    }
    ui.view.flash = None;
    loop {
        let event = advance(&mut p);
        match ui.update(&plan, event, &p)? {
            Action::Stop => return Ok(()),
            Action::TogglePause => p.paused = !p.paused,
            Action::Continue => {}
        }
        std::thread::sleep(Duration::from_millis(50));
        if p.elapsed >= Duration::from_secs(30) && !p.paused {
            p = Progress::default();
            ui.view.stats = Stats::default();
            ui.view.records.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replay_pauses_and_improves_rank() {
        let mut p = Progress {
            paused: true,
            ..Default::default()
        };
        assert_eq!(advance(&mut p), Event::Tick);
        assert_eq!(p.elapsed, Duration::ZERO);
        p.paused = false;
        let mut scores = Vec::new();
        for _ in 0..600 {
            if advance(&mut p) == Event::Record {
                scores.push(p.best.unwrap().rank.score());
            }
        }
        assert_eq!(scores.len(), 6);
        assert!(scores.windows(2).all(|w| w[0] < w[1]));
    }
}

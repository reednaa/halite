//! Ground truth always constructs the full EIP-1014 input byte by byte.

use halite::{
    Batch, Candidate, Deployment, FOUNDRY, Goal, Job, Rank,
    cpu::Cpu,
    engine::{Action, Backend, Event, Limits, Miner, Reason, Settings},
    keccak256,
};
use std::time::Duration;

fn job() -> Job {
    Job {
        deployment: Deployment {
            deployer: FOUNDRY,
            init_code_hash: keccak256(&[0]),
        },
        salt_prefix: [0; 24],
    }
}

fn custom() -> Job {
    Job {
        deployment: Deployment {
            deployer: job().address(92),
            init_code_hash: keccak256(&[0x9f; 167]),
        },
        salt_prefix: std::array::from_fn(|i| (i * 137) as u8),
    }
}

fn reference(job: Job, goal: &Goal, start: u64, len: u32) -> Option<Candidate> {
    let mut best: Option<Candidate> = None;
    for offset in 0..len {
        let counter = start + u64::from(offset);
        let addr = job.address(counter);
        if goal.is_zeros() {
            let score = Rank::of(&addr).score();
            if best.is_none_or(|b| score > b.score) {
                best = Some(Candidate { counter, score });
            }
        } else if goal.matches(&addr) {
            return Some(Candidate { counter, score: 0 });
        }
    }
    best
}

fn patterns(text: &str) -> Vec<Goal> {
    let mut goals = Vec::new();
    for n in [
        1, 2, 3, 5, 7, 8, 9, 15, 16, 17, 23, 24, 25, 31, 32, 33, 39, 40,
    ] {
        goals.push(Goal::ends(Some(&text[..n]), None).unwrap());
        goals.push(Goal::ends(None, Some(&text[40 - n..])).unwrap());
        goals.push(Goal::ends(Some(&text[..n]), Some(&text[40 - n..])).unwrap());
        goals.push(Goal::contains(&text[40 - n..]).unwrap());
    }
    for i in 0..=35 {
        goals.push(Goal::contains(&text[i..i + 5]).unwrap());
    }
    goals.push(Goal::contains("ffffffffffffffffffff").unwrap());
    goals
}

fn pattern_matrix(gpu: bool) {
    let job = custom();
    let start = 0x4321_8765_ffff_ff00;
    for (i, goal) in patterns(&hex::encode(job.address(u64::MAX - 8192)))
        .into_iter()
        .enumerate()
    {
        // Exercise hits in both SIMD lanes, in the last partial group and
        // at the start of the range. Repeat the matrix with known hits.
        let len = 129;
        let offset = [0, 1, 2, 31, 32, 63, 93, 127, 128][i % 9];
        let addr = hex::encode(job.address(start + offset));
        let goal = if i % 5 == 0 {
            goal
        } else {
            patterns(&addr).swap_remove(i)
        };
        let expected = reference(job, &goal, start, len);
        let batch = Batch::new(start, len);
        let cpu = Cpu::new(job, &goal);
        assert_eq!(cpu.search(batch, 0), expected, "CPU {goal}, index {i}");
        if gpu {
            #[cfg(target_os = "macos")]
            {
                let device = halite::metal::Gpu::new(job, &goal).unwrap();
                let result = device.stream().submit(batch, 0).unwrap().wait().unwrap();
                assert_eq!(result, expected, "GPU {goal}, index {i}");
            }
        }
    }
}

fn zero_matrix(gpu: bool) {
    for job in [job(), custom()] {
        let goal = Goal::default();
        let cpu = Cpu::new(job, &goal);
        #[cfg(target_os = "macos")]
        let device = gpu.then(|| halite::metal::Gpu::new(job, &goal).unwrap());
        #[cfg(target_os = "macos")]
        let stream = device.as_ref().map(|d| d.stream());
        for n in [
            1, 2, 3, 5, 16, 17, 31, 32, 33, 63, 64, 65, 127, 128, 129, 511, 512, 513, 1025, 65535,
            131071,
        ] {
            for start in [0, 0xdead_beef_1000_0043, u64::MAX - (n - 1) as u64] {
                let batch = Batch::new(start, n);
                let expected = reference(job, &goal, start, n).unwrap();
                for floor in [
                    0,
                    1,
                    expected.score.saturating_sub(1),
                    expected.score,
                    expected.score + 1,
                ] {
                    let answer = (expected.score >= floor).then_some(expected);
                    assert_eq!(
                        cpu.search(batch, floor),
                        answer,
                        "CPU {batch:?} floor {floor}"
                    );
                    #[cfg(target_os = "macos")]
                    if let Some(stream) = &stream {
                        let result = stream.submit(batch, floor).unwrap().wait().unwrap();
                        assert_eq!(result, answer, "GPU {batch:?} floor {floor}");
                    }
                }
            }
        }
    }
}

#[test]
fn cpu_patterns() {
    pattern_matrix(false);
}
#[test]
fn cpu_zero_counts() {
    zero_matrix(false);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires a visible Metal device"]
fn metal_patterns() {
    pattern_matrix(true);
}
#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires a visible Metal device"]
fn metal_zero_counts() {
    zero_matrix(true);
}

fn finite(backend: Backend) {
    let job = custom();
    let start = u64::from(u32::MAX) - 30_001;
    let count = 698_311;
    let target = hex::encode(job.address(start + 198_127));
    for goal in [
        Goal::default(),
        Goal::ends(Some(&target[..5]), Some(&target[37..])).unwrap(),
        Goal::contains(&target[7..14]).unwrap(),
        Goal::ends(Some("ffffffffffffffffffffffff"), None).unwrap(),
    ] {
        let expected = reference(job, &goal, start, count);
        let miner = Miner::new(
            job,
            goal.clone(),
            Settings {
                backend,
                threads: 3,
                gpu_batch: 123_457,
            },
        )
        .unwrap();
        let limits = Limits {
            start,
            attempts: Some(u64::from(count)),
            benchmark: true,
            ..Default::default()
        };
        let p = miner.run(limits, |_, _| Ok(Action::Continue)).unwrap();
        assert_eq!(p.total(), u128::from(count));
        assert_eq!(p.next, u128::from(start) + p.total());
        assert_eq!(p.reason, Some(Reason::Exhausted));
        assert_eq!(p.best.map(|r| r.counter), expected.map(|e| e.counter));
        if backend == Backend::Both {
            assert!(p.gpu > 0 && p.cpu > 0);
        }
    }
}

#[test]
fn cpu_finite() {
    finite(Backend::Cpu);
}
#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires a visible Metal device"]
fn hybrid_finite() {
    finite(Backend::Both);
}

#[test]
fn cancellation_and_pause() {
    let m = Miner::new(
        job(),
        Goal::default(),
        Settings {
            backend: Backend::Cpu,
            threads: 2,
            ..Default::default()
        },
    )
    .unwrap();
    let mut ticks = 0;
    let mut held = Duration::ZERO;
    let result = m
        .run(Limits::default(), |event, p| {
            if event != Event::Tick {
                return Ok(Action::Continue);
            }
            ticks += 1;
            match ticks {
                1 => Ok(Action::TogglePause),
                2 => {
                    assert!(p.paused);
                    held = p.elapsed;
                    Ok(Action::Continue)
                }
                3 => {
                    assert_eq!(held, p.elapsed);
                    Ok(Action::TogglePause)
                }
                _ => {
                    assert!(!p.paused);
                    Ok(Action::Stop)
                }
            }
        })
        .unwrap();
    assert!(result.total() > 0);
    assert_eq!(result.reason, Some(Reason::Stopped));
    assert_eq!(result.total(), result.next);
    let err = m
        .run(Limits::default(), |_, _| anyhow::bail!("observer error"))
        .unwrap_err();
    assert!(err.to_string().contains("observer error"));
}

#[test]
fn invalid_range_and_satisfied_incumbent() {
    let m = Miner::new(
        job(),
        Goal::default(),
        Settings {
            backend: Backend::Cpu,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        m.run(
            Limits {
                start: u64::MAX,
                attempts: Some(2),
                ..Default::default()
            },
            |_, _| Ok(Action::Continue)
        )
        .is_err()
    );
    let p = m
        .run(
            Limits {
                start: 1,
                stop_zeros: Some(2),
                incumbent: Some(0),
                ..Default::default()
            },
            |_, _| Ok(Action::Continue),
        )
        .unwrap();
    assert_eq!(p.total(), 0);
    assert_eq!(p.reason, Some(Reason::Matched));
}

fn ranked_matrix(gpu: bool) {
    let job = custom();
    let text = hex::encode(job.address(128));
    for n in [0, 1, 2, 7, 8, 9, 23, 24, 25, 39, 40] {
        let prefix = (n > 0).then_some(&text[..n]);
        for leading in [false, true] {
            let goal = if leading {
                Goal::most_leading_zeros(prefix)
            } else {
                Goal::most_zeros(prefix)
            }
            .unwrap();
            let cpu = Cpu::new(job, &goal);
            #[cfg(target_os = "macos")]
            let device = gpu.then(|| halite::metal::Gpu::new(job, &goal).unwrap());
            for len in [1, 128, 129, 32769] {
                let batch = Batch::new(0, len);
                let expected = (0..u64::from(len))
                    .filter_map(|counter| {
                        let addr = job.address(counter);
                        let s = hex::encode(addr);
                        if !s.starts_with(&text[..n]) {
                            return None;
                        }
                        let score = if leading {
                            s[n..].bytes().take_while(|&c| c == b'0').count() as u32
                        } else {
                            Rank::of(&addr).score()
                        };
                        Some(Candidate { counter, score })
                    })
                    .max_by_key(|c| (c.score, std::cmp::Reverse(c.counter)));
                let score = expected.map_or(0, |c| c.score);
                for floor in [0, score, score + 1] {
                    let answer = expected.filter(|c| c.score >= floor);
                    assert_eq!(cpu.search(batch, floor), answer, "CPU {goal} {len}");
                    if gpu {
                        #[cfg(target_os = "macos")]
                        assert_eq!(
                            device
                                .as_ref()
                                .unwrap()
                                .stream()
                                .submit(batch, floor)
                                .unwrap()
                                .wait()
                                .unwrap(),
                            answer,
                            "GPU {goal} {len}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn ranked_cpu() {
    ranked_matrix(false);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires a visible Metal device"]
fn ranked_metal() {
    ranked_matrix(true);
}

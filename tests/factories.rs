//! Exercise both optimized pipelines against byte-oriented Keccak.
use halite::{
    Batch, CREATE3_PROXY_HASH, CREATEX, Candidate, Deployment, Factory, FactoryJob, Goal, Method,
    SaltDerivation, checksum, cpu::Cpu, keccak256,
};

fn jobs() -> Vec<FactoryJob> {
    let deployment = Deployment {
        deployer: [0x31; 20],
        init_code_hash: keccak256(b"init"),
    };
    let mut jobs = Vec::new();
    for method in [Method::Create2, Method::Create3] {
        // Empty input, lane splits, ABI words, rate boundaries and
        // multi-block prefixes exercise different generated shaders.
        let sizes = [0, 1, 3, 20, 32, 64, 103, 104, 105, 106, 107, 108, 136, 247];
        for size in std::iter::once(None).chain(sizes.map(Some)) {
            let derivation = match size {
                None => SaltDerivation::Raw,
                Some(n) => SaltDerivation::Keccak((0..n).map(|i| (i * 17) as u8).collect()),
            };
            let factory = Factory {
                deployment,
                method,
                derivation,
            };
            jobs.push(factory.job([0x67; 24]).unwrap());
        }
    }
    jobs
}

fn expected(job: &FactoryJob, goal: &Goal, start: u64, len: u32) -> Option<Candidate> {
    (0..len)
        .filter_map(|i| {
            let counter = start + u64::from(i);
            let address = job.address(counter);
            goal.matches(&address).then(|| Candidate {
                counter,
                score: goal.score(&address),
            })
        })
        .max_by_key(|c| (c.score, std::cmp::Reverse(c.counter)))
}

#[test]
fn factory_cpu() {
    for job in jobs() {
        let start = u64::MAX - 128;
        let target = hex::encode(job.address(start + 83));
        for goal in [
            Goal::default(),
            Goal::ends(Some(&target), None).unwrap(),
            Goal::most_leading_zeros(Some(&target[..1])).unwrap(),
            Goal::contains(&target[9..20]).unwrap(),
        ] {
            let cpu = Cpu::new(job.clone(), &goal);
            for len in [1, 7, 83, 84, 129] {
                let batch = Batch::new(start, len);
                assert_eq!(cpu.search(batch, 0), expected(&job, &goal, start, len));
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires a visible Metal device"]
fn factory_metal() {
    for job in jobs() {
        let goal = Goal::default();
        let gpu = halite::metal::Gpu::new(job.clone(), &goal).unwrap();
        let stream = gpu.stream();
        for (start, len) in [(0, 7), (0xabcdef01_23456789, 1025), (u64::MAX - 128, 129)] {
            let batch = Batch::new(start, len);
            let result = stream.submit(batch, 0).unwrap().wait().unwrap();
            assert_eq!(result, expected(&job, &goal, start, len));
        }
    }
}

// These addresses were checked with deployCreate2 and deployCreate3 on
// the upstream CreateX contract in a local EVM, using chain 8453 and
// msg.sender = 0x1111...1111. Guarded salts were checked with cast keccak.
#[test]
fn createx_deployments() {
    let mut id = [0; 32];
    id[30..].copy_from_slice(&8453_u16.to_be_bytes());
    let init = hex::decode("6001600c60003960016000f300").unwrap();
    for (caller, chain, guarded, create2, create3) in [
        (
            false,
            false,
            "45f50b5fab59694543f081ed9e192fc447b49501216272b6ff6b3111e2700bfa",
            "0x749B4b82A6cb2C52aE9240e4d6b21fB894098BB3",
            "0x2fd2abc41787080Eb625D3C865973B262c5EAffc",
        ),
        (
            true,
            false,
            "8779197e054fb786bc2e9d559db9928db27b744defe000dd8b3624c02fa6857c",
            "0x583b7A47b90D6Fd1a83b39B7f15F1D26400195d3",
            "0xbA324E2DD9cB48d4CC9f175F9ce6F7207F29D906",
        ),
        (
            false,
            true,
            "3aafa972568a6a2be67649db932b1b7bfc777a826c4934fd8ec8949e0eff318d",
            "0xdCa2d51b2b40DbF97567EF7a63054ab5577A5011",
            "0xaAC5467eB70515280c01e6501c36C8c90CC5be09",
        ),
        (
            true,
            true,
            "672ae06d9d5df0cfc7b527d5b11dac25b4172ce63f0e3719fa46a7548d8c342f",
            "0xe629777555759e92EADe5A905675ff7C19e51841",
            "0x9778B8dB1B0BD0992587e937Bd7A8172C9B47BC9",
        ),
    ] {
        let guard = SaltDerivation::CreateX {
            caller: caller.then_some([0x11; 20]),
            chain_id: chain.then_some(id),
        };
        let mut prefix = guard.salt_prefix();
        prefix[21..].copy_from_slice(&[0x12, 0x34, 0x56]);
        for (factory, expected) in [
            (Factory::create2(CREATEX, keccak256(&init)), create2),
            (Factory::create3(CREATEX), create3),
        ] {
            let job = factory.with_derivation(guard.clone()).job(prefix).unwrap();
            let counter = 0xffabcdfefefdfcfb;
            let raw = job.salt(counter);
            assert_eq!(hex::encode(job.effective_salt(counter)), guarded);
            assert_eq!(checksum(&job.address(counter)), expected);
            assert_eq!(job.factory().address(&raw).unwrap(), job.address(counter));
            let goal = Goal::ends(Some(expected), None).unwrap();
            let hit = Cpu::new(job, &goal)
                .search(Batch::new(counter - 7, 11), 0)
                .unwrap();
            assert_eq!(hit.counter, counter);
        }
    }
}

#[test]
fn custom_derivation_uses_exact_concatenation() {
    let proxy = hex::decode("67363d3d37363d34f03d5260086018f3").unwrap();
    assert_eq!(keccak256(&proxy), CREATE3_PROXY_HASH);
    let salt = [0x55; 32];
    for n in [
        0, 1, 20, 32, 64, 103, 104, 105, 107, 108, 135, 136, 137, 1024,
    ] {
        let bytes: Vec<u8> = (0..n).map(|i| i as u8).collect();
        let mut factory =
            Factory::create3([0xab; 20]).with_derivation(SaltDerivation::Keccak(bytes.clone()));
        factory.deployment.init_code_hash = [0x77; 32];
        let derived = keccak256(&[bytes.as_slice(), &salt].concat());
        assert_eq!(factory.effective_salt(&salt).unwrap(), derived);
        let proxy = factory.deployment.address(&derived);
        let rlp = [&[0xd6, 0x94][..], &proxy, &[1]].concat();
        assert_eq!(factory.address(&salt).unwrap(), keccak256(&rlp)[12..]);
    }
}

#[test]
fn createx_salt_layout() {
    let make = |caller, chain_id| {
        Factory::create3(CREATEX).with_derivation(SaltDerivation::CreateX { caller, chain_id })
    };
    let caller = [0x11; 20];
    let mut raw = [0; 32];
    let plain = make(None, None);
    let bound = make(Some(caller), None);
    let chain = make(None, Some([0x42; 32]));
    assert!(make(Some([0; 20]), None).address(&raw).is_err());
    assert!(bound.address(&raw).is_err());
    assert!(chain.address(&raw).is_err());
    raw[20] = 2;
    assert!(plain.address(&raw).is_err());
    raw[..20].copy_from_slice(&caller);
    assert!(bound.address(&raw).is_err());
    // When the sender field is unrelated to the caller, CreateX takes
    // the unprotected branch even for a non-boolean byte 21.
    assert_eq!(plain.effective_salt(&raw).unwrap(), keccak256(&raw));
    raw[20] = 1;
    assert!(bound.address(&raw).is_err());
    assert!(chain.address(&raw).is_err());
    let mut wrong_proxy = plain;
    wrong_proxy.deployment.init_code_hash = [0xab; 32];
    assert!(wrong_proxy.address(&raw).is_err());
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires a visible Metal device"]
fn factory_hybrid_across_carry() {
    use halite::engine::{Action, Backend, Limits, Miner, Settings};

    let factory = Factory::create3(CREATEX).with_derivation(SaltDerivation::CreateX {
        caller: Some([0x34; 20]),
        chain_id: Some([0x12; 32]),
    });
    let prefix = factory.derivation.salt_prefix();
    let job = factory.job(prefix).unwrap();
    let start = 0x1122_3344_fffe_fff9;
    let len = 400_003;
    let text = hex::encode(job.address(start + 99_151));
    for goal in [
        Goal::default(),
        Goal::most_leading_zeros(Some(&text[..2])).unwrap(),
        Goal::contains(&text[3..19]).unwrap(),
        Goal::ends(Some(&text[..13]), Some(&text[33..])).unwrap(),
    ] {
        let miner = Miner::new(
            job.clone(),
            goal.clone(),
            Settings {
                backend: Backend::Both,
                threads: 1,
                gpu_batch: 8191,
            },
        )
        .unwrap();
        let progress = miner
            .run(
                Limits {
                    start,
                    attempts: Some(u64::from(len)),
                    benchmark: true,
                    ..Default::default()
                },
                |_, _| Ok(Action::Continue),
            )
            .unwrap();
        assert!(progress.cpu > 0 && progress.gpu > 0);
        assert_eq!(progress.total(), u128::from(len));
        let winner = expected(&job, &goal, start, len).unwrap();
        let hit = progress.best.unwrap();
        assert_eq!(hit.counter, winner.counter);
        assert_eq!(hit.address, job.address(winner.counter));
    }
}

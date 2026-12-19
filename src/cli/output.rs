use super::checkpoint::Plan;
use anyhow::Result;
use halite::{
    Address, Factory, Goal, Method, Rank, Salt, SaltDerivation, checksum,
    engine::{Device, Miner, Progress, Reason},
};
use serde_json::{Value, json};
use std::io::Write;

pub fn thermal() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        use objc2_foundation::{NSProcessInfo, NSProcessInfoThermalState as T};
        objc2::rc::autoreleasepool(|_| match NSProcessInfo::processInfo().thermalState() {
            T::Nominal => "nominal",
            T::Fair => "fair",
            T::Serious => "serious",
            T::Critical => "critical",
            _ => "unknown",
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        "unknown"
    }
}

pub fn device(source: Device) -> &'static str {
    match source {
        Device::Cpu => "CPU",
        Device::Gpu => "GPU",
        Device::Checkpoint => "checkpoint",
    }
}

pub fn rank_line(goal: &Goal, addr: &Address) -> String {
    if goal.is_leading() {
        let n = goal.zero_run(addr);
        let unit = if n == 1 { "digit" } else { "digits" };
        let location = if goal.ranked_prefix() == Some("") {
            "at address start"
        } else {
            "after prefix"
        };
        return format!("{n} zero {unit} {location}");
    }
    let r = Rank::of(addr);
    let bytes = |n: u8| if n == 1 { "byte" } else { "bytes" };
    let pairs = if r.pairs == 1 { "pair" } else { "pairs" };
    format!(
        "{} zero {}  ·  {} {}  ·  {} edge {}  ·  {} leading",
        r.total,
        bytes(r.total),
        r.pairs,
        pairs,
        r.ends,
        bytes(r.ends),
        r.leading
    )
}

pub fn threads(n: usize) -> String {
    match n {
        0 => "off".into(),
        1 => "1 thread".into(),
        _ => format!("{n} threads"),
    }
}

pub fn speed(rate: f64) -> String {
    if rate >= 1e9 {
        format!("{:.3} GH/s", rate / 1e9)
    } else if rate >= 1e6 {
        format!("{:.2} MH/s", rate / 1e6)
    } else if rate >= 1e3 {
        format!("{:.1} kH/s", rate / 1e3)
    } else {
        format!("{:.0} H/s", rate)
    }
}

pub fn elapsed(seconds: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

pub fn rate(n: u128, state: &Progress) -> f64 {
    n as f64 / state.elapsed.as_secs_f64().max(1e-9)
}

pub fn grouped(n: u128) -> String {
    let raw = n.to_string();
    let mut s = String::with_capacity(raw.len() * 4 / 3);
    for (i, c) in raw.chars().enumerate() {
        if i > 0 && (raw.len() - i).is_multiple_of(3) {
            s.push(',');
        }
        s.push(c);
    }
    s
}

fn describe(data: &mut Value, factory: &Factory) {
    let deployment = factory.deployment;
    data["deployer"] = json!(checksum(&deployment.deployer));
    let hash = json!(format!("0x{}", hex::encode(deployment.init_code_hash)));
    match factory.method {
        Method::Create2 => {
            data["method"] = json!("create2");
            data["init_code_hash"] = hash;
        }
        Method::Create3 => {
            data["method"] = json!("create3");
            data["proxy_init_code_hash"] = hash;
        }
    }
    data["salt_derivation"] = match &factory.derivation {
        SaltDerivation::Raw => json!("raw"),
        SaltDerivation::Keccak(prefix) => {
            data["salt_hash_prefix"] = json!(format!("0x{}", hex::encode(prefix)));
            json!("keccak")
        }
        SaltDerivation::CreateX { caller, chain_id } => {
            data["caller"] = json!(caller.as_ref().map(checksum));
            data["chain_id"] = json!(chain_id.map(|id| format!("0x{}", hex::encode(id))));
            json!("createx")
        }
    };
}

pub fn factory_label(factory: &Factory) -> &'static str {
    match (&factory.derivation, factory.method) {
        (SaltDerivation::Raw, Method::Create2) => "CREATE2",
        (SaltDerivation::Raw, Method::Create3) => "CREATE3",
        (SaltDerivation::CreateX { .. }, Method::Create2) => "CreateX CREATE2",
        (SaltDerivation::CreateX { .. }, Method::Create3) => "CreateX CREATE3",
        (SaltDerivation::Keccak(_), Method::Create2) => "CREATE2 + derived salt",
        (SaltDerivation::Keccak(_), Method::Create3) => "CREATE3 + derived salt",
    }
}

fn details(addr: &Address, salt: &Salt, goal: &Goal, factory: &Factory, effective: &Salt) -> Value {
    let rank = Rank::of(addr);
    let mut data = json!({
        "address":checksum(addr),
        "salt":format!("0x{}",hex::encode(salt)),
        "zero_bytes":rank.total,
        "connected_pairs":rank.pairs,
        "leading_zeros":rank.leading,
        "trailing_zeros":addr.iter().rev().take_while(|&&x|x==0).count(),
        "score":rank.score(),
    });
    if factory.derivation != SaltDerivation::Raw {
        data["effective_salt"] = json!(format!("0x{}", hex::encode(effective)));
    }
    if factory.method == Method::Create3 {
        data["proxy"] = json!(checksum(&factory.deployment.address(effective)));
    }
    if goal.is_ranked() {
        data["zero_run_digits"] = json!(goal.zero_run(addr));
        data["score"] = json!(goal.score(addr));
    }
    data
}

pub fn report(plan: &Plan, miner: &Miner, state: &Progress) -> Value {
    let job = &plan.job;
    let best = state.best.map(|r| {
        let mut data = details(
            &r.address,
            &job.salt(r.counter),
            &plan.goal,
            job.factory(),
            &job.effective_salt(r.counter),
        );
        data["counter"] = json!(r.counter);
        data["device"] = json!(device(r.device));
        data
    });
    let reason = state.reason.map(|r| match r {
        Reason::Matched => "matched",
        Reason::TimedOut => "time_limit",
        Reason::Exhausted => "exhausted",
        Reason::Stopped => "stopped",
    });
    let mut data = json!({
        "salt_prefix":format!("0x{}",hex::encode(job.salt_prefix())),
        "goal":plan.goal.to_string(),
        "benchmark":plan.limits.benchmark,
        "start":plan.limits.start,
        "next_counter":u64::try_from(state.next).ok(),
        "elapsed_seconds":state.elapsed.as_secs_f64(),
        "attempts":state.total(),
        "salts_per_second":rate(state.total(),state),
        "cpu_threads":miner.threads(),"cpu_attempts":state.cpu,
        "cpu_salts_per_second":rate(state.cpu,state),
        "gpu":miner.gpu_name(),"gpu_attempts":state.gpu,
        "gpu_salts_per_second":rate(state.gpu,state),
        "thermal_state":thermal(),
        "reason":reason,
        "best":best,
    });
    describe(&mut data, job.factory());
    data
}

pub fn append(file: &mut impl Write, plan: &Plan, miner: &Miner, state: &Progress) -> Result<()> {
    let mut bytes = serde_json::to_vec(&report(plan, miner, state))?;
    bytes.push(b'\n');
    file.write_all(&bytes)?;
    file.flush()?;
    Ok(())
}

fn verification(factory: &Factory, effective: &Salt) {
    let deployment = factory.deployment;
    if factory.derivation != SaltDerivation::Raw {
        println!("Effective 0x{}", hex::encode(effective));
    }
    let inputs = format!(
        "{} --init-code-hash 0x{} --salt 0x{}",
        checksum(&deployment.deployer),
        hex::encode(deployment.init_code_hash),
        hex::encode(effective)
    );
    if factory.method == Method::Create3 {
        println!("Proxy     {}", checksum(&deployment.address(effective)));
        println!(r#"Verify    cast compute-address "$(cast compute-address {inputs})" --nonce 1"#);
    } else {
        println!("Verify    cast create2 --deployer {inputs}");
    }
}

pub fn verify(factory: Factory, salt: Salt, goal: &Goal, json: bool) -> Result<()> {
    let effective = factory.effective_salt(&salt)?;
    let a = factory.address_from_effective_salt(&effective);
    if json {
        let mut data = details(&a, &salt, goal, &factory, &effective);
        describe(&mut data, &factory);
        data["matches"] = json!(goal.matches(&a));
        writeln!(std::io::stdout(), "{data}")?;
    } else {
        println!("Address   {}", checksum(&a));
        println!("Salt      0x{}", hex::encode(salt));
        println!("Rank      {}", rank_line(goal, &a));
        if goal.ranked_prefix() != Some("") {
            println!("Match     {} ({goal})", goal.matches(&a));
        }
        verification(&factory, &effective);
    }
    Ok(())
}

pub fn configuration(t: halite::engine::optimise::Tuning, gpu: bool) -> String {
    let mut parts = Vec::new();
    if t.workers > 0 {
        parts.push(format!(
            "{} CPU workers × {} at {}%",
            t.workers, t.cpu_batch, t.cpu_load
        ));
    }
    if gpu {
        parts.push(format!(
            "GPU {} × {} at {}%",
            t.gpu_batch, t.depth, t.gpu_load
        ));
    }
    parts.join(" · ")
}

pub fn summary(
    plan: &Plan,
    miner: &Miner,
    state: &Progress,
    json: bool,
    tuning: Option<halite::engine::optimise::Status>,
) -> Result<()> {
    if json {
        let mut data = report(plan, miner, state);
        if let Some(s) = tuning {
            data["optimiser"] = json!(s);
        }
        writeln!(std::io::stdout(), "{}", data)?;
        return Ok(());
    }
    let t = state.elapsed.as_secs_f64();
    println!(
        "{} salts in {t:.3}s · {} average",
        grouped(state.total()),
        speed(rate(state.total(), state))
    );
    if let Some(s) = tuning {
        println!(
            "Optimiser {:?} · {} trials · {} accepted",
            s.phase, s.trials, s.accepted
        );
        if s.baseline_rate > 0. {
            println!(
                "Best      {} · {} (baseline {})",
                configuration(s.best, miner.gpu_name().is_some()),
                speed(s.best_rate),
                speed(s.baseline_rate)
            );
        }
    }
    if miner.threads() > 0 {
        println!(
            "CPU       {} · {} · {} salts",
            speed(rate(state.cpu, state)),
            threads(miner.threads()),
            grouped(state.cpu)
        );
    }
    if let Some(gpu) = miner.gpu_name() {
        println!(
            "GPU       {} · {} · {} salts",
            speed(rate(state.gpu, state)),
            gpu,
            grouped(state.gpu)
        );
    }
    println!("Search    {} · thermal {}", plan.goal, thermal());
    if let Some(hit) = state.best {
        let salt = plan.job.salt(hit.counter);
        println!("Address   {}", checksum(&hit.address));
        println!("Salt      0x{}", hex::encode(salt));
        if plan.goal.is_ranked() {
            println!("Rank      {}", rank_line(&plan.goal, &hit.address));
        }
        verification(plan.job.factory(), &plan.job.effective_salt(hit.counter));
    } else {
        println!("No match in the searched range.");
    }
    if state.next <= u128::from(u64::MAX) {
        println!(
            "Continue  --salt-prefix 0x{} --start {}",
            hex::encode(plan.job.salt_prefix()),
            state.next
        );
    }
    Ok(())
}

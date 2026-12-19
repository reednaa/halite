mod args;
mod checkpoint;
mod dashboard;
mod factory;
mod output;
mod tuning;
use halite::engine::optimise::{Command, Phase};

use anyhow::{Context, Result, ensure};
use args::Cli;
use checkpoint::{Checkpoint, Plan};
use clap::Parser;
use halite::{
    checksum,
    engine::{Action, Event, Miner},
};
use signal_hook::{
    consts::{SIGHUP, SIGINT, SIGTERM},
    flag,
};
use std::{
    fs::File,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

pub fn run() -> Result<()> {
    let cli = Cli::parse();
    if cli.mock {
        return dashboard::mock::run(cli.curve_style, cli.theme);
    }
    if let Some((factory, salt)) = cli.verify()? {
        return output::verify(factory, salt, &cli.target.goal()?, cli.json);
    }
    let (plan, mut checkpoint) = Plan::new(&cli)?;
    plan.limits.check(&plan.goal)?;
    if let (Some(log), Some(saved)) = (&cli.output, cli.checkpoint.as_ref().or(cli.resume.as_ref()))
    {
        ensure!(
            log != saved,
            "output and checkpoint must be different files"
        );
    }
    let miner = Miner::new(plan.job.clone(), plan.goal.clone(), cli.settings())?;
    if let Some(path) = &cli.checkpoint {
        checkpoint = Some(Checkpoint::create(path, &plan)?);
    }
    let mut log = if let Some(path) = &cli.output {
        let file = File::options()
            .create(true)
            .append(true)
            .open(path)
            .with_context(|| format!("opening {}", path.display()))?;
        #[cfg(unix)]
        if let Some(saved) = &checkpoint {
            saved.check_log(&file)?;
        }
        Some(file)
    } else {
        None
    };
    let stop = Arc::new(AtomicBool::new(false));
    for signal in [SIGINT, SIGTERM, SIGHUP] {
        flag::register(signal, stop.clone()).context("installing signal handler")?;
    }
    let mut ui = if cli.json || cli.no_tui {
        None
    } else {
        dashboard::Dashboard::open(&plan, &miner, cli.curve_style, cli.theme)?
    };
    let mut last = Instant::now();
    if !cli.json && ui.is_none() {
        eprintln!(
            "Mining {} · {} · {} CPU threads · {}",
            output::factory_label(plan.job.factory()),
            plan.goal,
            miner.threads(),
            if miner.gpu_pending() {
                "Metal starting".into()
            } else {
                miner.gpu_name().unwrap_or_else(|| "GPU off".into())
            }
        );
    }
    let mut reported = false;
    let mut cache = None;
    let mut pending = cli.optimising();
    let mut final_status: Option<halite::engine::optimise::Status> = None;
    let mut last_phase = None;
    let mut cache_error = None;
    let state = miner.run_adaptive(plan.limits, cli.tuning(), |event, state, status| {
        let mut command = Command::Continue;
        if status.phase != Phase::Off {
            if !cli.json
                && ui.is_none()
                && let Some(previous) = final_status
                && status.trials > previous.trials
            {
                let result = if status.accepted > previous.accepted {
                    "Accepted"
                } else {
                    "Reverted"
                };
                eprintln!("OPT {result} · best {}", output::speed(status.best_rate));
            }
            final_status = Some(*status);
            if !cli.json && ui.is_none() && last_phase != Some(status.phase) {
                let t = status.current;
                eprintln!(
                    "OPT {:?} · {} · {} accepted / {} trials",
                    status.phase,
                    output::configuration(t, miner.gpu_name().is_some()),
                    status.accepted,
                    status.trials
                );
                last_phase = Some(status.phase);
            }
        }
        if ui.is_none()
            && !reported
            && let Some(reason) = miner.fallback()
        {
            eprintln!("Metal unavailable, using CPU only ({reason})");
            reported = true;
        }
        if event == Event::Record
            && let Some(out) = &mut log
        {
            output::append(out, &plan, &miner, state).context("saving verified record")?;
        }
        if let Some(cp) = &mut checkpoint {
            cp.update(&plan, state, event != Event::Tick)?;
        }
        if !cli.json && ui.is_none() {
            if event == Event::Record
                && let Some(r) = state.best
            {
                eprintln!(
                    "{}  {}  {}  0x{}",
                    output::elapsed(state.elapsed.as_secs()),
                    output::device(r.device),
                    checksum(&r.address),
                    hex::encode(plan.job.salt(r.counter))
                );
            }
            if last.elapsed() >= Duration::from_secs(5) && event != Event::Finished {
                eprintln!(
                    "{}  {}  {} salts  {}",
                    output::elapsed(state.elapsed.as_secs()),
                    output::speed(output::rate(state.total(), state)),
                    output::grouped(state.total()),
                    output::thermal()
                );
                last = Instant::now();
            }
        }
        let action = if let Some(ui) = &mut ui {
            ui.refresh_gpu(&miner);
            let action = ui.adaptive_update(&plan, event, state, *status)?;
            command = ui.command();
            action
        } else {
            Action::Continue
        };
        if matches!(command, Command::Start { .. }) {
            pending = true;
            command = Command::Continue;
        }
        if pending && !miner.gpu_pending() && event != Event::Finished {
            pending = false;
            let mut seed = None;
            if status.phase == Phase::Off {
                cache = tuning::Cache::new(&cli, &miner, &plan);
            }
            if status.phase == Phase::Off
                && let Some(c) = &cache
            {
                if cli.optimise_reset {
                    cache_error = c.reset().err();
                } else {
                    seed = c.load();
                }
            }
            command = Command::Start {
                once: cli.optimise_once && status.phase == Phase::Off,
                seed,
            };
        } else if matches!(command, Command::Reset)
            && let Some(c) = &cache
        {
            cache_error = c.reset().err();
        }
        Ok((
            if stop.load(Ordering::Relaxed) {
                Action::Stop
            } else {
                action
            },
            command,
        ))
    })?;
    drop(ui);
    if !reported && let Some(reason) = miner.fallback() {
        eprintln!("Metal unavailable, using CPU only ({reason})");
    }
    if let (Some(c), Some(s)) = (cache, final_status)
        && s.trials > 0
        && let Err(e) = c.save(s.best)
    {
        cache_error = Some(e);
    }
    if let Some(e) = cache_error {
        eprintln!("Could not update optimiser cache: {e}");
    }
    output::summary(&plan, &miner, &state, cli.json, final_status)
}

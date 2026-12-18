mod args;
mod checkpoint;
mod dashboard;
mod factory;
mod output;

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
    let state = miner.run(plan.limits, |event, state| {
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
            ui.update(&plan, event, state)?
        } else {
            Action::Continue
        };
        Ok(if stop.load(Ordering::Relaxed) {
            Action::Stop
        } else {
            action
        })
    })?;
    drop(ui);
    if !reported && let Some(reason) = miner.fallback() {
        eprintln!("Metal unavailable, using CPU only ({reason})");
    }
    output::summary(&plan, &miner, &state, cli.json)
}

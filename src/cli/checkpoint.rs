//! Atomic snapshots. The earliest unfinished counter is always a safe
//! restart point, including when later batches returned new records first.

use super::args::{Cli, Target, fixed};
use super::factory::FactoryOptions;
use anyhow::{Context, Result, ensure};
use halite::{
    Deployment, FactoryJob, Goal, Salt, checksum,
    engine::{Limits, Progress},
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{BufReader, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    factory: Option<FactoryOptions>,
    deployer: String,
    init_code_hash: String,
    salt_prefix: String,
    target: Target,
    next_counter: u128,
    best: Option<Hit>,
}

#[derive(Serialize, Deserialize)]
struct Hit {
    address: String,
    salt: String,
    zero_bytes: u8,
    score: u32,
}

pub struct Plan {
    pub job: FactoryJob,
    pub goal: Goal,
    pub limits: Limits,
    pub target: Target,
}

impl Plan {
    pub fn new(cli: &Cli) -> Result<(Self, Option<Checkpoint>)> {
        if let Some(path) = cli.resume.as_deref() {
            let handle =
                lock(File::open(path).with_context(|| format!("opening {}", path.display()))?)?;
            let saved: Saved =
                serde_json::from_reader(BufReader::new(&handle)).context("invalid checkpoint")?;
            ensure!(
                matches!((saved.version, &saved.factory), (1, None) | (2, Some(_))),
                "unsupported or incomplete checkpoint version"
            );
            let options = saved.factory.unwrap_or_default();
            ensure!(
                saved.version == 1
                    || options.create3
                    || options.createx
                    || options.salt_hash_prefix.is_some(),
                "missing factory settings in version 2 checkpoint"
            );
            ensure!(
                options.createx || options.caller.is_none(),
                "unexpected checkpoint caller"
            );
            let deployment = Deployment {
                deployer: fixed("checkpoint deployer", &saved.deployer)?,
                init_code_hash: fixed("checkpoint init code hash", &saved.init_code_hash)?,
            };
            let job = options
                .resolve(deployment)?
                .job(fixed("checkpoint salt prefix", &saved.salt_prefix)?)?;
            let goal = saved.target.goal()?;
            let mut limits = cli.limits();
            limits.start = u64::try_from(saved.next_counter)
                .context("checkpoint has exhausted its 64-bit counter")?;
            if let Some(hit) = saved.best {
                let salt: Salt = fixed("checkpoint salt", &hit.salt)?;
                let counter = u64::from_be_bytes(salt[24..].try_into().unwrap());
                let address = job.address(counter);
                ensure!(
                    job.salt(counter) == salt
                        && checksum(&address) == hit.address
                        && goal.matches(&address),
                    "checkpoint result does not match the deployment and search"
                );
                if goal.is_ranked() {
                    limits.incumbent = Some(counter);
                }
            }
            let plan = Self {
                job,
                goal,
                limits,
                target: saved.target,
            };
            return Ok((
                plan,
                Some(Checkpoint {
                    path: path.canonicalize()?,
                    handle,
                    last: Instant::now(),
                }),
            ));
        }
        Ok((
            Self {
                job: cli.job()?,
                goal: cli.target.goal()?,
                limits: cli.limits(),
                target: cli.target.clone(),
            },
            None,
        ))
    }

    fn data(&self, state: &Progress) -> Result<Vec<u8>> {
        let factory = FactoryOptions::saved(self.job.factory());
        let saved = Saved {
            version: if factory.is_some() { 2 } else { 1 },
            factory,
            deployer: checksum(&self.job.factory().deployment.deployer),
            init_code_hash: format!(
                "0x{}",
                hex::encode(self.job.factory().deployment.init_code_hash)
            ),
            salt_prefix: format!("0x{}", hex::encode(self.job.salt_prefix())),
            target: self.target.clone(),
            next_counter: state.next,
            best: state.best.map(|r| Hit {
                address: checksum(&r.address),
                salt: format!("0x{}", hex::encode(self.job.salt(r.counter))),
                zero_bytes: r.rank.total,
                score: if self.goal.is_leading() {
                    self.goal.zero_run(&r.address)
                } else {
                    r.rank.score()
                },
            }),
        };
        let mut bytes = serde_json::to_vec_pretty(&saved)?;
        bytes.push(b'\n');
        Ok(bytes)
    }
}

pub struct Checkpoint {
    path: PathBuf,
    handle: File,
    last: Instant,
}

fn lock(file: File) -> Result<File> {
    file.try_lock()
        .context("locking checkpoint, another process may be using it")?;
    Ok(file)
}

impl Checkpoint {
    /// Check open handles so alternate paths, symlinks and hard links
    /// cannot turn an append to the record log into a corrupt checkpoint.
    #[cfg(unix)]
    pub fn check_log(&self, file: &File) -> Result<()> {
        use std::os::unix::fs::MetadataExt;
        let a = self.handle.metadata()?;
        let b = file.metadata()?;
        ensure!(
            (a.dev(), a.ino()) != (b.dev(), b.ino()),
            "output and checkpoint must be different files"
        );
        Ok(())
    }

    pub fn create(path: &Path, plan: &Plan) -> Result<Self> {
        let bytes = plan.data(&Progress {
            next: plan.limits.start as u128,
            ..Default::default()
        })?;
        let mut handle = lock(File::create_new(path).with_context(|| {
            format!(
                "creating {} (use --resume for an existing checkpoint)",
                path.display()
            )
        })?)?;
        handle.write_all(&bytes)?;
        handle.sync_data()?;
        Ok(Self {
            path: path.into(),
            handle,
            last: Instant::now(),
        })
    }

    pub fn update(&mut self, plan: &Plan, state: &Progress, force: bool) -> Result<()> {
        if !force && self.last.elapsed() < Duration::from_secs(10) {
            return Ok(());
        }
        let bytes = plan.data(state)?;
        let temp = self
            .path
            .with_extension(format!("{}.tmp", std::process::id()));
        let mut next = lock(
            File::create_new(&temp)
                .with_context(|| format!("creating temporary checkpoint {}", temp.display()))?,
        )?;
        let mut write = || -> Result<()> {
            next.write_all(&bytes)?;
            next.sync_data()?;
            fs::rename(&temp, &self.path)?;
            Ok(())
        };
        if let Err(err) = write() {
            let _ = fs::remove_file(&temp);
            return Err(err).context("saving checkpoint");
        }
        self.handle = next;
        self.last = Instant::now();
        Ok(())
    }
}

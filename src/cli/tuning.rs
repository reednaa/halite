//! Cache only the winning settings. Re-measure throughput on every run.
use super::{args::Cli, checkpoint::Plan};
use halite::engine::{
    Miner,
    optimise::{Options, Tuning},
};
use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::PathBuf,
};

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub enum Profile {
    Performance,
    Balanced,
    Background,
}

impl Cli {
    pub fn tuning(&self) -> Options {
        let (cpu, gpu) = match self.optimise_profile {
            Profile::Performance => (100, 100),
            Profile::Balanced => (85, 90),
            Profile::Background => (50, 50),
        };
        Options {
            pin_workers: self.threads.is_some(),
            pin_batch: self.gpu_batch.is_some(),
            cpu_load: Some(self.max_cpu_load.unwrap_or(cpu)),
            gpu_load: Some(self.max_gpu_load.unwrap_or(gpu)),
        }
    }
}

pub struct Cache(PathBuf);

impl Cache {
    pub fn new(cli: &Cli, miner: &Miner, plan: &Plan) -> Option<Self> {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        let dir = if cfg!(target_os = "macos") {
            home.join("Library/Application Support/Halite/tuning")
        } else {
            home.join(".cache/halite/tuning")
        };
        let mut key = DefaultHasher::new();
        let factory = plan.job.factory();
        let settings = cli.settings();
        format!(
            "v1-{}-{:?}-{:?}-{:?}-{:?}-{}-{:?}-{}",
            env!("CARGO_PKG_VERSION"),
            settings,
            cli.tuning(),
            factory.method,
            std::mem::discriminant(&factory.derivation),
            plan.goal,
            miner.gpu_name(),
            miner.threads()
        )
        .hash(&mut key);
        #[cfg(target_os = "macos")]
        {
            use std::process::Command;
            if let Ok(cpu) = Command::new("/usr/sbin/sysctl")
                .args(["-n", "machdep.cpu.brand_string"])
                .output()
            {
                cpu.stdout.hash(&mut key);
            }
            if let Ok(power) = Command::new("/usr/bin/pmset").args(["-g", "batt"]).output() {
                power.stdout.split(|b| *b == b'\n').next().hash(&mut key);
            }
        }
        Some(Self(dir.join(format!("{:016x}.json", key.finish()))))
    }

    pub fn load(&self) -> Option<Tuning> {
        serde_json::from_slice(&fs::read(&self.0).ok()?).ok()
    }

    pub fn reset(&self) -> io::Result<()> {
        match fs::remove_file(&self.0) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }

    pub fn save(&self, best: Tuning) -> io::Result<()> {
        fs::create_dir_all(self.0.parent().unwrap())?;
        let temp = self.0.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&temp, serde_json::to_vec(&best)?)?;
        fs::rename(temp, &self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cache_round_trip_and_reset() {
        let path = std::env::temp_dir().join(format!("halite-tuning-{}.json", std::process::id()));
        let cache = Cache(path);
        let value = Tuning {
            workers: 3,
            cpu_load: 90,
            cpu_batch: 65536,
            gpu_load: 100,
            gpu_batch: 1 << 20,
            depth: 4,
        };
        cache.save(value).unwrap();
        assert_eq!(cache.load(), Some(value));
        fs::write(&cache.0, b"invalid").unwrap();
        assert_eq!(cache.load(), None);
        cache.reset().unwrap();
        assert!(!cache.0.exists());
    }
}

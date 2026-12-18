use anyhow::{Context, Result, bail, ensure};
use clap::{Args, Parser, ValueEnum};
use halite::{
    Address, Deployment, FOUNDRY, Goal, Job, Salt,
    engine::{Backend, Limits, Settings},
    keccak256,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read},
    path::PathBuf,
    time::Duration,
};

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Mode {
    Auto,
    Cpu,
    Gpu,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum CurveStyle {
    Braille,
    Blended,
}

#[derive(Debug, Parser)]
#[command(name="halite",arg_required_else_help=true,version,about="Mine EVM CREATE2 addresses on Apple Silicon",long_about=None,
after_help="Examples
  halite --init-code 0x60006000f3 --prefix cafe --postfix 0
  halite --init-code-hash <32-BYTE-HEX> --contains 12345
  halite --init-code-file init.hex --most-zeros --checkpoint run.json
  halite --resume run.json
  halite --benchmark --seconds 30

Use the complete creation bytecode with constructor arguments. Searches are local.
In a terminal, Space pauses and q stops after finishing work already submitted.")]
pub struct Cli {
    /// Complete init code, including any ABI-encoded constructor arguments.
    #[arg(
        short = 'i',
        long,
        value_name = "HEX",
        group = "input",
        help_heading = "Deployment"
    )]
    pub init_code: Option<String>,
    /// File containing init code as hex. Use - to read from stdin.
    #[arg(
        long,
        value_name = "FILE",
        group = "input",
        help_heading = "Deployment"
    )]
    pub init_code_file: Option<PathBuf>,
    /// Keccak-256 of the complete init code.
    #[arg(
        long,
        value_name = "HASH",
        group = "input",
        help_heading = "Deployment"
    )]
    pub init_code_hash: Option<String>,
    /// Address executing CREATE2 [default: Foundry 0x4e59b44847b379578588920ca78fbf26c0b4956c].
    #[arg(short = 'd', long, value_name = "ADDRESS", help_heading = "Deployment")]
    pub deployer: Option<String>,
    /// Compute one address without mining. Provide a 32-byte salt in hex.
    #[arg(long,value_name="HEX",help_heading="Deployment",conflicts_with_all=["benchmark","resume","checkpoint","salt_prefix","start","stop_zeros","seconds","attempts","output"])]
    pub salt: Option<String>,

    #[command(flatten)]
    pub target: Target,
    /// Stop when an address has at least this many zero bytes.
    #[arg(long,value_name="N",value_parser=clap::value_parser!(u8).range(1..=20),help_heading="Search",conflicts_with_all=["postfix","contains","benchmark","most_leading_zeros"])]
    pub stop_zeros: Option<u8>,
    /// Fixed first 0..24 salt bytes, right-padded with zeros. Default is random.
    #[arg(long, alias = "caller", value_name = "HEX", help_heading = "Search")]
    pub salt_prefix: Option<String>,
    /// First 64-bit counter (decimal or 0x). Implies a zero prefix unless supplied.
    #[arg(long,value_name="N",value_parser=counter,help_heading="Search")]
    pub start: Option<u64>,
    /// Stop after searching this many distinct salts.
    #[arg(long,visible_alias="limit",value_name="N",value_parser=clap::value_parser!(u64).range(1..),help_heading="Search")]
    pub attempts: Option<u64>,
    /// Limit active mining time. In-flight batches finish before exit.
    #[arg(long,value_name="SECONDS",value_parser=seconds,help_heading="Search")]
    pub seconds: Option<Duration>,

    /// Auto uses both when Metal is available. Both requires Metal.
    #[arg(long, value_enum, default_value = "auto", help_heading = "Performance")]
    pub backend: Mode,
    /// Number of CPU workers. 0 uses all logical cores.
    #[arg(short = 'j', long, default_value_t = 0, help_heading = "Performance")]
    pub threads: usize,
    /// Maximum salts per Metal dispatch.
    #[arg(long, default_value_t = Settings::default().gpu_batch, help_heading = "Performance")]
    pub gpu_batch: u32,
    /// Measure real search throughput and continue after matches (default 15s).
    #[arg(long,visible_alias="bench",help_heading="Performance",conflicts_with_all=["resume","checkpoint"])]
    pub benchmark: bool,

    /// Preview the interactive dashboard with synthetic data and no mining.
    #[arg(long,help_heading="Output",conflicts_with_all=["benchmark","resume","checkpoint","output","salt","json","no_tui","input"])]
    pub mock: bool,

    /// Append verified record improvements to a JSON Lines file.
    #[arg(short = 'o', long, value_name = "FILE", help_heading = "Output")]
    pub output: Option<PathBuf>,
    /// Save progress atomically to a new file.
    #[arg(
        long,
        value_name = "FILE",
        help_heading = "Output",
        conflicts_with = "resume"
    )]
    pub checkpoint: Option<PathBuf>,
    /// Resume a checkpoint and keep updating it. Limits apply to this session.
    #[arg(long,value_name="FILE",help_heading="Output",
        conflicts_with_all=["input","deployer","prefix","postfix","contains","most_zeros","most_leading_zeros","start","salt_prefix"])]
    pub resume: Option<PathBuf>,
    /// Dashboard wait curve style. Blended uses true color and falls back to Braille with NO_COLOR.
    #[arg(long, value_enum, default_value = "braille", help_heading = "Output")]
    pub curve_style: CurveStyle,
    /// Disable the interactive display.
    #[arg(long, help_heading = "Output")]
    pub no_tui: bool,
    /// Print one JSON object to stdout on completion. Implies --no-tui.
    #[arg(long, help_heading = "Output")]
    pub json: bool,
}

#[derive(Args, Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    /// Match the first hex digits. Can be combined with --postfix.
    #[arg(
        short = 's',
        long,
        alias = "starts-with",
        value_name = "HEX",
        help_heading = "Search"
    )]
    pub prefix: Option<String>,
    /// Match the last hex digits.
    #[arg(
        short = 'e',
        long,
        visible_alias = "suffix",
        alias = "ends-with",
        value_name = "HEX",
        help_heading = "Search"
    )]
    pub postfix: Option<String>,
    /// Match a sequence anywhere, including odd nibble offsets.
    #[arg(short='m',long,visible_alias="pattern",value_name="HEX",conflicts_with_all=["prefix","postfix"],help_heading="Search")]
    pub contains: Option<String>,
    /// Rank by whole 00 bytes, connected pairs, edge zeros, then leading zeros (default).
    #[arg(long,alias="zeros",conflicts_with_all=["postfix","contains","most_leading_zeros"],help_heading="Search")]
    pub most_zeros: bool,
    /// Maximize consecutive zero hex digits after --prefix, or from the address start.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[arg(long, conflicts_with_all=["postfix","contains"],help_heading="Search")]
    pub most_leading_zeros: bool,
}

impl Target {
    pub fn goal(&self) -> Result<Goal> {
        if self.most_zeros || self.most_leading_zeros {
            ensure!(
                self.postfix.is_none()
                    && self.contains.is_none()
                    && !(self.most_zeros && self.most_leading_zeros),
                "incompatible ranking settings"
            );
            if self.most_leading_zeros {
                Goal::most_leading_zeros(self.prefix.as_deref())
            } else {
                Goal::most_zeros(self.prefix.as_deref())
            }
        } else if self.prefix.is_some() || self.postfix.is_some() {
            ensure!(self.contains.is_none(), "incompatible pattern settings");
            Goal::ends(self.prefix.as_deref(), self.postfix.as_deref())
        } else if let Some(s) = &self.contains {
            Goal::contains(s)
        } else {
            Ok(Goal::default())
        }
    }
}

fn seconds(s: &str) -> Result<Duration, String> {
    s.parse::<f64>()
        .ok()
        .and_then(|v| Duration::try_from_secs_f64(v).ok())
        .filter(|d| !d.is_zero())
        .ok_or_else(|| "expected a positive number of seconds".to_owned())
}

fn counter(s: &str) -> Result<u64, String> {
    let num = if let Some(n) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(n, 16)
    } else {
        s.parse()
    };
    num.map_err(|_| "expected an unsigned 64-bit counter in decimal or 0x hex".to_owned())
}

pub fn decode(name: &str, s: &str) -> Result<Vec<u8>> {
    let s = s.trim();
    let raw = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s);
    ensure!(!s.is_empty(), "{name} is empty (use 0x for empty bytes)");
    hex::decode(raw)
        .with_context(|| format!("invalid {name}, expected an even number of hex digits"))
}

pub fn fixed<const N: usize>(name: &str, s: &str) -> Result<[u8; N]> {
    decode(name, s)?
        .try_into()
        .map_err(|v: Vec<u8>| anyhow::anyhow!("{name} must be {N} bytes, got {}", v.len()))
}

impl Cli {
    pub fn settings(&self) -> Settings {
        let backend = match self.backend {
            Mode::Auto => Backend::Auto,
            Mode::Cpu => Backend::Cpu,
            Mode::Gpu => Backend::Gpu,
            Mode::Both => Backend::Both,
        };
        Settings {
            backend,
            threads: self.threads,
            gpu_batch: self.gpu_batch,
        }
    }

    pub fn deployment(&self) -> Result<Deployment> {
        let deployer: Address = self
            .deployer
            .as_deref()
            .map(|d| fixed("deployer", d))
            .transpose()?
            .unwrap_or(FOUNDRY);
        let init_code_hash = if let Some(h) = &self.init_code_hash {
            fixed("init code hash", h)?
        } else if let Some(hex) = &self.init_code {
            keccak256(&decode("init code", hex)?)
        } else if let Some(path) = &self.init_code_file {
            let data = if path.as_os_str() == "-" {
                let mut s = String::new();
                io::stdin()
                    .read_to_string(&mut s)
                    .context("reading init code from stdin")?;
                s
            } else {
                fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?
            };
            keccak256(&decode("init code", &data)?)
        } else if self.benchmark {
            keccak256(&[0])
        } else {
            bail!("provide --init-code, --init-code-hash or --init-code-file (or use --benchmark)")
        };
        Ok(Deployment {
            deployer,
            init_code_hash,
        })
    }

    pub fn job(&self) -> Result<Job> {
        let deployment = self.deployment()?;
        let mut salt_prefix = [0; 24];
        if let Some(s) = &self.salt_prefix {
            let prefix = decode("salt prefix", s)?;
            ensure!(prefix.len() <= 24, "salt prefix must be at most 24 bytes");
            salt_prefix[..prefix.len()].copy_from_slice(&prefix);
        } else if self.start.is_none() && !self.benchmark {
            getrandom::fill(&mut salt_prefix)
                .map_err(|e| anyhow::anyhow!("random salt prefix: {e}"))?;
        }
        Ok(Job {
            deployment,
            salt_prefix,
        })
    }

    pub fn verify(&self) -> Result<Option<(Deployment, Salt)>> {
        self.salt
            .as_deref()
            .map(|s| Ok((self.deployment()?, fixed("salt", s)?)))
            .transpose()
    }

    pub fn limits(&self) -> Limits {
        Limits {
            start: self.start.unwrap_or(0),
            attempts: self.attempts,
            duration: self.seconds.or_else(|| {
                (self.benchmark && self.attempts.is_none()).then_some(Duration::from_secs(15))
            }),
            stop_zeros: self.stop_zeros,
            benchmark: self.benchmark,
            incumbent: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_option() {
        assert!(
            Cli::try_parse_from(["halite", "--mock", "--curve-style", "blended"])
                .unwrap()
                .mock
        );
        for flag in ["--output", "--checkpoint", "--resume", "--init-code"] {
            assert!(Cli::try_parse_from(["halite", "--mock", flag, "file"]).is_err());
        }
    }

    #[test]
    fn curve_style_option() {
        let default = Cli::try_parse_from(["halite", "--init-code", "00"]).unwrap();
        assert_eq!(default.curve_style, CurveStyle::Braille);
        let blended =
            Cli::try_parse_from(["halite", "--resume", "run.json", "--curve-style", "blended"])
                .unwrap();
        assert_eq!(blended.curve_style, CurveStyle::Blended);
        assert!(Cli::try_parse_from(["halite", "--curve-style", "unknown"]).is_err());
    }
}

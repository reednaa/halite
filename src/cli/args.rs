use super::factory::FactoryOptions;
use anyhow::{Context, Result, bail, ensure};
use clap::{Args, Parser, ValueEnum};
use halite::{
    Address, AddressMask, CREATE3_PROXY_HASH, CREATEX, Deployment, FOUNDRY, Factory, FactoryJob,
    Goal, Salt,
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum Theme {
    #[default]
    #[value(alias = "green")]
    Classic,
    #[value(alias = "orange")]
    RockSalt,
    #[value(alias = "pink")]
    Himalaya,
    #[value(alias = "blue")]
    SeaSalt,
}

#[derive(Debug, Parser)]
#[command(name="halite",arg_required_else_help=true,version,about="Mine EVM CREATE2 and CREATE3 addresses on Apple Silicon",long_about=None,
after_help="Examples
  halite --init-code 0x60006000f3 --prefix cafe --postfix 0
  halite --init-code-hash <32-BYTE-HEX> --contains 12345
  halite --init-code-file init.hex --most-zeros --checkpoint run.json
  halite --createx --create3 --chain-id 1 --prefix cafe
  halite --resume run.json
  halite --benchmark --seconds 30

For CREATE2, include constructor arguments in the creation bytecode. Searches are local.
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
    #[command(flatten)]
    pub factory: FactoryOptions,
    /// Override the CREATE3 proxy init-code hash (default Solmate/Solady).
    #[arg(long, value_name = "HASH", requires = "create3", conflicts_with_all = ["createx", "input", "resume", "mock"], help_heading = "Deployment")]
    pub proxy_init_code_hash: Option<String>,
    /// Compute one address without mining. Provide the raw 32-byte factory salt in hex.
    #[arg(long,value_name="HEX",help_heading="Deployment",conflicts_with_all=["benchmark","resume","checkpoint","salt_prefix","start","stop_zeros","seconds","attempts","output"])]
    pub salt: Option<String>,

    #[command(flatten)]
    pub target: Target,
    /// Stop when an address has at least this many zero bytes.
    #[arg(long,value_name="N",value_parser=clap::value_parser!(u8).range(1..=20),help_heading="Search",conflicts_with_all=["postfix","contains","benchmark","most_leading_zeros"])]
    pub stop_zeros: Option<u8>,
    /// Fix the first 0..24 raw salt bytes. CreateX reserves its protection fields.
    #[arg(long, value_name = "HEX", help_heading = "Search")]
    pub salt_prefix: Option<String>,
    /// First 64-bit counter (decimal or 0x). Zeros unspecified salt bytes.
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
    #[arg(short = 'j', long, help_heading = "Performance")]
    pub threads: Option<usize>,
    /// Continuously tune workers and Metal dispatches during the search.
    #[arg(long,visible_alias="optimize",help_heading="Performance",conflicts_with_all=["mock","salt","optimise_once"])]
    pub optimise: bool,
    /// Stop tuning after a full sweep without improvement.
    #[arg(long,alias="optimize-once",help_heading="Performance",conflicts_with_all=["mock","salt"])]
    pub optimise_once: bool,
    /// Discard saved settings for this workload and start tuning.
    #[arg(long,help_heading="Performance",conflicts_with_all=["mock","salt"])]
    pub optimise_reset: bool,
    /// Duty-cycle preset. Individual load flags override it.
    #[arg(long,value_enum,default_value="performance",help_heading="Performance",conflicts_with_all=["mock","salt"])]
    pub optimise_profile: super::tuning::Profile,
    /// Cap the automatically sized CPU pool.
    #[arg(long,value_parser=clap::value_parser!(u16).range(1..=256),help_heading="Performance",conflicts_with_all=["threads","mock","salt"])]
    pub max_threads: Option<u16>,
    /// CPU duty cycle per worker (percent).
    #[arg(long,value_parser=clap::value_parser!(u8).range(1..=100),help_heading="Performance",conflicts_with_all=["mock","salt"])]
    pub max_cpu_load: Option<u8>,
    /// Metal duty cycle (percent). Below 100 uses one outstanding command.
    #[arg(long,value_parser=clap::value_parser!(u8).range(1..=100),help_heading="Performance",conflicts_with_all=["mock","salt"])]
    pub max_gpu_load: Option<u8>,
    /// Maximum salts per Metal dispatch.
    #[arg(long, help_heading = "Performance")]
    pub gpu_batch: Option<u32>,
    /// Measure throughput past matches (default 15s, 300s with optimisation).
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
        conflicts_with_all=["input","deployer","prefix","pattern","mask","value","postfix","contains","most_zeros","most_leading_zeros","start","salt_prefix"])]
    pub resume: Option<PathBuf>,
    /// Dashboard palette. Also accepts green, orange, pink and blue. NO_COLOR disables all colors.
    #[arg(long, value_enum, default_value_t, help_heading = "Output")]
    pub theme: Theme,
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
    /// Match the first hex digits. Repeat for up to eight alternatives.
    #[arg(
        short = 's',
        long,
        alias = "starts-with",
        value_name = "HEX",
        help_heading = "Search"
    )]
    #[serde(
        default,
        deserialize_with = "prefixes",
        serialize_with = "serialize_prefixes"
    )]
    pub prefix: Vec<String>,
    /// Match from digit one. Each '?' skips one digit. Repeat for alternatives.
    #[arg(
        long,
        value_name = "PATTERN",
        conflicts_with = "prefix",
        help_heading = "Search"
    )]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pattern: Vec<String>,
    /// 20-byte hexadecimal address mask. Applies to every alternative.
    #[arg(long, requires = "value", value_name = "HEX", help_heading = "Search")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mask: Option<String>,
    /// 20-byte expected value of address AND mask.
    #[arg(long, requires = "mask", value_name = "HEX", help_heading = "Search")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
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
    #[arg(short='m',long,value_name="HEX",conflicts_with_all=["prefix","postfix","pattern","mask","value"],help_heading="Search")]
    pub contains: Option<String>,
    /// Rank by whole 00 bytes, connected pairs, edge zeros, then leading zeros (default).
    #[arg(long,alias="zeros",conflicts_with_all=["postfix","contains","most_leading_zeros"],help_heading="Search")]
    pub most_zeros: bool,
    /// Maximize consecutive zero hex digits after --prefix, or from the address start.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[arg(long, conflicts_with_all=["postfix","contains"],help_heading="Search")]
    pub most_leading_zeros: bool,
}

// Version 1 checkpoints used a nullable string for a single prefix.
fn prefixes<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Prefix {
        One(String),
        Many(Vec<String>),
    }
    Ok(match Option::<Prefix>::deserialize(d)? {
        Some(Prefix::One(s)) => vec![s],
        Some(Prefix::Many(v)) => v,
        None => vec![],
    })
}

fn serialize_prefixes<S: serde::Serializer>(v: &[String], s: S) -> Result<S::Ok, S::Error> {
    if v.len() <= 1 {
        v.first().serialize(s)
    } else {
        v.serialize(s)
    }
}

impl Target {
    pub fn goal(&self) -> Result<Goal> {
        let prefix = self.prefix.first().map(String::as_str);
        let custom = self.prefix.len() > 1
            || !self.pattern.is_empty()
            || self.mask.is_some()
            || self.value.is_some();
        if self.most_zeros || self.most_leading_zeros {
            ensure!(
                !custom
                    && self.postfix.is_none()
                    && self.contains.is_none()
                    && !(self.most_zeros && self.most_leading_zeros),
                "ranking accepts only a single optional prefix"
            );
            return if self.most_leading_zeros {
                Goal::most_leading_zeros(prefix)
            } else {
                Goal::most_zeros(prefix)
            };
        }
        if let Some(s) = &self.contains {
            ensure!(
                !custom && prefix.is_none() && self.postfix.is_none(),
                "incompatible pattern settings"
            );
            return Goal::contains(s);
        }
        if !custom {
            return if prefix.is_some() || self.postfix.is_some() {
                Goal::ends(prefix, self.postfix.as_deref())
            } else {
                Ok(Goal::default())
            };
        }

        ensure!(
            prefix.is_none() || self.pattern.is_empty(),
            "use either --prefix or --pattern"
        );
        ensure!(
            self.prefix.len() + self.pattern.len() <= 8,
            "provide at most eight alternatives"
        );
        let mut shared = match (&self.mask, &self.value) {
            (Some(mask), Some(value)) => {
                AddressMask::new(fixed("mask", mask)?, fixed("value", value)?)?
            }
            (None, None) => AddressMask::default(),
            _ => bail!("provide both --mask and --value"),
        };
        if let Some(postfix) = &self.postfix {
            shared = shared.and(AddressMask::postfix(postfix)?)?;
        }
        let mut targets = Vec::new();
        for text in &self.prefix {
            targets.push(shared.and(AddressMask::prefix(text)?)?);
        }
        for text in &self.pattern {
            targets.push(shared.and(AddressMask::pattern(text)?)?);
        }
        if targets.is_empty() {
            targets.push(shared);
        }
        Goal::any(targets)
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
    pub fn optimising(&self) -> bool {
        self.optimise || self.optimise_once || self.optimise_reset
    }
    pub fn settings(&self) -> Settings {
        let backend = match self.backend {
            Mode::Auto => Backend::Auto,
            Mode::Cpu => Backend::Cpu,
            Mode::Gpu => Backend::Gpu,
            Mode::Both => Backend::Both,
        };
        Settings {
            backend,
            threads: self.threads.unwrap_or_else(|| {
                self.max_threads.map_or(0, |n| {
                    std::thread::available_parallelism()
                        .map_or(1, usize::from)
                        .min(n.into())
                })
            }),
            gpu_batch: self.gpu_batch.unwrap_or(Settings::default().gpu_batch),
        }
    }

    fn factory(&self) -> Result<Factory> {
        ensure!(
            !self.factory.create3 || self.factory.createx || self.deployer.is_some(),
            "--create3 requires the factory address via --deployer or --createx"
        );
        if !self.factory.createx && self.factory.caller.is_some() {
            ensure!(
                self.salt.is_none() && self.salt_prefix.is_none(),
                "outside CreateX, --caller is an alias for --salt-prefix and conflicts with --salt and --salt-prefix"
            );
        }
        let deployer: Address = self
            .deployer
            .as_deref()
            .map(|d| fixed("deployer", d))
            .transpose()?
            .unwrap_or(if self.factory.createx {
                CREATEX
            } else {
                FOUNDRY
            });
        let init_code_hash = if self.factory.create3 {
            self.proxy_init_code_hash
                .as_deref()
                .map(|h| fixed("proxy init code hash", h))
                .transpose()?
                .unwrap_or(CREATE3_PROXY_HASH)
        } else if let Some(h) = &self.init_code_hash {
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
        self.factory.resolve(Deployment {
            deployer,
            init_code_hash,
        })
    }

    pub fn job(&self) -> Result<FactoryJob> {
        let factory = self.factory()?;
        let mut salt_prefix = factory.derivation.salt_prefix();
        let prefix = if self.factory.createx {
            self.salt_prefix.as_ref()
        } else {
            self.salt_prefix.as_ref().or(self.factory.caller.as_ref())
        };
        if let Some(s) = prefix {
            let prefix = decode("salt prefix", s)?;
            ensure!(prefix.len() <= 24, "salt prefix must be at most 24 bytes");
            salt_prefix[..prefix.len()].copy_from_slice(&prefix);
        } else if self.start.is_none() && !self.benchmark {
            let reserved = if self.factory.createx { 21 } else { 0 };
            getrandom::fill(&mut salt_prefix[reserved..])
                .map_err(|e| anyhow::anyhow!("random salt prefix: {e}"))?;
        }
        factory.job(salt_prefix)
    }

    pub fn verify(&self) -> Result<Option<(Factory, Salt)>> {
        self.salt
            .as_deref()
            .map(|s| Ok((self.factory()?, fixed("salt", s)?)))
            .transpose()
    }

    pub fn limits(&self) -> Limits {
        Limits {
            start: self.start.unwrap_or(0),
            attempts: self.attempts,
            duration: self.seconds.or_else(|| {
                (self.benchmark && self.attempts.is_none()).then_some(Duration::from_secs(
                    if self.optimising() { 300 } else { 15 },
                ))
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
    fn dashboard_theme() {
        let default = Cli::try_parse_from(["halite", "--init-code", "00"]).unwrap();
        assert_eq!(default.theme, Theme::Classic);
        for (name, theme) in [
            ("classic", Theme::Classic),
            ("green", Theme::Classic),
            ("rock-salt", Theme::RockSalt),
            ("orange", Theme::RockSalt),
            ("himalaya", Theme::Himalaya),
            ("pink", Theme::Himalaya),
            ("sea-salt", Theme::SeaSalt),
            ("blue", Theme::SeaSalt),
        ] {
            let cli = Cli::try_parse_from(["halite", "--mock", "--theme", name]).unwrap();
            assert_eq!(cli.theme, theme);
        }
        assert!(Cli::try_parse_from(["halite", "--mock", "--theme", "unknown"]).is_err());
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

#[cfg(test)]
mod target_tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Target> {
        let cli = Cli::try_parse_from(
            ["halite", "-i", "00"]
                .into_iter()
                .chain(args.iter().copied()),
        )?;
        cli.target.goal()?;
        Ok(cli.target)
    }

    #[test]
    fn fixed_and_anywhere_are_distinct() {
        let mut addr = [0; 20];
        addr[1] = 0xab;
        for flag in ["-m", "--contains"] {
            assert!(parse(&[flag, "ab"]).unwrap().goal().unwrap().matches(&addr));
        }
        assert!(
            !parse(&["--pattern", "ab"])
                .unwrap()
                .goal()
                .unwrap()
                .matches(&addr)
        );
        assert!(
            parse(&["--pattern", "ff", "--pattern", "??ab"])
                .unwrap()
                .goal()
                .unwrap()
                .matches(&addr)
        );
    }

    #[test]
    fn checkpoints_accept_old_and_new_targets() {
        let old: Target = serde_json::from_str(r#"{"prefix":"CA","most_zeros":false}"#).unwrap();
        assert_eq!(old.goal().unwrap(), Goal::ends(Some("ca"), None).unwrap());
        for args in [
            &["--prefix", "CA", "--prefix", "fe", "--postfix", "00"][..],
            &["--pattern", "a?b", "--pattern", "f", "--postfix", "ed"],
            &[
                "--mask",
                "8000000000000000000000000000000000000000",
                "--value",
                "0000000000000000000000000000000000000000",
            ],
        ] {
            let target = parse(args).unwrap();
            let restored: Target =
                serde_json::from_value(serde_json::to_value(&target).unwrap()).unwrap();
            assert_eq!(target.goal().unwrap(), restored.goal().unwrap());
        }
    }

    #[test]
    fn rejects_conflicting_or_empty_targets() {
        for args in [
            &["--pattern", "???"][..],
            &["--pattern", "a", "--contains", "a"],
            &[
                "--pattern",
                "a",
                "--postfix",
                "0000000000000000000000000000000000000000",
            ],
            &["--prefix", "aa", "--prefix", "ab", "--most-zeros"],
            &["--mask", "00"],
            &["--pattern", "a", "--prefix", "a"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
    }
}

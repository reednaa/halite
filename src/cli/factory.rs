//! Factory selection shared by the CLI and version 2 checkpoints.

use super::args::{decode, fixed};
use anyhow::{Result, ensure};
use clap::Args;
use halite::{Deployment, Factory, Method, SaltDerivation, checksum};
use serde::{Deserialize, Serialize};

#[derive(Args, Default, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[command(next_help_heading = "Deployment")]
pub struct FactoryOptions {
    /// Predict the proxy's first CREATE. Supply --deployer or --createx. No target init code.
    #[arg(long, conflicts_with_all = ["input", "resume", "mock"])]
    pub create3: bool,
    /// Use CreateX salt guards and its canonical deployer unless overridden.
    #[arg(long, conflicts_with_all = ["salt_hash_prefix", "resume", "mock"])]
    pub createx: bool,
    /// With --createx, bind the salt to this msg.sender. Otherwise an alias for --salt-prefix.
    #[arg(long, value_name = "ADDRESS", conflicts_with_all = ["resume", "mock"])]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caller: Option<String>,
    /// Require CreateX cross-chain protection with this uint256 (decimal or 0x).
    #[arg(long, value_name = "ID", requires = "createx", conflicts_with_all = ["resume", "mock"])]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chain_id: Option<String>,
    /// Derive the effective salt as keccak256(HEX || raw salt). Use 0x for an empty prefix.
    #[arg(long, visible_alias="derive-salt", value_name = "HEX", conflicts_with_all = ["resume", "mock"])]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub salt_hash_prefix: Option<String>,
}

impl FactoryOptions {
    pub fn resolve(&self, deployment: Deployment) -> Result<Factory> {
        let method = if self.create3 {
            Method::Create3
        } else {
            Method::Create2
        };
        let derivation = if self.createx {
            ensure!(
                self.salt_hash_prefix.is_none(),
                "CreateX already derives its salt"
            );
            SaltDerivation::CreateX {
                caller: self
                    .caller
                    .as_deref()
                    .map(|s| fixed("caller", s))
                    .transpose()?,
                chain_id: self.chain_id.as_deref().map(chain_id).transpose()?,
            }
        } else {
            ensure!(self.chain_id.is_none(), "chain ID requires CreateX");
            match &self.salt_hash_prefix {
                Some(s) => SaltDerivation::Keccak(decode("salt hash prefix", s)?),
                None => SaltDerivation::Raw,
            }
        };
        Ok(Factory {
            deployment,
            method,
            derivation,
        })
    }

    /// Ordinary CREATE2 jobs retain the version 1 checkpoint format.
    pub fn saved(factory: &Factory) -> Option<Self> {
        let mut options = Self {
            create3: factory.method == Method::Create3,
            ..Default::default()
        };
        match &factory.derivation {
            SaltDerivation::Raw if !options.create3 => return None,
            SaltDerivation::Raw => {}
            SaltDerivation::Keccak(prefix) => {
                options.salt_hash_prefix = Some(format!("0x{}", hex::encode(prefix)));
            }
            SaltDerivation::CreateX { caller, chain_id } => {
                options.createx = true;
                options.caller = caller.as_ref().map(checksum);
                options.chain_id = chain_id.map(|id| format!("0x{}", hex::encode(id)));
            }
        }
        Some(options)
    }
}

fn chain_id(text: &str) -> Result<[u8; 32]> {
    let (digits, radix) = match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => (hex, 16),
        None => (text, 10),
    };
    ensure!(
        !digits.is_empty(),
        "expected a chain ID in decimal or 0x hex"
    );
    let mut bytes = [0u8; 32];
    for c in digits.chars() {
        let mut carry = c
            .to_digit(radix)
            .ok_or_else(|| anyhow::anyhow!("invalid chain ID"))?;
        for byte in bytes.iter_mut().rev() {
            carry += u32::from(*byte) * radix;
            *byte = carry as u8;
            carry >>= 8;
        }
        ensure!(carry == 0, "chain ID exceeds uint256");
    }
    Ok(bytes)
}

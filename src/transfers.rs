//! Every SOL and token transfer in a transaction, between wallets (token accounts are resolved to the
//! wallet that owns them).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

pub const SOL: &str = "SOL";
const KNOWN: [(&str, &str); 3] = [
    ("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v", "USDC"),
    ("Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB", "USDT"),
    ("So11111111111111111111111111111111111111112", "wSOL"),
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transfer {
    pub from: String,
    pub to: String,
    /// "SOL", or the token's mint address.
    pub asset: String,
    /// In the smallest unit (lamports, or the token's raw amount).
    pub raw: u64,
    pub decimals: u8,
    pub signature: String,
    pub time: Option<i64>,
}

impl Transfer {
    /// "0.0001 USDC", "1,071 USDC", "0.000001 SOL"
    pub fn amount(&self) -> String {
        format!(
            "{} {}",
            number(self.raw, self.decimals),
            asset_name(&self.asset)
        )
    }
}

pub fn asset_name(asset: &str) -> String {
    if asset == SOL {
        return SOL.into();
    }
    KNOWN
        .iter()
        .find(|(mint, _)| *mint == asset)
        .map(|(_, name)| name.to_string())
        .unwrap_or_else(|| format!("token {}", crate::short(asset)))
}

/// Exact decimal text with thousands separators: (1071000000, 6) -> "1,071"
pub fn number(raw: u64, decimals: u8) -> String {
    let text = raw.to_string();
    let decimals = decimals as usize;
    let (whole, fraction) = if text.len() > decimals {
        (
            text[..text.len() - decimals].to_string(),
            text[text.len() - decimals..].to_string(),
        )
    } else {
        ("0".to_string(), format!("{text:0>decimals$}"))
    };
    let mut grouped = String::new();
    for (i, digit) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    let fraction = fraction.trim_end_matches('0');
    if fraction.is_empty() {
        grouped
    } else {
        format!("{grouped}.{fraction}")
    }
}

struct TokenAccount {
    owner: Option<String>,
    mint: String,
    decimals: u8,
}

/// Transfers in a successful transaction. Failed transactions moved nothing and give an empty list.
pub fn transfers(tx: &Value, signature: &str) -> Vec<Transfer> {
    let meta = &tx["meta"];
    if !meta["err"].is_null() {
        return vec![];
    }
    let keys: Vec<&str> = tx["transaction"]["message"]["accountKeys"]
        .as_array()
        .map(|keys| {
            keys.iter()
                .map(|k| {
                    k.get("pubkey")
                        .and_then(Value::as_str)
                        .or_else(|| k.as_str())
                        .unwrap_or("")
                })
                .collect()
        })
        .unwrap_or_default();
    let mut accounts: HashMap<&str, TokenAccount> = HashMap::new();
    for side in ["preTokenBalances", "postTokenBalances"] {
        for balance in meta[side].as_array().into_iter().flatten() {
            let Some(&address) = balance["accountIndex"]
                .as_u64()
                .and_then(|i| keys.get(i as usize))
            else {
                continue;
            };
            accounts.insert(
                address,
                TokenAccount {
                    owner: balance["owner"].as_str().map(String::from),
                    mint: balance["mint"].as_str().unwrap_or("").to_string(),
                    decimals: balance["uiTokenAmount"]["decimals"].as_u64().unwrap_or(0) as u8,
                },
            );
        }
    }
    let mut instructions: Vec<&Value> = tx["transaction"]["message"]["instructions"]
        .as_array()
        .into_iter()
        .flatten()
        .collect();
    for inner in meta["innerInstructions"].as_array().into_iter().flatten() {
        instructions.extend(inner["instructions"].as_array().into_iter().flatten());
    }
    let time = tx["blockTime"].as_i64();
    let mut found = vec![];
    for instruction in instructions {
        let parsed = &instruction["parsed"];
        let (Some(kind), info) = (parsed["type"].as_str(), &parsed["info"]) else {
            continue;
        };
        let program = instruction["program"].as_str().unwrap_or("");
        let text = |field: &str| info[field].as_str().map(String::from);
        let transfer = match (program, kind) {
            ("system", "transfer" | "transferWithSeed") => (|| {
                Some(Transfer {
                    from: text("source")?,
                    to: text("destination")?,
                    asset: SOL.into(),
                    raw: info["lamports"].as_u64()?,
                    decimals: 9,
                    signature: signature.into(),
                    time,
                })
            })(),
            ("spl-token" | "spl-token-2022", "transfer" | "transferChecked") => (|| {
                let source = text("source")?;
                let destination = text("destination")?;
                let from_account = accounts.get(source.as_str());
                let to_account = accounts.get(destination.as_str());
                let token = from_account.or(to_account);
                // The signer of a token transfer is the owner (or a delegate) of the source account.
                let from = text("authority")
                    .or_else(|| text("multisigAuthority"))
                    .or_else(|| from_account.and_then(|a| a.owner.clone()))?;
                let raw = info["tokenAmount"]["amount"]
                    .as_str()
                    .or_else(|| info["amount"].as_str())?
                    .parse()
                    .ok()?;
                Some(Transfer {
                    from,
                    to: to_account
                        .and_then(|a| a.owner.clone())
                        .unwrap_or(destination),
                    asset: text("mint")
                        .or_else(|| token.map(|t| t.mint.clone()))
                        .unwrap_or_default(),
                    raw,
                    decimals: info["tokenAmount"]["decimals"]
                        .as_u64()
                        .map(|d| d as u8)
                        .or_else(|| token.map(|t| t.decimals))
                        .unwrap_or(0),
                    signature: signature.into(),
                    time,
                })
            })(),
            _ => None,
        };
        found.extend(transfer);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(number(1_071_000_000, 6), "1,071");
        assert_eq!(number(100, 6), "0.0001");
        assert_eq!(number(1000, 9), "0.000001");
        assert_eq!(number(1_234_567_891, 9), "1.234567891");
        assert_eq!(number(0, 6), "0");
        assert_eq!(number(5, 0), "5");
    }

    #[test]
    fn names() {
        assert_eq!(asset_name(SOL), "SOL");
        assert_eq!(
            asset_name("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v"),
            "USDC"
        );
        assert_eq!(
            asset_name("DezXAZ8z7PnrnRJjz3wXBoRgixCa6xjnB7YaB1pPB263"),
            "token DezX…B263"
        );
    }
}

//! Keeps watching wallets and sends a Telegram alert for each new lookalike, the moment it shows up.

use crate::guard::analyze;
use crate::history::{read, signatures};
use crate::rpc::Rpc;
use crate::transfers::Transfer;
use crate::{is_address, short, text};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

#[derive(Deserialize)]
pub struct Config {
    #[serde(default)]
    pub telegram_chat_id: String,
    #[serde(default = "default_poll")]
    pub poll_seconds: u64,
    /// How many past transactions to learn from when a wallet is new.
    #[serde(default = "default_history")]
    pub history: usize,
    #[serde(default = "default_state")]
    pub state_file: String,
    pub wallets: Vec<WalletConfig>,
}

#[derive(Deserialize)]
pub struct WalletConfig {
    pub name: String,
    pub address: String,
}

fn default_poll() -> u64 {
    15
}
fn default_history() -> usize {
    1000
}
fn default_state() -> String {
    "poison-guard.state.json".into()
}

#[derive(Serialize, Deserialize, Default)]
pub struct WalletState {
    pub newest: Option<String>,
    pub transfers: Vec<Transfer>,
    /// Lookalikes already reported, so each one is alerted once.
    pub reported: BTreeSet<String>,
}

pub trait Notifier {
    fn send(&self, text: &str) -> Result<(), String>;
}

pub struct Telegram {
    pub token: String,
    pub chat_id: String,
}

impl Notifier for Telegram {
    fn send(&self, text: &str) -> Result<(), String> {
        let url = format!("https://api.telegram.org/bot{}/sendMessage", self.token);
        ureq::post(&url)
            .timeout(Duration::from_secs(20))
            .send_form(&[
                ("chat_id", &self.chat_id),
                ("text", text),
                ("parse_mode", "HTML"),
                ("disable_web_page_preview", "true"),
            ])
            .map(|_| ())
            .map_err(|e| match e {
                ureq::Error::Status(code, _) => format!("Telegram answered HTTP {code}"),
                ureq::Error::Transport(t) => format!("Telegram unreachable: {}", t.kind()),
            })
    }
}

pub struct Console;

impl Notifier for Console {
    fn send(&self, text: &str) -> Result<(), String> {
        let plain = text
            .replace("<b>", "")
            .replace("</b>", "")
            .replace("<code>", "")
            .replace("</code>", "");
        println!(
            "{}\n",
            plain
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&amp;", "&")
        );
        Ok(())
    }
}

/// Reads what happened since the last check and alerts on lookalikes not reported before.
/// Returns how many alerts were sent.
pub fn check_wallet(
    rpc: &Rpc,
    wallet: &WalletConfig,
    state: &mut WalletState,
    history: usize,
    notifier: &dyn Notifier,
) -> Result<usize, String> {
    let first_run = state.newest.is_none();
    let limit = if first_run { history } else { 1000 };
    let new = signatures(rpc, &wallet.address, limit, state.newest.as_deref())
        .map_err(|e| e.to_string())?;
    if new.is_empty() {
        return Ok(0);
    }
    let read = read(rpc, &new, 4, &|_, _| {}).map_err(|e| e.to_string())?;
    let known: BTreeSet<String> = state
        .transfers
        .iter()
        .map(|t| t.signature.clone())
        .collect();
    state.transfers.extend(
        read.transfers
            .into_iter()
            .filter(|t| !known.contains(&t.signature)),
    );
    let report = analyze(&wallet.address, &state.transfers);
    let mut sent = 0;
    for finding in &report.findings {
        if state.reported.contains(&finding.fake) {
            continue;
        }
        if first_run {
            // Old attempts are listed once in the log, not alerted: run `scan` for the details.
            println!(
                "{}: earlier lookalike {} imitates {}",
                wallet.name,
                finding.fake,
                short(&finding.imitates)
            );
        } else {
            notifier.send(&text::alert(
                &wallet.name,
                finding,
                &report,
                &wallet.address,
            ))?;
            sent += 1;
        }
        state.reported.insert(finding.fake.clone());
    }
    state.newest = read.newest.or(state.newest.take());
    Ok(sent)
}

pub fn load_state(path: &str) -> BTreeMap<String, WalletState> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save_state(path: &str, state: &BTreeMap<String, WalletState>) -> std::io::Result<()> {
    let temporary = format!("{path}.tmp");
    std::fs::write(&temporary, serde_json::to_string(state)?)?;
    std::fs::rename(temporary, path) // a crash mid-write never leaves half a file
}

pub fn run(config: Config, rpc: Rpc, notifier: &dyn Notifier) -> ! {
    for wallet in &config.wallets {
        if !is_address(&wallet.address) {
            eprintln!("{}: not a Solana address", wallet.name);
            std::process::exit(2);
        }
    }
    let mut state = load_state(&config.state_file);
    println!(
        "watching {} wallet(s) through {}, every {}s",
        config.wallets.len(),
        rpc.host(),
        config.poll_seconds
    );
    loop {
        for wallet in &config.wallets {
            let entry = state.entry(wallet.address.clone()).or_default();
            match check_wallet(&rpc, wallet, entry, config.history, notifier) {
                Ok(sent) if sent > 0 => println!("{}: {sent} alert(s) sent", wallet.name),
                Ok(_) => {}
                Err(error) => eprintln!("{}: {error} (will try again)", wallet.name),
            }
            if let Err(error) = save_state(&config.state_file, &state) {
                eprintln!("could not save {}: {error}", config.state_file);
            }
        }
        std::thread::sleep(Duration::from_secs(config.poll_seconds.max(1)));
    }
}

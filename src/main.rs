use clap::{Parser, Subcommand};
use poison_guard::guard::{analyze, check, Verdict};
use poison_guard::history::{read, signatures};
use poison_guard::rpc::Rpc;
use poison_guard::watch::{self, Config, Console, Notifier, Telegram};
use poison_guard::{is_address, text};
use std::io::Write;
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "poison-guard",
    version,
    about = "Finds address poisoning on Solana: lookalike addresses that imitate the wallets you pay."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List every lookalike address in a wallet's history.
    Scan {
        wallet: String,
        /// How many recent transactions to read.
        #[arg(short = 'n', long, default_value_t = 1000)]
        limit: usize,
        /// Parallel requests. Keep it low on the free public endpoint.
        #[arg(long, default_value_t = 4)]
        threads: usize,
    },
    /// Before paying: is this address one you really pay, or a lookalike?
    /// Exit code 0 = paid before, 1 = new address, 2 = lookalike.
    Check {
        wallet: String,
        address: String,
        #[arg(short = 'n', long, default_value_t = 1000)]
        limit: usize,
        #[arg(long, default_value_t = 4)]
        threads: usize,
    },
    /// Keep watching the wallets in a config file and alert on Telegram.
    Watch {
        #[arg(short, long, default_value = "config.json")]
        config: String,
    },
}

fn progress(done: usize, total: usize) {
    if done.is_multiple_of(50) || done == total {
        eprint!("\rreading transactions {done}/{total}");
        if done == total {
            eprintln!();
        }
        let _ = std::io::stderr().flush();
    }
}

fn learn(
    wallet: &str,
    limit: usize,
    threads: usize,
) -> Result<(poison_guard::guard::Report, usize, usize), String> {
    if !is_address(wallet) {
        return Err(format!("{wallet} is not a Solana address"));
    }
    let rpc = Rpc::from_env();
    let found = signatures(&rpc, wallet, limit, None).map_err(|e| e.to_string())?;
    let history = read(&rpc, &found, threads, &progress).map_err(|e| e.to_string())?;
    Ok((
        analyze(wallet, &history.transfers),
        history.transactions,
        history.unreadable,
    ))
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Scan {
            wallet,
            limit,
            threads,
        } => learn(&wallet, limit, threads).map(|(report, read, unreadable)| {
            println!("{}", text::report(&report, &wallet, read, unreadable));
            ExitCode::from(if report.findings.is_empty() { 0 } else { 2 })
        }),
        Command::Check {
            wallet,
            address,
            limit,
            threads,
        } => {
            if !is_address(&address) {
                eprintln!("{address} is not a Solana address");
                return ExitCode::from(3);
            }
            learn(&wallet, limit, threads).map(|(report, _, _)| {
                let verdict = check(&report, &wallet, &address);
                println!("{}", text::verdict(&verdict, &address));
                ExitCode::from(match verdict {
                    Verdict::Known(_) => 0,
                    Verdict::New => 1,
                    Verdict::Lookalike { .. } => 2,
                })
            })
        }
        Command::Watch { config } => {
            let config: Config = match std::fs::read_to_string(&config)
                .map_err(|e| e.to_string())
                .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
            {
                Ok(config) => config,
                Err(error) => {
                    eprintln!("cannot read {config}: {error}");
                    return ExitCode::from(3);
                }
            };
            let token = std::env::var("TELEGRAM_BOT_TOKEN").unwrap_or_default();
            let notifier: Box<dyn Notifier> =
                if token.is_empty() || config.telegram_chat_id.is_empty() {
                    eprintln!("no TELEGRAM_BOT_TOKEN or telegram_chat_id: alerts are printed here");
                    Box::new(Console)
                } else {
                    Box::new(Telegram {
                        token,
                        chat_id: config.telegram_chat_id.clone(),
                    })
                };
            watch::run(config, Rpc::from_env(), notifier.as_ref())
        }
    };
    result.unwrap_or_else(|error| {
        eprintln!("{error}");
        ExitCode::from(3)
    })
}

# Poison Guard

**Finds address poisoning on Solana: lookalike addresses that imitate the wallets you pay, before you send money to one.**

![Rust](https://img.shields.io/badge/rust-stable-B7410E?logo=rust&logoColor=white)
![Tests](https://github.com/nensinga/poison-guard/actions/workflows/tests.yml/badge.svg)
![License](https://img.shields.io/badge/license-MIT-blue)

```
⚠️ Poisoning attempt
  34BpqRA1e29G229yLPfuii5SpwGrjmdDS9fKhFzJs7SM  shows as 34Bp…s7SM
  imitates 34BpRUwzYHMiAfTL3yX4UfmJgLb3goqqwNMeaLtws7SM, which you paid 2 times, last on 2026-12-17 09:45 UTC
  looks the same in most wallets: the first 4 and last 4 characters match
  it sent you 0.001111 USDC twice (last 2026-12-17 09:47 UTC)
```

## Why this exists: one wallet, 14 lookalikes

On **17 December 2026** I scanned recent mainnet blocks for tiny transfers sent from addresses that resemble the recipient's real contacts. This is the first wallet it found (`3Nqw…NJzs`). All times are UTC.

| Time | What happened |
|---|---|
| 09:44:00 | The wallet sends a test payment of 0.001071 USDC to `34BpRU…ws7SM`. |
| 09:45:03 | It sends the real payment: **1,071 USDC** ([tx](https://solscan.io/tx/5dPrK12pPEVCQM6QcrFar3u6EvX9qEtYRrV7ZCXxbTqtjAG1JEFaazc4EF2VDHj3xQFoh8wrk9DoXWwjFEctrMUY)). |
| 09:46:44 | A prepared address `34BpBd…F7SM` is topped up with SOL for fees. Seven seconds later a second wallet sends it USDC. That funding wallet made 1,000 transactions in the 34 minutes around the attack. |
| 09:47:02 | `34BpBd…F7SM` sends the victim 0.0001 USDC ([tx](https://solscan.io/tx/EtaK4qGzM3Dtrea3XbGYHJvDieneMiN3gqAXgcAaazVHs8G9oyVSrVNP8mg31Aybm77ZbKKSxtLQtupYeT4mcJn)), then 0.000001 SOL at 09:47:08. |
| 09:47:03 | A **second** lookalike, `34Bpq…s7SM`, sends 0.001111 USDC, and again at 09:47:29 ([tx](https://solscan.io/tx/2AV6AzsqWwZEkmG97dBCNLU4aVnDfmUVxVmG94cVW68iU4T4jd9BMpXJ13ZKwhdss4Yo59tnzL8MKTU2FudynV1A)). In Phantom and many explorers it reads `34Bp…s7SM`, exactly like the real address. |

Two minutes after a real payment, the wallet's history shows three addresses that all look like `34Bp…s7SM`, and the two fake ones are the most recent. The next time the owner copies "the address I paid last time", there is a good chance they pay an attacker.

`poison-guard scan` on the same wallet then showed this was not a one-off. Its last 134 transactions contain **14 lookalike addresses imitating 10 of the people it pays**, going back to May 2026. 12 of them showed up **1 to 3 minutes after the latest payment** to the address they imitate. The owner never paid any of them, but each of those payments left a trap in the history.

Address poisoning is cheap for attackers: a vanity address and a fraction of a cent per attempt. On Ethereum, one victim sent $68 million in WBTC to a poisoned address in May 2024 (most of it was returned after negotiations). The same campaigns run on Solana, where transfers cost almost nothing.

## What it does

| Command | What you get |
|---|---|
| `poison-guard scan WALLET` | Every lookalike in the wallet's history, the real address it imitates, how close the match is, and what it sent. Also flags it if you **already paid** a lookalike. |
| `poison-guard check WALLET ADDRESS` | Before paying: ✅ an address you have paid before, ℹ️ a new address, or 🚨 a lookalike of someone you pay. Exit codes 0 / 1 / 2, so payment scripts can stop on 2. |
| `poison-guard watch -c config.json` | Watches wallets around the clock and sends a Telegram alert the moment a lookalike shows up, or if a lookalike is ever paid. |

```
$ poison-guard check 3NqwXs6NfzdizaYTfVSj97xZ9DPSJVGsZhLS4G6xNJzs 34BpqRA1e29G229yLPfuii5SpwGrjmdDS9fKhFzJs7SM
🚨 STOP. 34BpqRA1e29G229yLPfuii5SpwGrjmdDS9fKhFzJs7SM is not 34BpRUwzYHMiAfTL3yX4UfmJgLb3goqqwNMeaLtws7SM.
It imitates an address you pay (looks the same in most wallets: the first 4 and last 4 characters match).
It also sent you a small transfer: that is how address poisoning starts.
Copy the address from the person you are paying, not from your history.
```

It only reads public data: it needs a wallet address, never a key, and cannot move funds.

## How it decides

1. **Who you really pay.** Every SOL and token transfer in the wallet's history is read, with token accounts resolved to the wallets that own them. Addresses the wallet has sent value to are its contacts.
2. **Who imitates them.** Every address that sent the wallet anything is compared with every contact and with the wallet itself:

| Match | Level | Why |
|---|---|---|
| First 4 and last 4 characters | **Identical**: looks the same in most wallets and explorers | That is how Phantom and many explorers shorten addresses. |
| First 3 and last 3, or 6 at one end | **Close** | Easy to confuse at a glance. With 58 possible characters per position, a 3 + 3 match happens by chance about once in 38 billion pairs. |

3. **Already paid?** If two contacts look alike, the one first paid later, especially one that first contacted you with a tiny transfer, is reported as a lookalike you paid.

Amounts don't decide anything. Attackers send 0.000001 SOL, 0.0001 USDC, worthless tokens, or nothing at all, and the match on the address is what gives them away.

## Install and run

```bash
git clone https://github.com/nensinga/poison-guard && cd poison-guard
cargo build --release
./target/release/poison-guard scan WALLET_ADDRESS
```

The free public endpoint works but is rate limited: reading 134 transactions took about three minutes. For large wallets, use your own RPC provider:

```bash
export SOLANA_RPC_URL=https://your-provider.example/?api-key=...   # comma-separate several for failover
```

Endpoint URLs are never printed, because they usually contain an API key.

### Telegram alerts

```bash
cp config.example.json config.json   # your wallets and chat id
export TELEGRAM_BOT_TOKEN=...        # from @BotFather; without it, alerts print to the console
./target/release/poison-guard watch
```

On first start it learns each wallet's history (`history`, default 1,000 transactions) and logs the lookalikes it already has without alerting. After that, every new one is alerted once. Progress is saved in `state_file`, so a restart continues where it stopped.

## Tests

```bash
cargo test
```

The tests replay the attack above from the real mainnet transactions in `tests/fixtures`: both lookalikes are found, the real recipient checks as known, and a payment to the fake one is reported as the top finding.

## Limits

- Solana only for now. The matching logic is chain-independent, so EVM chains are a natural next step.
- A lookalike that has never contacted the wallet does not show up in `scan`, but `check` still catches it before the first payment.
- It reads the transactions you ask for (`-n`, default 1,000). Contacts paid only before that window are not known.

## License

MIT

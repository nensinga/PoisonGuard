//! Everything poison-guard says, in plain words.

use crate::guard::{Finding, Kind, Report, Verdict};
use crate::lookalike::Level;
use crate::{short, when};

fn esc(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// "sent you 0.001111 USDC twice, 0.000001 SOL (2026-12-17 09:47 UTC)"
fn activity(finding: &Finding, wallet: &str) -> String {
    let (incoming, outgoing): (Vec<_>, Vec<_>) =
        finding.transfers.iter().partition(|t| t.to == wallet);
    let mut parts = vec![];
    for (rows, verb) in [(outgoing, "you sent it"), (incoming, "it sent you")] {
        if rows.is_empty() {
            continue;
        }
        let mut amounts: Vec<(String, usize)> = vec![];
        for t in &rows {
            match amounts.iter_mut().find(|(a, _)| *a == t.amount()) {
                Some((_, n)) => *n += 1,
                None => amounts.push((t.amount(), 1)),
            }
        }
        let listed: Vec<String> = amounts
            .into_iter()
            .map(|(a, n)| match n {
                1 => a,
                2 => format!("{a} twice"),
                n => format!("{a} {n} times"),
            })
            .collect();
        let at = rows
            .last()
            .and_then(|t| t.time)
            .map(|t| format!(" (last {})", when(t)))
            .unwrap_or_default();
        parts.push(format!("{verb} {}{at}", listed.join(", ")));
    }
    parts.join("; ")
}

fn imitated(finding: &Finding, report: &Report, wallet: &str) -> String {
    if finding.imitates == wallet {
        return "your own address".to_string();
    }
    match report.contact(&finding.imitates) {
        Some(c) => {
            let times = if c.payments == 1 {
                "once".to_string()
            } else {
                format!("{} times", c.payments)
            };
            let last = c
                .last
                .map(|t| format!(", last on {}", when(t)))
                .unwrap_or_default();
            format!("{}, which you paid {times}{last}", finding.imitates)
        }
        None => finding.imitates.clone(),
    }
}

pub fn report(report: &Report, wallet: &str, transactions: usize, unreadable: usize) -> String {
    let mut out = vec![format!(
        "Wallet {}: read {transactions} transactions, you paid {} different addresses.{}",
        short(wallet),
        report.contacts.len(),
        if unreadable > 0 {
            format!(" {unreadable} could not be read and were skipped.")
        } else {
            String::new()
        }
    )];
    if report.findings.is_empty() {
        out.push("\nNo lookalike addresses found.".into());
        return out.join("\n");
    }
    for finding in &report.findings {
        let headline = match finding.kind {
            Kind::Paid => "🚨 YOU PAID A LOOKALIKE",
            Kind::Bait if finding.matched.level == Level::Identical => "⚠️ Poisoning attempt",
            Kind::Bait => "⚠️ Likely poisoning attempt",
        };
        out.push(format!(
            "\n{headline}\n  {}  shows as {}",
            finding.fake,
            short(&finding.fake)
        ));
        out.push(format!("  imitates {}", imitated(finding, report, wallet)));
        out.push(format!("  {}", finding.matched.describe()));
        out.push(format!("  {}", activity(finding, wallet)));
        if let Some(t) = finding.transfers.last() {
            out.push(format!("  https://solscan.io/tx/{}", t.signature));
        }
    }
    let paid = report
        .findings
        .iter()
        .filter(|f| f.kind == Kind::Paid)
        .count();
    out.push(format!(
        "\n{} lookalike address(es){}. Never copy an address from your transaction history; \
         check it first with: poison-guard check {wallet} ADDRESS",
        report.findings.len(),
        if paid > 0 {
            format!(", {paid} of them paid by you")
        } else {
            String::new()
        }
    ));
    out.join("\n")
}

pub fn verdict(verdict: &Verdict, address: &str) -> String {
    match verdict {
        Verdict::Known(c) => format!(
            "✅ You have paid {} before ({} time{}, last on {}). It does not imitate any other address you pay.",
            short(address),
            c.payments,
            if c.payments == 1 { "" } else { "s" },
            c.last.map(when).unwrap_or_else(|| "an unknown date".into())
        ),
        Verdict::Lookalike { real, matched, baited } => format!(
            "🚨 STOP. {address} is not {real}.\nIt imitates an address you pay ({}).{}\nCopy the address from the person you are paying, not from your history.",
            matched.describe(),
            if *baited { "\nIt also sent you a small transfer: that is how address poisoning starts." } else { "" }
        ),
        Verdict::New => format!(
            "ℹ️ You have never paid {}. It does not resemble any address you have paid, so it is not a known lookalike. \
             Confirm it with the person you are paying.",
            short(address)
        ),
    }
}

/// Telegram alert for one new finding.
pub fn alert(name: &str, finding: &Finding, report: &Report, wallet: &str) -> String {
    let headline = match finding.kind {
        Kind::Paid => format!("🚨 <b>{}: you just paid a lookalike address</b>", esc(name)),
        Kind::Bait => format!("⚠️ <b>{}: address poisoning attempt</b>", esc(name)),
    };
    let mut lines = vec![
        headline,
        format!(
            "<code>{}</code> imitates {}",
            finding.fake,
            esc(&imitated(finding, report, wallet))
        ),
        esc(&finding.matched.describe()),
        esc(&activity(finding, wallet)),
    ];
    if finding.kind == Kind::Bait {
        lines.push("Do not copy addresses from your history.".into());
    }
    if let Some(t) = finding.transfers.last() {
        lines.push(format!("https://solscan.io/tx/{}", t.signature));
    }
    lines.join("\n")
}

//! The real attack of 17 December 2026, replayed from the transactions saved in tests/fixtures.

use poison_guard::guard::{analyze, check, Kind, Verdict};
use poison_guard::lookalike::Level;
use poison_guard::text;
use poison_guard::transfers::{transfers, Transfer};
use poison_guard::watch::{load_state, save_state, WalletState};

const VICTIM: &str = "3NqwXs6NfzdizaYTfVSj97xZ9DPSJVGsZhLS4G6xNJzs";
const REAL: &str = "34BpRUwzYHMiAfTL3yX4UfmJgLb3goqqwNMeaLtws7SM";
const FAKE_A: &str = "34BpqRA1e29G229yLPfuii5SpwGrjmdDS9fKhFzJs7SM";
const FAKE_B: &str = "34BpBdRTDFGFijHEJMPwkqjdCvcdAnJ2QW33pwNUF7SM";
const USDC: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";

fn history() -> Vec<Transfer> {
    let mut all = vec![];
    for entry in std::fs::read_dir("tests/fixtures").unwrap() {
        let path = entry.unwrap().path();
        let signature = path.file_stem().unwrap().to_str().unwrap().to_string();
        let tx: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        all.extend(transfers(&tx, &signature));
    }
    all
}

#[test]
fn reads_every_transfer_of_the_attack() {
    let all = history();
    let to_real: Vec<_> = all
        .iter()
        .filter(|t| t.from == VICTIM && t.to == REAL)
        .collect();
    assert_eq!(to_real.len(), 2, "the test payment and the real one");
    assert!(to_real
        .iter()
        .any(|t| t.amount() == "1,071 USDC" && t.asset == USDC));
    let bait: Vec<String> = all
        .iter()
        .filter(|t| t.to == VICTIM)
        .map(|t| format!("{} {}", &t.from[..6], t.amount()))
        .collect();
    for expected in [
        "34BpBd 0.0001 USDC",
        "34BpBd 0.000001 SOL",
        "34BpqR 0.001111 USDC",
    ] {
        assert!(
            bait.contains(&expected.to_string()),
            "missing {expected} in {bait:?}"
        );
    }
}

#[test]
fn finds_both_lookalikes_of_the_real_recipient() {
    let report = analyze(VICTIM, &history());
    assert_eq!(report.contacts.len(), 1);
    assert_eq!(report.contacts[REAL].payments, 2);
    let found: Vec<(&str, &str, Kind, Level)> = report
        .findings
        .iter()
        .map(|f| {
            (
                f.fake.as_str(),
                f.imitates.as_str(),
                f.kind,
                f.matched.level,
            )
        })
        .collect();
    assert_eq!(
        found,
        vec![
            (FAKE_A, REAL, Kind::Bait, Level::Identical),
            (FAKE_B, REAL, Kind::Bait, Level::Close)
        ]
    );
    assert_eq!(report.findings[0].transfers.len(), 2);
}

#[test]
fn check_before_paying() {
    let report = analyze(VICTIM, &history());
    assert!(matches!(check(&report, VICTIM, REAL), Verdict::Known(c) if c.payments == 2));
    assert!(matches!(
        check(&report, VICTIM, FAKE_A),
        Verdict::Lookalike {
            real: REAL,
            baited: true,
            ..
        }
    ));
    assert_eq!(
        check(
            &report,
            VICTIM,
            "DezXAZ8z7PnrnRJjz3wXBoRgixCa6xjnB7YaB1pPB263"
        ),
        Verdict::New
    );
    // A lookalike that never contacted the wallet is still caught before the first payment.
    let unseen = "34BpZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZs7SM";
    assert!(matches!(
        check(&report, VICTIM, unseen),
        Verdict::Lookalike {
            real: REAL,
            baited: false,
            ..
        }
    ));
}

#[test]
fn paying_the_lookalike_is_the_top_finding() {
    let mut all = history();
    all.push(Transfer {
        from: VICTIM.into(),
        to: FAKE_A.into(),
        asset: USDC.into(),
        raw: 2_500_000_000,
        decimals: 6,
        signature: "next-payment".into(),
        time: Some(1_797_600_000),
    });
    let report = analyze(VICTIM, &all);
    let top = &report.findings[0];
    assert_eq!(
        (top.kind, top.fake.as_str(), top.imitates.as_str()),
        (Kind::Paid, FAKE_A, REAL)
    );
    let printed = text::report(&report, VICTIM, 7, 0);
    assert!(printed.contains("YOU PAID A LOOKALIKE"), "{printed}");
    assert!(printed.contains("you sent it 2,500 USDC"), "{printed}");
}

#[test]
fn report_text_reads_well() {
    let report = analyze(VICTIM, &history());
    let printed = text::report(&report, VICTIM, 6, 0);
    assert!(printed.contains("shows as 34Bp…s7SM"), "{printed}");
    assert!(
        printed.contains("which you paid 2 times, last on 2026-12-17 09:45 UTC"),
        "{printed}"
    );
    assert!(
        printed.contains("looks the same in most wallets: the first 4 and last 4 characters match"),
        "{printed}"
    );
    assert!(
        printed.contains("it sent you 0.001111 USDC twice"),
        "{printed}"
    );
    let alert = text::alert("Treasury <main>", &report.findings[0], &report, VICTIM);
    assert!(alert.contains("Treasury &lt;main&gt;"), "{alert}");
}

#[test]
fn state_survives_a_restart() {
    let path = std::env::temp_dir().join(format!("poison-guard-test-{}.json", std::process::id()));
    let path = path.to_str().unwrap();
    let mut state = std::collections::BTreeMap::new();
    state.insert(
        VICTIM.to_string(),
        WalletState {
            newest: Some("abc".into()),
            transfers: history(),
            reported: [FAKE_A.to_string()].into(),
        },
    );
    save_state(path, &state).unwrap();
    let loaded = load_state(path);
    assert_eq!(loaded[VICTIM].newest.as_deref(), Some("abc"));
    assert_eq!(loaded[VICTIM].transfers, state[VICTIM].transfers);
    assert!(loaded[VICTIM].reported.contains(FAKE_A));
    std::fs::remove_file(path).unwrap();
}

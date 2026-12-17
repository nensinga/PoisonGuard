//! From a wallet's transfers to findings: which addresses imitate the ones it really pays.

use crate::lookalike::{imitates, Level, Match};
use crate::transfers::Transfer;
use std::collections::{BTreeMap, HashMap};

/// An address the wallet has sent value to.
#[derive(Debug, Clone, PartialEq)]
pub struct Contact {
    pub address: String,
    pub payments: usize,
    pub first: Option<i64>,
    pub last: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// A lookalike sent the wallet something, so that it shows up in the wallet's history. Nothing lost yet.
    Bait,
    /// The wallet paid an address that imitates another address it pays. Possibly money already lost.
    Paid,
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub kind: Kind,
    pub fake: String,
    /// The real address being imitated, or the wallet's own address.
    pub imitates: String,
    pub matched: Match,
    /// Transfers between the wallet and the fake, oldest first.
    pub transfers: Vec<Transfer>,
}

#[derive(Debug, Default)]
pub struct Report {
    pub contacts: BTreeMap<String, Contact>,
    pub findings: Vec<Finding>,
}

impl Report {
    pub fn contact(&self, address: &str) -> Option<&Contact> {
        self.contacts.get(address)
    }

    /// The finding for an address that imitates someone, if any.
    pub fn finding_for(&self, address: &str) -> Option<&Finding> {
        self.findings.iter().find(|f| f.fake == address)
    }
}

/// Addresses that start or end like `address`: the only ones worth comparing in full.
struct Index<'a> {
    by_start: HashMap<&'a [u8], Vec<&'a str>>,
    by_end: HashMap<&'a [u8], Vec<&'a str>>,
}

impl<'a> Index<'a> {
    fn new(addresses: impl Iterator<Item = &'a str>) -> Self {
        let mut index = Index {
            by_start: HashMap::new(),
            by_end: HashMap::new(),
        };
        for address in addresses {
            let bytes = address.as_bytes();
            if bytes.len() < 6 {
                continue;
            }
            index.by_start.entry(&bytes[..3]).or_default().push(address);
            index
                .by_end
                .entry(&bytes[bytes.len() - 3..])
                .or_default()
                .push(address);
        }
        index
    }

    /// The best match among indexed addresses that `candidate` imitates.
    fn imitated_by(&self, candidate: &str) -> Option<(&'a str, Match)> {
        let bytes = candidate.as_bytes();
        if bytes.len() < 6 {
            return None;
        }
        let near = self
            .by_start
            .get(&bytes[..3])
            .into_iter()
            .chain(self.by_end.get(&bytes[bytes.len() - 3..]))
            .flatten();
        near.filter_map(|real| imitates(candidate, real).map(|m| (*real, m)))
            .max_by_key(|(_, m)| (m.level, m.prefix + m.suffix))
    }
}

pub fn analyze(wallet: &str, transfers: &[Transfer]) -> Report {
    let mut transfers: Vec<&Transfer> = transfers.iter().collect();
    transfers.sort_by_key(|t| t.time.unwrap_or(i64::MAX));
    let mut contacts: BTreeMap<String, Contact> = BTreeMap::new();
    let mut senders: BTreeMap<&str, Vec<&Transfer>> = BTreeMap::new();
    for t in &transfers {
        if t.from == wallet && t.to != wallet && t.raw > 0 {
            let c = contacts.entry(t.to.clone()).or_insert(Contact {
                address: t.to.clone(),
                payments: 0,
                first: t.time,
                last: t.time,
            });
            c.payments += 1;
            c.last = t.time.or(c.last);
        } else if t.to == wallet && t.from != wallet {
            senders.entry(t.from.as_str()).or_default().push(t);
        }
    }
    let with_wallet = |address: &str| -> Vec<Transfer> {
        transfers
            .iter()
            .filter(|t| {
                (t.from == address && t.to == wallet) || (t.from == wallet && t.to == address)
            })
            .map(|t| (*t).clone())
            .collect()
    };
    let mut findings = vec![];

    // Two addresses the wallet paid look alike: the one paid later is the suspect.
    let paid: Vec<&Contact> = contacts.values().collect();
    let index = Index::new(paid.iter().map(|c| c.address.as_str()));
    for contact in &paid {
        if let Some((real, matched)) = index.imitated_by(&contact.address) {
            let earlier = contacts[real].first.unwrap_or(i64::MAX)
                < contact.first.unwrap_or(i64::MAX)
                || (contacts[real].first == contact.first
                    && contacts[real].payments > contact.payments);
            let baited = senders.contains_key(contact.address.as_str());
            if earlier || (baited && !senders.contains_key(real)) {
                findings.push(Finding {
                    kind: Kind::Paid,
                    fake: contact.address.clone(),
                    imitates: real.to_string(),
                    matched,
                    transfers: with_wallet(&contact.address),
                });
            }
        }
    }

    // Lookalikes of a contact (or of the wallet itself) that sent the wallet something.
    let mut known: Vec<&str> = contacts.keys().map(String::as_str).collect();
    known.push(wallet);
    let index = Index::new(known.into_iter());
    for sender in senders.keys() {
        if contacts.contains_key(*sender) {
            continue; // already handled above if it is a lookalike
        }
        if let Some((real, matched)) = index.imitated_by(sender) {
            findings.push(Finding {
                kind: Kind::Bait,
                fake: sender.to_string(),
                imitates: real.to_string(),
                matched,
                transfers: with_wallet(sender),
            });
        }
    }
    findings.sort_by_key(|f| {
        (
            std::cmp::Reverse(f.kind),
            std::cmp::Reverse(f.matched.level),
            std::cmp::Reverse(f.transfers.last().and_then(|t| t.time)),
        )
    });
    Report { contacts, findings }
}

/// What to tell someone who is about to pay `address`.
#[derive(Debug, PartialEq)]
pub enum Verdict<'a> {
    /// Paid before and imitates nobody.
    Known(&'a Contact),
    /// Imitates an address the wallet pays.
    Lookalike {
        real: &'a str,
        matched: Match,
        baited: bool,
    },
    /// Never paid, resembles nobody the wallet pays.
    New,
}

pub fn check<'a>(report: &'a Report, wallet: &'a str, address: &str) -> Verdict<'a> {
    if let Some(finding) = report.finding_for(address) {
        return Verdict::Lookalike {
            real: finding.imitates.as_str(),
            matched: finding.matched,
            baited: finding.transfers.iter().any(|t| t.to == wallet),
        };
    }
    if let Some(contact) = report.contact(address) {
        return Verdict::Known(contact);
    }
    let mut known: Vec<&str> = report.contacts.keys().map(String::as_str).collect();
    known.push(wallet);
    match Index::new(known.into_iter()).imitated_by(address) {
        Some((real, matched)) => Verdict::Lookalike {
            real,
            matched,
            baited: false,
        },
        None => Verdict::New,
    }
}

pub fn is_identical(finding: &Finding) -> bool {
    finding.matched.level == Level::Identical
}

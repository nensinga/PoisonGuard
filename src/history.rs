//! Reads a wallet's history: signatures page by page, then transactions in parallel.

use crate::rpc::{Rpc, RpcError, Signature};
use crate::transfers::{transfers, Transfer};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

pub struct History {
    pub transfers: Vec<Transfer>,
    /// Newest signature read, to continue from later.
    pub newest: Option<String>,
    pub transactions: usize,
    /// Transactions the node could not return. They are left out of the analysis.
    pub unreadable: usize,
}

/// Up to `limit` signatures, newest first, stopping at `until` when given.
pub fn signatures(
    rpc: &Rpc,
    wallet: &str,
    limit: usize,
    until: Option<&str>,
) -> Result<Vec<Signature>, RpcError> {
    let mut found: Vec<Signature> = vec![];
    while found.len() < limit {
        let before = found.last().map(|s| s.signature.clone());
        let page = rpc.signatures(
            wallet,
            before.as_deref(),
            until,
            (limit - found.len()).min(1000),
        )?;
        let done = page.len() < 1000.min(limit - found.len());
        found.extend(page);
        if done {
            break;
        }
    }
    found.truncate(limit);
    Ok(found)
}

/// Fetches the given transactions with `threads` workers and collects their transfers.
pub fn read(
    rpc: &Rpc,
    signatures: &[Signature],
    threads: usize,
    progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<History, RpcError> {
    let wanted: Vec<&Signature> = signatures.iter().filter(|s| !s.failed).collect();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let results: Mutex<Vec<(usize, Option<Vec<Transfer>>)>> =
        Mutex::new(Vec::with_capacity(wanted.len()));
    let failure: Mutex<Option<RpcError>> = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..threads.max(1) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= wanted.len() || failure.lock().unwrap().is_some() {
                    return;
                }
                let signature = &wanted[i].signature;
                match rpc.transaction(signature) {
                    Ok(tx) => {
                        let found = tx.map(|tx| transfers(&tx, signature));
                        results.lock().unwrap().push((i, found));
                        progress(done.fetch_add(1, Ordering::Relaxed) + 1, wanted.len());
                    }
                    Err(error) => {
                        *failure.lock().unwrap() = Some(error);
                        return;
                    }
                }
            });
        }
    });
    if let Some(error) = failure.into_inner().unwrap() {
        return Err(error);
    }
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|(i, _)| *i);
    let unreadable = results.iter().filter(|(_, r)| r.is_none()).count();
    Ok(History {
        transfers: results
            .into_iter()
            .flat_map(|(_, r)| r.unwrap_or_default())
            .collect(),
        newest: signatures.first().map(|s| s.signature.clone()),
        transactions: wanted.len(),
        unreadable,
    })
}

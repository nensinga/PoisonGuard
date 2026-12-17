//! Small Solana JSON-RPC client: retries with growing pauses, falls back to the next endpoint, and never
//! prints an endpoint URL (it often contains an API key).

use serde_json::{json, Value};
use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const PUBLIC_RPC: &str = "https://api.mainnet-beta.solana.com";
/// Error codes that mean "busy or not ready", where asking again can work.
const RETRY_CODES: [i64; 6] = [429, -32005, -32603, -32004, -32014, -32016];

#[derive(Debug)]
pub enum RpcError {
    /// The node answered with an error that asking again will not fix.
    Refused(String),
    /// Every attempt failed: no connection, timeouts or rate limits.
    Unreachable(String),
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RpcError::Refused(text) | RpcError::Unreachable(text) => f.write_str(text),
        }
    }
}

impl std::error::Error for RpcError {}

/// One entry of getSignaturesForAddress.
#[derive(Debug, Clone)]
pub struct Signature {
    pub signature: String,
    pub slot: u64,
    pub failed: bool,
    pub block_time: Option<i64>,
}

pub struct Rpc {
    urls: Vec<String>,
    agent: ureq::Agent,
    attempts: u32,
    next: AtomicUsize,
    /// Shared pause after a rate limit, so parallel workers back off together.
    cool_down: Mutex<Option<std::time::Instant>>,
}

impl Rpc {
    pub fn new(urls: Vec<String>) -> Self {
        assert!(!urls.is_empty(), "at least one RPC URL is needed");
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(30))
            .user_agent(concat!("poison-guard/", env!("CARGO_PKG_VERSION")))
            .build();
        Rpc {
            urls,
            agent,
            attempts: 6,
            next: AtomicUsize::new(0),
            cool_down: Mutex::new(None),
        }
    }

    /// Endpoints from SOLANA_RPC_URL (comma-separated), or the free public one.
    pub fn from_env() -> Self {
        let urls = std::env::var("SOLANA_RPC_URL").unwrap_or_default();
        let urls: Vec<String> = urls
            .split(',')
            .map(str::trim)
            .filter(|u| !u.is_empty())
            .map(String::from)
            .collect();
        Rpc::new(if urls.is_empty() {
            vec![PUBLIC_RPC.to_string()]
        } else {
            urls
        })
    }

    /// Host of the first endpoint, safe to print.
    pub fn host(&self) -> String {
        let url = &self.urls[0];
        let rest = url.split("://").nth(1).unwrap_or(url);
        rest.split(['/', '?', ':']).next().unwrap_or("").to_string()
    }

    pub fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let mut problem = String::new();
        for attempt in 0..self.attempts {
            self.wait_for_cool_down();
            let url = &self.urls[self.next.fetch_add(1, Ordering::Relaxed) % self.urls.len()];
            let mut pause = Duration::from_secs((1u64 << attempt.min(4)).min(15));
            match self.agent.post(url).send_json(&body) {
                Ok(response) => match response.into_json::<Value>() {
                    Ok(answer) => match answer.get("error") {
                        None => return Ok(answer.get("result").cloned().unwrap_or(Value::Null)),
                        Some(error) => {
                            let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
                            problem = error
                                .get("message")
                                .and_then(Value::as_str)
                                .unwrap_or("error")
                                .chars()
                                .take(200)
                                .collect();
                            if !RETRY_CODES.contains(&code) {
                                return Err(RpcError::Refused(format!("{method}: {problem}")));
                            }
                        }
                    },
                    Err(_) => problem = "reply was not JSON".into(),
                },
                Err(ureq::Error::Status(code, response)) => {
                    problem = format!("HTTP {code}");
                    if code == 429 {
                        let asked = response
                            .header("Retry-After")
                            .and_then(|v| v.parse::<u64>().ok())
                            .unwrap_or(0);
                        pause = pause.max(Duration::from_secs(asked.min(60)));
                        self.start_cool_down(pause);
                    }
                }
                // Only the kind of failure: the full error would include the URL.
                Err(ureq::Error::Transport(transport)) => problem = transport.kind().to_string(),
            }
            if attempt + 1 < self.attempts {
                thread::sleep(pause);
            }
        }
        Err(RpcError::Unreachable(format!(
            "{method} failed after {} attempts: {problem}",
            self.attempts
        )))
    }

    fn start_cool_down(&self, pause: Duration) {
        *self.cool_down.lock().unwrap() = Some(std::time::Instant::now() + pause);
    }

    fn wait_for_cool_down(&self) {
        let until = *self.cool_down.lock().unwrap();
        if let Some(until) = until {
            let now = std::time::Instant::now();
            if until > now {
                thread::sleep(until - now);
            }
        }
    }

    /// Newest first. `until` stops before that signature, `before` starts after it.
    pub fn signatures(
        &self,
        address: &str,
        before: Option<&str>,
        until: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Signature>, RpcError> {
        let mut options = json!({"limit": limit.min(1000), "commitment": "confirmed"});
        if let Some(before) = before {
            options["before"] = json!(before);
        }
        if let Some(until) = until {
            options["until"] = json!(until);
        }
        let result = self.call("getSignaturesForAddress", json!([address, options]))?;
        Ok(result
            .as_array()
            .map(|rows| rows.iter().filter_map(parse_signature).collect())
            .unwrap_or_default())
    }

    /// The transaction with parsed instructions, or None when the node does not have it (yet).
    pub fn transaction(&self, signature: &str) -> Result<Option<Value>, RpcError> {
        // Version 1 transactions exist on mainnet; asking for version 0 only would make the node refuse them.
        let options = json!({"encoding": "jsonParsed", "commitment": "confirmed", "maxSupportedTransactionVersion": 1});
        let result = self.call("getTransaction", json!([signature, options]))?;
        Ok(if result.is_null() { None } else { Some(result) })
    }
}

fn parse_signature(row: &Value) -> Option<Signature> {
    Some(Signature {
        signature: row.get("signature")?.as_str()?.to_string(),
        slot: row.get("slot").and_then(Value::as_u64).unwrap_or(0),
        failed: !row.get("err").is_none_or(Value::is_null),
        block_time: row.get("blockTime").and_then(Value::as_i64),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_hides_path_and_key() {
        let rpc = Rpc::new(vec![
            "https://mainnet.example.com/v1/SECRET_KEY?api-key=x".into()
        ]);
        assert_eq!(rpc.host(), "mainnet.example.com");
    }

    #[test]
    fn signature_rows() {
        let row = json!({"signature": "abc", "slot": 7, "err": null, "blockTime": 100});
        let parsed = parse_signature(&row).unwrap();
        assert_eq!(
            (
                parsed.signature.as_str(),
                parsed.slot,
                parsed.failed,
                parsed.block_time
            ),
            ("abc", 7, false, Some(100))
        );
        let failed =
            parse_signature(&json!({"signature": "x", "err": {"InstructionError": [0, "Custom"]}}))
                .unwrap();
        assert!(failed.failed);
    }
}

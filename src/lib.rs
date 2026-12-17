//! poison-guard: finds address poisoning on Solana.
//!
//! Address poisoning: after you pay someone, an attacker sends you a tiny transfer from an address that
//! starts and ends like theirs. Next time you copy the "recent" address from your history, you pay the
//! attacker. This crate reads a wallet's history, learns which addresses it really pays, and flags every
//! address that imitates one of them.

pub mod guard;
pub mod history;
pub mod lookalike;
pub mod rpc;
pub mod text;
pub mod transfers;
pub mod watch;

/// "34BpqRA1e29G229yLPfuii5SpwGrjmdDS9fKhFzJs7SM" -> "34Bp…s7SM", the way most wallets show it.
pub fn short(address: &str) -> String {
    if address.len() <= 10 {
        return address.to_string();
    }
    format!("{}…{}", &address[..4], &address[address.len() - 4..])
}

/// A Solana address: 32 bytes written in base58.
pub fn is_address(text: &str) -> bool {
    const ALPHABET: &[u8] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
    if !(32..=44).contains(&text.len()) {
        return false;
    }
    let mut bytes: Vec<u8> = vec![]; // little-endian base-256 digits
    for c in text.bytes() {
        let Some(mut carry) = ALPHABET.iter().position(|&a| a == c).map(|v| v as u32) else {
            return false;
        };
        for byte in bytes.iter_mut() {
            carry += (*byte as u32) * 58;
            *byte = (carry & 0xff) as u8;
            carry >>= 8;
        }
        while carry > 0 {
            bytes.push((carry & 0xff) as u8);
            carry >>= 8;
        }
    }
    let zeros = text.bytes().take_while(|&c| c == b'1').count();
    bytes.len() + zeros == 32
}

/// Unix seconds as "2026-12-17 09:47 UTC", without a date library.
pub fn when(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year}-{month:02}-{day:02} {:02}:{:02} UTC",
        rest / 3600,
        rest % 3600 / 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_addresses() {
        assert_eq!(
            short("34BpqRA1e29G229yLPfuii5SpwGrjmdDS9fKhFzJs7SM"),
            "34Bp…s7SM"
        );
    }

    #[test]
    fn addresses() {
        assert!(is_address("34BpqRA1e29G229yLPfuii5SpwGrjmdDS9fKhFzJs7SM"));
        assert!(is_address("11111111111111111111111111111111"));
        assert!(!is_address("34BpqRA1e29G229yLPfuii5SpwGrjmdDS9fKhFzJs7S0"));
        assert!(!is_address("hello"));
    }

    #[test]
    fn dates() {
        assert_eq!(when(0), "1970-01-01 00:00 UTC");
        assert_eq!(when(1_797_500_828), "2026-12-17 09:47 UTC");
        assert_eq!(when(951_782_400), "2000-02-29 00:00 UTC");
    }
}

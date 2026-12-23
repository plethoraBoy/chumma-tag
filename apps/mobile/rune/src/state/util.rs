use super::*;

/// True for an `http://` or `https://` URL with a non-empty host. Used for the
/// developer-configurable API server, the one free-form URL in the client.
pub fn is_http_url(raw: &str) -> bool {
    let value = raw.trim();
    let lower = value.to_ascii_lowercase();
    let rest = if let Some(rest) = lower.strip_prefix("https://") {
        rest
    } else if let Some(rest) = lower.strip_prefix("http://") {
        rest
    } else {
        return false;
    };
    let host = rest.split('/').next().unwrap_or("");
    !host.is_empty()
        && !host.contains(' ')
        && !host.chars().any(char::is_control)
        && !value.chars().any(char::is_control)
}

/// Turn an API error body into a user-facing line (used by screens for
/// inline validation too).
pub fn api_error_message(body: &Value) -> Option<String> {
    body.get("error")?
        .get("message")?
        .as_str()
        .map(str::to_string)
}

/// Verify a peer's device key log: the hash chain, the signed checkpoint and
/// the pin from last time. Returns whether the pin changed (so it is saved).
pub(super) fn verify_transparency(
    state: &mut State,
    peer: Uuid,
    body: &Value,
) -> Result<bool, String> {
    let log: KeyTransparencyResponse =
        serde_json::from_value(body.clone()).map_err(|_| "malformed key log".to_string())?;
    for pair in log.entries.windows(2) {
        if pair[0].entry_hash != pair[1].prev_hash {
            return Err("the key log chain is broken".into());
        }
    }
    match log.entries.last() {
        Some(head) => {
            if log.checkpoint.seq != head.seq || log.checkpoint.head_hash != head.entry_hash {
                return Err("the checkpoint does not match the log".into());
            }
        }
        None => {
            if log.checkpoint.seq != 0 {
                return Err("the checkpoint claims entries the log does not show".into());
            }
        }
    }
    let public = hex_to_base64(&log.checkpoint.public_key)
        .ok_or_else(|| "bad checkpoint key".to_string())?;
    let signature = hex_to_base64(&log.checkpoint.signature)
        .ok_or_else(|| "bad checkpoint signature".to_string())?;
    let key = vodozemac::Ed25519PublicKey::from_base64(&public)
        .map_err(|_| "bad checkpoint key".to_string())?;
    let signature = vodozemac::Ed25519Signature::from_base64(&signature)
        .map_err(|_| "bad checkpoint signature".to_string())?;
    let statement = format!(
        "chummatag-transparency-checkpoint:v1:{}:{}",
        log.checkpoint.seq, log.checkpoint.head_hash
    );
    key.verify(statement.as_bytes(), &signature)
        .map_err(|_| "the checkpoint signature is invalid".to_string())?;

    if let Some((_, pinned_seq, pinned_head)) =
        state.transparency.iter().find(|(user, _, _)| *user == peer)
    {
        if log.checkpoint.seq < *pinned_seq {
            return Err("the server went backwards".into());
        }
        if *pinned_seq > 0 {
            let found = log
                .entries
                .iter()
                .find(|entry| entry.seq == *pinned_seq)
                .map(|entry| &entry.entry_hash);
            if found != Some(pinned_head) {
                return Err("the device history was rewritten".into());
            }
        }
    }
    match state
        .transparency
        .iter_mut()
        .find(|(user, _, _)| *user == peer)
    {
        Some(pin) => {
            let changed = pin.1 != log.checkpoint.seq || pin.2 != log.checkpoint.head_hash;
            pin.1 = log.checkpoint.seq;
            pin.2 = log.checkpoint.head_hash;
            Ok(changed)
        }
        None => {
            state
                .transparency
                .push((peer, log.checkpoint.seq, log.checkpoint.head_hash));
            Ok(true)
        }
    }
}

/// Hex string to base64, for the vodozemac verifier.
fn hex_to_base64(hex: &str) -> Option<String> {
    let hex = hex.trim();
    if !hex.len().is_multiple_of(2) {
        return None;
    }
    let bytes: Option<Vec<u8>> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
        .collect();
    Some(base64::engine::general_purpose::STANDARD.encode(bytes?))
}

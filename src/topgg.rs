//! top.gg integration: server-count posting, command list sync and vote webhooks.
//!
//! Everything here is optional and silent when the matching environment variable is
//! missing:
//!
//! * `TOPGG_TOKEN`          – API token of the bot's top.gg page (posts stats and commands)
//! * `TOPGG_WEBHOOK_SECRET` – secret from the webhook settings (`whs_...`, or the legacy
//!   shared secret), used to verify vote webhooks
//! * `TOPGG_VOTE_URL`       – optional override of the vote link shown by `/vote`

use hmac::{Hmac, Mac};
use poise::serenity_prelude as serenity;
use serde_json::Value;
use sha2::Sha256;
use std::time::Duration;
use tracing::{info, warn};

type HmacSha256 = Hmac<Sha256>;

const API_BASE: &str = "https://top.gg/api/v1";
/// Signed webhooks older than this are rejected (replay protection).
const MAX_SIGNATURE_AGE_SECS: i64 = 300;

pub fn vote_url(bot_id: u64) -> String {
    std::env::var("TOPGG_VOTE_URL")
        .ok()
        .filter(|v| v.starts_with("https://"))
        .unwrap_or_else(|| format!("https://top.gg/bot/{bot_id}/vote"))
}

pub fn token() -> Option<String> {
    std::env::var("TOPGG_TOKEN")
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

fn webhook_secret() -> Option<String> {
    std::env::var("TOPGG_WEBHOOK_SECRET")
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

pub fn webhook_configured() -> bool {
    webhook_secret().is_some()
}

/// Post the server count every 30 minutes and push the slash command list once.
pub fn spawn_reporter(
    http: reqwest::Client,
    ctx: serenity::Context,
    commands: serde_json::Value,
) {
    let Some(token) = token() else {
        info!("TOPGG_TOKEN is not set; top.gg stats reporting is disabled");
        return;
    };
    tokio::spawn(async move {
        // Give the gateway a moment to deliver all guilds before the first report.
        tokio::time::sleep(Duration::from_secs(20)).await;
        match http
            .put(format!("{API_BASE}/projects/@me/commands"))
            .bearer_auth(&token)
            .json(&commands)
            .send()
            .await
        {
            Ok(response) if response.status().is_success() => {
                info!("synced the command list with top.gg")
            }
            Ok(response) => warn!(status = %response.status(), "top.gg command sync was rejected"),
            Err(error) => warn!(%error, "top.gg command sync failed"),
        }
        loop {
            let servers = ctx.cache.guild_count();
            match http
                .patch(format!("{API_BASE}/projects/@me/metrics"))
                .bearer_auth(&token)
                .json(&serde_json::json!({ "server_count": servers }))
                .send()
                .await
            {
                Ok(response) if response.status().is_success() => {
                    info!(servers, "posted server count to top.gg")
                }
                Ok(response) => {
                    warn!(status = %response.status(), "top.gg stats post was rejected")
                }
                Err(error) => warn!(%error, "top.gg stats post failed"),
            }
            tokio::time::sleep(Duration::from_secs(30 * 60)).await;
        }
    });
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn hex_decode(value: &str) -> Option<Vec<u8>> {
    if value.len() % 2 != 0 || !value.is_ascii() {
        return None;
    }
    (0..value.len() / 2)
        .map(|i| u8::from_str_radix(&value[2 * i..2 * i + 2], 16).ok())
        .collect()
}

/// Verify a webhook request. Supports the signed v1 format
/// (`x-topgg-signature: t=<unix>,v1=<hex hmac of "<t>.<body>">`) and the legacy
/// `Authorization: <secret>` header.
pub fn verify_webhook(
    signature_header: Option<&str>,
    authorization_header: Option<&str>,
    body: &[u8],
    now: i64,
) -> bool {
    let Some(secret) = webhook_secret() else {
        return false;
    };
    verify_with_secret(&secret, signature_header, authorization_header, body, now)
}

fn verify_with_secret(
    secret: &str,
    signature_header: Option<&str>,
    authorization_header: Option<&str>,
    body: &[u8],
    now: i64,
) -> bool {
    if let Some(header) = signature_header {
        let mut timestamp = None;
        let mut signature = None;
        for part in header.split(',') {
            match part.trim().split_once('=') {
                Some(("t", value)) => timestamp = value.trim().parse::<i64>().ok(),
                Some(("v1", value)) => signature = hex_decode(value.trim()),
                _ => {}
            }
        }
        let (Some(timestamp), Some(signature)) = (timestamp, signature) else {
            return false;
        };
        if (now - timestamp).abs() > MAX_SIGNATURE_AGE_SECS {
            return false;
        }
        let Ok(mut mac) = HmacSha256::new_from_slice(secret.as_bytes()) else {
            return false;
        };
        mac.update(timestamp.to_string().as_bytes());
        mac.update(b".");
        mac.update(body);
        return mac.verify_slice(&signature).is_ok();
    }
    authorization_header
        .map(|value| constant_time_eq(value.trim().as_bytes(), secret.as_bytes()))
        .unwrap_or(false)
}

/// A vote extracted from a webhook payload.
pub struct Vote {
    pub user_id: u64,
    pub weekend: bool,
}

/// Extract the voter from a webhook body. Returns `None` for test events and for
/// payloads that are not votes. The parser accepts both the legacy payload
/// (`{"user":"123","type":"upvote","isWeekend":true}`) and nested v1 shapes.
pub fn parse_vote(body: &[u8]) -> Option<Vote> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let kind = value
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("vote.create")
        .to_ascii_lowercase();
    if kind.contains("test") || !(kind.contains("vote") || kind.contains("upvote")) {
        return None;
    }
    let id_of = |v: &Value| -> Option<u64> {
        match v {
            Value::String(s) => s.parse().ok(),
            Value::Number(n) => n.as_u64(),
            _ => None,
        }
        .filter(|id| *id > 0)
    };
    let user_id = [
        "/data/user/platform_id",
        "/user/platform_id",
        "/data/user/id",
        "/user/id",
        "/data/user",
        "/user",
    ]
    .iter()
    .find_map(|pointer| value.pointer(pointer).and_then(id_of))?;
    let weekend = ["/isWeekend", "/is_weekend", "/data/weekend", "/data/is_weekend"]
        .iter()
        .any(|pointer| value.pointer(pointer).and_then(Value::as_bool) == Some(true));
    Some(Vote { user_id, weekend })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sign(secret: &str, timestamp: i64, body: &[u8]) -> String {
        let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("{timestamp}.").as_bytes());
        mac.update(body);
        let hex: String = mac
            .finalize()
            .into_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        format!("t={timestamp},v1={hex}")
    }

    #[test]
    fn signed_webhook_is_verified() {
        let body = br#"{"type":"vote.create"}"#;
        let header = sign("whs_secret", 1_000, body);
        assert!(verify_with_secret("whs_secret", Some(&header), None, body, 1_010));
        assert!(!verify_with_secret("wrong", Some(&header), None, body, 1_010));
        assert!(!verify_with_secret("whs_secret", Some(&header), None, b"{}", 1_010));
        // Replay protection.
        assert!(!verify_with_secret("whs_secret", Some(&header), None, body, 5_000));
    }

    #[test]
    fn legacy_authorization_header_is_accepted() {
        assert!(verify_with_secret("s3cret", None, Some("s3cret"), b"{}", 0));
        assert!(!verify_with_secret("s3cret", None, Some("nope"), b"{}", 0));
        assert!(!verify_with_secret("s3cret", None, None, b"{}", 0));
    }

    #[test]
    fn votes_are_parsed_and_tests_ignored() {
        let vote = parse_vote(br#"{"bot":"1","user":"42","type":"upvote","isWeekend":true}"#)
            .unwrap();
        assert_eq!(vote.user_id, 42);
        assert!(vote.weekend);
        let nested =
            parse_vote(br#"{"type":"vote.create","data":{"user":{"platform_id":"77"}}}"#).unwrap();
        assert_eq!(nested.user_id, 77);
        assert!(parse_vote(br#"{"type":"test","user":"42"}"#).is_none());
        assert!(parse_vote(br#"{"type":"webhook.test"}"#).is_none());
        assert!(parse_vote(b"not json").is_none());
    }
}

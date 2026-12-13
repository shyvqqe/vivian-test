//! FileGuard: optional VirusTotal hash lookups for risky attachments.
//!
//! * Opt-in per server (`fileguard_enabled` in the dashboard) and only active when
//!   `VIRUSTOTAL_API_KEY` is configured.
//! * Only the SHA-256 hash of a file is sent to VirusTotal, never the file itself.
//! * Only "risky" file types (executables, scripts, archives, macro documents) are
//!   checked; pictures, videos and plain text are ignored.
//! * Lookups are throttled to stay inside the free VirusTotal quota.

use poise::serenity_prelude as serenity;
use reqwest::Client;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{sync::OnceLock, time::Duration};
use tokio::{sync::Mutex, time::Instant};
use tracing::{error, info, warn};

const MAX_FILE_SIZE_BYTES: u32 = 25 * 1024 * 1024;
const VT_API_URL: &str = "https://www.virustotal.com/api/v3";
/// Free VirusTotal keys allow 4 requests per minute.
const MIN_REQUEST_GAP: Duration = Duration::from_secs(16);

const RISKY_EXTENSIONS: &[&str] = &[
    "exe", "msi", "bat", "cmd", "scr", "com", "pif", "jar", "apk", "dll", "ps1", "vbs", "vbe",
    "js", "jse", "wsf", "lnk", "hta", "iso", "img", "zip", "rar", "7z", "gz", "tar", "docm",
    "xlsm", "pptm", "dmg", "pkg", "appimage", "sh", "reg",
];

#[derive(Deserialize)]
struct VtResponse {
    data: Option<VtData>,
}
#[derive(Deserialize)]
struct VtData {
    attributes: VtAttributes,
}
#[derive(Deserialize)]
struct VtAttributes {
    last_analysis_stats: VtStats,
}
#[derive(Deserialize)]
struct VtStats {
    malicious: u32,
    suspicious: u32,
    harmless: u32,
    undetected: u32,
}

enum Verdict {
    Clean,
    Suspicious(String),
    Malicious(String),
}

fn is_risky(filename: &str) -> bool {
    filename
        .rsplit_once('.')
        .map(|(_, ext)| RISKY_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

fn verdict(stats: &VtStats) -> Verdict {
    let total = stats.malicious + stats.suspicious + stats.harmless + stats.undetected;
    if total == 0 {
        return Verdict::Clean;
    }
    let ratio = stats.malicious as f64 / total as f64;
    if stats.malicious >= 5 || ratio >= 0.2 {
        Verdict::Malicious(format!(
            "Движков, обнаруживших угрозу: {} из {total}.",
            stats.malicious
        ))
    } else if stats.malicious > 0 || stats.suspicious > 2 {
        Verdict::Suspicious(format!(
            "Подозрительных срабатываний: malicious {}, suspicious {}.",
            stats.malicious, stats.suspicious
        ))
    } else {
        Verdict::Clean
    }
}

async fn throttle() {
    static LAST: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    let mut last = LAST.get_or_init(|| Mutex::new(None)).lock().await;
    if let Some(previous) = *last {
        let elapsed = previous.elapsed();
        if elapsed < MIN_REQUEST_GAP {
            tokio::time::sleep(MIN_REQUEST_GAP - elapsed).await;
        }
    }
    *last = Some(Instant::now());
}

/// Check the attachments of a guild message. Never fails the caller; problems are logged.
pub async fn scan_message(ctx: serenity::Context, http: Client, msg: serenity::Message) {
    let Ok(api_key) = std::env::var("VIRUSTOTAL_API_KEY") else {
        return;
    };
    if api_key.trim().is_empty() {
        return;
    }
    for attachment in &msg.attachments {
        if !is_risky(&attachment.filename) {
            continue;
        }
        if attachment.size > MAX_FILE_SIZE_BYTES {
            info!(file = %attachment.filename, "FileGuard skipped an oversized attachment");
            continue;
        }
        let bytes = match http.get(&attachment.url).send().await {
            Ok(response) if response.status().is_success() => match response.bytes().await {
                Ok(bytes) => bytes,
                Err(err) => {
                    warn!(error = %err, "FileGuard could not read attachment body");
                    continue;
                }
            },
            Ok(response) => {
                warn!(status = %response.status(), "FileGuard could not download attachment");
                continue;
            }
            Err(err) => {
                warn!(error = %err, "FileGuard download failed");
                continue;
            }
        };
        let hash = format!("{:x}", Sha256::digest(&bytes));
        throttle().await;
        let response = http
            .get(format!("{VT_API_URL}/files/{hash}"))
            .header("x-apikey", api_key.trim())
            .send()
            .await;
        let stats = match response {
            Ok(resp) if resp.status() == 200 => match resp.json::<VtResponse>().await {
                Ok(VtResponse {
                    data: Some(data),
                }) => data.attributes.last_analysis_stats,
                Ok(_) => continue,
                Err(err) => {
                    error!(error = %err, "FileGuard could not parse the VirusTotal response");
                    continue;
                }
            },
            // Unknown files are not reported: that would flag every new file.
            Ok(resp) if resp.status() == 404 => continue,
            Ok(resp) => {
                warn!(status = %resp.status(), "VirusTotal lookup failed");
                continue;
            }
            Err(err) => {
                error!(error = %err, "VirusTotal request failed");
                continue;
            }
        };
        match verdict(&stats) {
            Verdict::Clean => {}
            Verdict::Suspicious(reason) => {
                let _ = msg
                    .channel_id
                    .send_message(
                        &ctx.http,
                        serenity::CreateMessage::new()
                            .content(format!(
                                "🛡️ **Vivian FileGuard**\nФайл `{}` выглядит подозрительно. {reason}\nОткрывай его только если уверен(а) в источнике.",
                                attachment.filename.replace('`', "'")
                            ))
                            .reference_message(&msg)
                            .allowed_mentions(serenity::CreateAllowedMentions::new()),
                    )
                    .await;
            }
            Verdict::Malicious(reason) => {
                let deleted = msg.delete(&ctx.http).await.is_ok();
                let _ = msg
                    .channel_id
                    .send_message(
                        &ctx.http,
                        serenity::CreateMessage::new()
                            .content(format!(
                                "🚫 **Vivian FileGuard**\nФайл `{}` {}. {reason}",
                                attachment.filename.replace('`', "'"),
                                if deleted {
                                    "удалён: найдено вредоносное ПО"
                                } else {
                                    "содержит вредоносное ПО (удалить сообщение не удалось — нужно право Manage Messages)"
                                }
                            ))
                            .allowed_mentions(serenity::CreateAllowedMentions::new()),
                    )
                    .await;
                if deleted {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_risky_extensions_are_scanned() {
        assert!(is_risky("setup.EXE"));
        assert!(is_risky("archive.zip"));
        assert!(!is_risky("photo.png"));
        assert!(!is_risky("notes.txt"));
        assert!(!is_risky("noextension"));
    }

    #[test]
    fn verdict_thresholds() {
        let clean = VtStats { malicious: 0, suspicious: 0, harmless: 50, undetected: 10 };
        assert!(matches!(verdict(&clean), Verdict::Clean));
        let bad = VtStats { malicious: 12, suspicious: 0, harmless: 40, undetected: 10 };
        assert!(matches!(verdict(&bad), Verdict::Malicious(_)));
        let odd = VtStats { malicious: 1, suspicious: 0, harmless: 60, undetected: 10 };
        assert!(matches!(verdict(&odd), Verdict::Suspicious(_)));
    }
}

use crate::config::AppConfig;
use crate::models::ThreatRecord;
use crate::store::BotState;
use anyhow::{anyhow, Result};
use chrono::Utc;
use poise::serenity_prelude::{
    self as serenity, CreateEmbed, CreateMessage, GuildId, Message, UserId,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::time::Duration;

const EMBED_DANGER: u32 = 0xE05A6D;

#[derive(Clone, Debug)]
pub struct VtReport {
    pub target_label: String,
    pub kind: &'static str,
    pub malicious: u64,
    pub suspicious: u64,
    pub harmless: u64,
    pub undetected: u64,
    pub permalink: String,
    pub flagged_engines: Vec<String>,
    pub found: bool,
}

impl VtReport {
    pub fn is_threat(&self) -> bool {
        self.malicious >= 1 || self.suspicious >= 2
    }
}

#[derive(Clone, Debug)]
pub struct ThreatAssessment {
    pub bot_name: String,
    pub bot_id: Option<String>,
    pub verdict: String,
    pub is_malicious: bool,
    pub risk_score: i64,
    pub summary: String,
    pub sources: Vec<String>,
}

#[derive(Clone, Debug)]
struct WebEvidence {
    domain: String,
    title: String,
    snippet: String,
    url: String,
    weight: i64,
}

fn base64url_nopad(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((input.len() * 4 + 2) / 3);
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i];
        let b1 = if i + 1 < input.len() { input[i + 1] } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] } else { 0 };

        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if i + 1 < input.len() {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        }
        if i + 2 < input.len() {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        }
        i += 3;
    }
    out
}

pub fn extract_urls(text: &str) -> Vec<String> {
    let mut urls = Vec::new();
    let mut seen = HashSet::new();
    for token in text.split_whitespace() {
        let trimmed = token.trim_matches(|c: char| {
            matches!(
                c,
                '<' | '>' | '(' | ')' | '[' | ']' | '{' | '}' | '"' | '\'' | ',' | ';' | '!' | '?'
            )
        });
        let lower = trimmed.to_lowercase();
        if (lower.starts_with("http://") || lower.starts_with("https://"))
            && url::Url::parse(trimmed).is_ok()
            && seen.insert(trimmed.to_string())
        {
            urls.push(trimmed.to_string());
        }
    }
    urls
}

fn is_safe_media_host(raw_url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw_url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let h = host.to_lowercase();
    let safe_domains = [
        "discord.com",
        "discordapp.com",
        "cdn.discordapp.com",
        "media.discordapp.net",
        "tenor.com",
        "giphy.com",
        "youtube.com",
        "www.youtube.com",
        "youtu.be",
        "open.spotify.com",
        "music.yandex.ru",
        "music.yandex.com",
        "soundcloud.com",
        "github.com",
        "reddit.com",
        "www.reddit.com",
    ];
    safe_domains.iter().any(|d| h == *d || h.ends_with(&format!(".{d}")))
}

fn parse_vt_attributes(
    attrs: &Value,
    target_label: String,
    kind: &'static str,
    permalink: String,
) -> VtReport {
    let stats = &attrs["last_analysis_stats"];
    let malicious = stats["malicious"].as_u64().unwrap_or(0);
    let suspicious = stats["suspicious"].as_u64().unwrap_or(0);
    let harmless = stats["harmless"].as_u64().unwrap_or(0);
    let undetected = stats["undetected"].as_u64().unwrap_or(0);

    let mut flagged_engines = Vec::new();
    if let Some(results) = attrs["last_analysis_results"].as_object() {
        for (engine, item) in results {
            let cat = item["category"].as_str().unwrap_or("");
            if cat == "malicious" || cat == "suspicious" {
                let res = item["result"].as_str().unwrap_or(cat);
                flagged_engines.push(format!("{engine}: {res}"));
                if flagged_engines.len() >= 5 {
                    break;
                }
            }
        }
    }

    VtReport {
        target_label,
        kind,
        malicious,
        suspicious,
        harmless,
        undetected,
        permalink,
        flagged_engines,
        found: true,
    }
}

pub async fn scan_url_virustotal(
    http: &reqwest::Client,
    api_key: &str,
    raw_url: &str,
    submit_if_missing: bool,
) -> Result<VtReport> {
    let url_id = base64url_nopad(raw_url.as_bytes());
    let permalink = format!("https://www.virustotal.com/gui/url/{url_id}");
    let lookup_url = format!("https://www.virustotal.com/api/v3/urls/{url_id}");

    let resp = http
        .get(&lookup_url)
        .header("x-apikey", api_key)
        .timeout(Duration::from_secs(10))
        .send()
        .await?;

    if resp.status().is_success() {
        let payload: Value = resp.json().await?;
        return Ok(parse_vt_attributes(
            &payload["data"]["attributes"],
            raw_url.to_string(),
            "url",
            permalink,
        ));
    }

    if resp.status() == reqwest::StatusCode::NOT_FOUND && submit_if_missing {
        let submit_resp = http
            .post("https://www.virustotal.com/api/v3/urls")
            .header("x-apikey", api_key)
            .form(&[("url", raw_url)])
            .timeout(Duration::from_secs(10))
            .send()
            .await?;

        if submit_resp.status().is_success() {
            let submit_json: Value = submit_resp.json().await?;
            if let Some(analysis_id) = submit_json["data"]["id"].as_str() {
                tokio::time::sleep(Duration::from_millis(1600)).await;
                let analysis_url =
                    format!("https://www.virustotal.com/api/v3/analyses/{analysis_id}");
                if let Ok(a_resp) = http
                    .get(&analysis_url)
                    .header("x-apikey", api_key)
                    .timeout(Duration::from_secs(10))
                    .send()
                    .await
                {
                    if a_resp.status().is_success() {
                        let a_json: Value = a_resp.json().await?;
                        let stats = &a_json["data"]["attributes"]["stats"];
                        let malicious = stats["malicious"].as_u64().unwrap_or(0);
                        let suspicious = stats["suspicious"].as_u64().unwrap_or(0);
                        let harmless = stats["harmless"].as_u64().unwrap_or(0);
                        let undetected = stats["undetected"].as_u64().unwrap_or(0);
                        return Ok(VtReport {
                            target_label: raw_url.to_string(),
                            kind: "url",
                            malicious,
                            suspicious,
                            harmless,
                            undetected,
                            permalink,
                            flagged_engines: Vec::new(),
                            found: true,
                        });
                    }
                }
            }
        }
    }

    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(VtReport {
            target_label: raw_url.to_string(),
            kind: "url",
            malicious: 0,
            suspicious: 0,
            harmless: 0,
            undetected: 0,
            permalink,
            flagged_engines: Vec::new(),
            found: false,
        });
    }

    Err(anyhow!("VirusTotal URL check status {}", resp.status()))
}

pub async fn scan_bytes_virustotal(
    http: &reqwest::Client,
    api_key: &str,
    filename: &str,
    bytes: &[u8],
    upload_if_missing: bool,
) -> Result<VtReport> {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let sha256 = hex::encode(hasher.finalize());
    let permalink = format!("https://www.virustotal.com/gui/file/{sha256}");
    let lookup_url = format!("https://www.virustotal.com/api/v3/files/{sha256}");

    let resp = http
        .get(&lookup_url)
        .header("x-apikey", api_key)
        .timeout(Duration::from_secs(10))
        .send()
        .await?;

    if resp.status().is_success() {
        let payload: Value = resp.json().await?;
        return Ok(parse_vt_attributes(
            &payload["data"]["attributes"],
            format!("{filename} ({sha256})"),
            "file",
            permalink,
        ));
    }

    if resp.status() == reqwest::StatusCode::NOT_FOUND
        && upload_if_missing
        && bytes.len() <= 24 * 1024 * 1024
    {
        let part = reqwest::multipart::Part::bytes(bytes.to_vec())
            .file_name(filename.to_string());
        let form = reqwest::multipart::Form::new().part("file", part);
        let up_resp = http
            .post("https://www.virustotal.com/api/v3/files")
            .header("x-apikey", api_key)
            .multipart(form)
            .timeout(Duration::from_secs(20))
            .send()
            .await?;

        if up_resp.status().is_success() {
            let up_json: Value = up_resp.json().await?;
            if let Some(analysis_id) = up_json["data"]["id"].as_str() {
                tokio::time::sleep(Duration::from_millis(2200)).await;
                let analysis_url =
                    format!("https://www.virustotal.com/api/v3/analyses/{analysis_id}");
                if let Ok(a_resp) = http
                    .get(&analysis_url)
                    .header("x-apikey", api_key)
                    .timeout(Duration::from_secs(10))
                    .send()
                    .await
                {
                    if a_resp.status().is_success() {
                        let a_json: Value = a_resp.json().await?;
                        let stats = &a_json["data"]["attributes"]["stats"];
                        let malicious = stats["malicious"].as_u64().unwrap_or(0);
                        let suspicious = stats["suspicious"].as_u64().unwrap_or(0);
                        let harmless = stats["harmless"].as_u64().unwrap_or(0);
                        let undetected = stats["undetected"].as_u64().unwrap_or(0);
                        return Ok(VtReport {
                            target_label: format!("{filename} ({sha256})"),
                            kind: "file",
                            malicious,
                            suspicious,
                            harmless,
                            undetected,
                            permalink,
                            flagged_engines: Vec::new(),
                            found: true,
                        });
                    }
                }
            }
        }
    }

    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(VtReport {
            target_label: format!("{filename} ({sha256})"),
            kind: "file",
            malicious: 0,
            suspicious: 0,
            harmless: 0,
            undetected: 0,
            permalink,
            flagged_engines: Vec::new(),
            found: false,
        });
    }

    Err(anyhow!("VirusTotal file check status {}", resp.status()))
}

pub async fn auto_check_message_virustotal(
    state: &BotState,
    api_key: &str,
    msg: &Message,
) -> Option<VtReport> {
    let now_ts = Utc::now().timestamp();

    for att in msg.attachments.iter().take(2) {
        if att.size > 12 * 1024 * 1024 {
            continue;
        }
        if let Ok(resp) = state
            .http_client
            .get(&att.url)
            .timeout(Duration::from_secs(8))
            .send()
            .await
        {
            if let Ok(bytes) = resp.bytes().await {
                let mut hasher = Sha256::new();
                hasher.update(&bytes);
                let sha256 = hex::encode(hasher.finalize());
                let cache_key = format!("file:{sha256}");

                let cached = {
                    let guard = state.vt_cache.read().await;
                    guard
                        .get(&cache_key)
                        .filter(|(ts, ..)| now_ts - *ts < 1800)
                        .cloned()
                };

                if let Some((_, is_mal, mal, susp, link)) = cached {
                    if is_mal {
                        return Some(VtReport {
                            target_label: att.filename.clone(),
                            kind: "file",
                            malicious: mal,
                            suspicious: susp,
                            harmless: 0,
                            undetected: 0,
                            permalink: link,
                            flagged_engines: Vec::new(),
                            found: true,
                        });
                    }
                    continue;
                }

                if let Ok(report) = scan_bytes_virustotal(
                    &state.http_client,
                    api_key,
                    &att.filename,
                    &bytes,
                    false,
                )
                .await
                {
                    let is_mal = report.is_threat();
                    {
                        let mut guard = state.vt_cache.write().await;
                        if guard.len() > 500 {
                            guard.clear();
                        }
                        guard.insert(
                            cache_key,
                            (
                                now_ts,
                                is_mal,
                                report.malicious,
                                report.suspicious,
                                report.permalink.clone(),
                            ),
                        );
                    }
                    if is_mal {
                        return Some(report);
                    }
                }
            }
        }
    }

    let urls = extract_urls(&msg.content);
    for raw_url in urls.into_iter().take(2) {
        if is_safe_media_host(&raw_url) {
            continue;
        }
        let cache_key = format!("url:{raw_url}");
        let cached = {
            let guard = state.vt_cache.read().await;
            guard
                .get(&cache_key)
                .filter(|(ts, ..)| now_ts - *ts < 1800)
                .cloned()
        };

        if let Some((_, is_mal, mal, susp, link)) = cached {
            if is_mal {
                return Some(VtReport {
                    target_label: raw_url,
                    kind: "url",
                    malicious: mal,
                    suspicious: susp,
                    harmless: 0,
                    undetected: 0,
                    permalink: link,
                    flagged_engines: Vec::new(),
                    found: true,
                });
            }
            continue;
        }

        if let Ok(report) =
            scan_url_virustotal(&state.http_client, api_key, &raw_url, false).await
        {
            let is_mal = report.is_threat();
            {
                let mut guard = state.vt_cache.write().await;
                if guard.len() > 500 {
                    guard.clear();
                }
                guard.insert(
                    cache_key,
                    (
                        now_ts,
                        is_mal,
                        report.malicious,
                        report.suspicious,
                        report.permalink.clone(),
                    ),
                );
            }
            if is_mal {
                return Some(report);
            }
        }
    }

    None
}

fn clean_bot_label(raw: &str) -> String {
    let trimmed = raw.trim();
    let without_discrim = trimmed
        .split('#')
        .next()
        .unwrap_or(trimmed)
        .trim();
    without_discrim.to_string()
}

fn text_mentions_target(text_lower: &str, name_lower: &str, bot_id: Option<&str>) -> bool {
    if let Some(id) = bot_id {
        if !id.is_empty() && text_lower.contains(&id.to_lowercase()) {
            return true;
        }
    }
    if name_lower.len() >= 3 && text_lower.contains(name_lower) {
        return true;
    }
    false
}

fn count_threat_signals(text_lower: &str) -> i64 {
    let strong_terms = [
        "nuke",
        "nuker",
        "nuking",
        "nuked",
        "raid bot",
        "raider",
        "raided",
        "crasher",
        "wizz",
        "token grab",
        "grabber",
        "stealer",
        "phishing",
        "deleted all channels",
        "destroyed server",
        "banned everyone",
        "сносер",
        "сносит сервер",
        "крашер",
        "краш бот",
        "рейд бот",
        "рейдер",
        "взлом",
        "стиллер",
    ];
    let medium_terms = [
        "scam",
        "scammer",
        "malicious",
        "malware",
        "trojan",
        "hack",
        "spam bot",
        "скам",
        "вирус",
        "мошен",
        "жалоб",
        "бан",
        "ban this bot",
        "do not add",
        "warning",
    ];
    let context_terms = ["discord", "bot", "server", "дискорд", "бот", "сервер"];

    let has_context = context_terms.iter().any(|t| text_lower.contains(t));
    if !has_context {
        return 0;
    }

    let strong_hits = strong_terms
        .iter()
        .filter(|t| text_lower.contains(**t))
        .count() as i64;
    let med_hits = medium_terms
        .iter()
        .filter(|t| text_lower.contains(**t))
        .count() as i64;
    strong_hits * 22 + med_hits * 10
}

fn decode_html_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
}

fn strip_html_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    decode_html_entities(&out)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn trusted_domain_bonus(domain: &str) -> i64 {
    let trusted = [
        "reddit.com",
        "github.com",
        "top.gg",
        "discord.bots.gg",
        "discordextremelist.xyz",
        "trustpilot.com",
        "scamadviser.com",
        "virustotal.com",
        "malwarebytes.com",
        "discord.id",
        "lolz.live",
        "zelenka.guru",
        "youtube.com",
    ];
    if trusted.iter().any(|d| domain == *d || domain.ends_with(&format!(".{d}"))) {
        15
    } else {
        0
    }
}

async fn search_reddit_complaints(
    http: &reqwest::Client,
    name_clean: &str,
    bot_id: Option<&str>,
) -> Vec<WebEvidence> {
    let mut query = format!(
        "\"{name_clean}\" (discord OR bot) (nuke OR nuker OR raid OR crash OR scam OR malware OR сносер OR краш OR рейд)"
    );
    if let Some(id) = bot_id {
        if !id.is_empty() {
            query = format!("(\"{name_clean}\" OR \"{id}\") discord (nuke OR raid OR crash OR scam OR сносер)");
        }
    }

    let Ok(url) = url::Url::parse_with_params(
        "https://www.reddit.com/search.json",
        &[
            ("q", query.as_str()),
            ("limit", "12"),
            ("sort", "relevance"),
            ("t", "all"),
        ],
    ) else {
        return Vec::new();
    };

    let Ok(resp) = http
        .get(url)
        .header("User-Agent", "vivian-discord-guard/2.0 (+https://vivian.lat)")
        .timeout(Duration::from_secs(6))
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(json) = resp.json::<Value>().await else {
        return Vec::new();
    };

    let name_lower = name_clean.to_lowercase();
    let mut out = Vec::new();
    if let Some(children) = json["data"]["children"].as_array() {
        for child in children {
            let d = &child["data"];
            let title = d["title"].as_str().unwrap_or("").trim().to_string();
            let selftext = d["selftext"].as_str().unwrap_or("").trim();
            let subreddit = d["subreddit"].as_str().unwrap_or("reddit");
            let ups = d["ups"].as_i64().unwrap_or(0);
            let permalink = d["permalink"].as_str().unwrap_or("");
            let combined = format!("{title} {selftext}").to_lowercase();

            if !text_mentions_target(&combined, &name_lower, bot_id) {
                continue;
            }
            let sig = count_threat_signals(&combined);
            if sig <= 0 {
                continue;
            }
            let sub_bonus = if matches!(
                subreddit.to_lowercase().as_str(),
                "discordapp" | "discord_bots" | "discordbots" | "scams" | "cybersecurity"
            ) {
                12
            } else {
                0
            };
            let score_bonus = (ups.clamp(0, 100)) / 10;
            let snippet = selftext.chars().take(240).collect::<String>();
            let full_url = if permalink.starts_with('/') {
                format!("https://www.reddit.com{permalink}")
            } else {
                format!("https://www.reddit.com/r/{subreddit}")
            };

            out.push(WebEvidence {
                domain: format!("reddit.com/r/{subreddit}"),
                title,
                snippet,
                url: full_url,
                weight: sig + sub_bonus + score_bonus + 15,
            });
        }
    }
    out
}

async fn search_github_complaints(
    http: &reqwest::Client,
    name_clean: &str,
    bot_id: Option<&str>,
) -> Vec<WebEvidence> {
    let query = format!("\"{name_clean}\" discord (nuke OR nuker OR raid OR crasher OR scam)");
    let Ok(url) = url::Url::parse_with_params(
        "https://api.github.com/search/repositories",
        &[("q", query.as_str()), ("per_page", "8")],
    ) else {
        return Vec::new();
    };

    let Ok(resp) = http
        .get(url)
        .header("User-Agent", "vivian-discord-guard/2.0")
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(6))
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(json) = resp.json::<Value>().await else {
        return Vec::new();
    };

    let name_lower = name_clean.to_lowercase();
    let mut out = Vec::new();
    if let Some(items) = json["items"].as_array() {
        for item in items {
            let full_name = item["full_name"].as_str().unwrap_or("");
            let desc = item["description"].as_str().unwrap_or("");
            let html_url = item["html_url"].as_str().unwrap_or("");
            let combined = format!("{full_name} {desc}").to_lowercase();
            if !text_mentions_target(&combined, &name_lower, bot_id) {
                continue;
            }
            let sig = count_threat_signals(&combined);
            if sig <= 0 {
                continue;
            }
            out.push(WebEvidence {
                domain: "github.com".to_string(),
                title: full_name.to_string(),
                snippet: desc.chars().take(220).collect(),
                url: html_url.to_string(),
                weight: sig + 12,
            });
        }
    }
    out
}

async fn search_web_duckduckgo(
    http: &reqwest::Client,
    name_clean: &str,
    bot_id: Option<&str>,
) -> Vec<WebEvidence> {
    let query = if let Some(id) = bot_id {
        format!("\"{name_clean}\" OR \"{id}\" discord bot nuke OR raid OR scam OR сносер")
    } else {
        format!("\"{name_clean}\" discord bot nuke OR raid OR scam OR crash OR сносер")
    };

    let Ok(url) = url::Url::parse_with_params(
        "https://html.duckduckgo.com/html/",
        &[("q", query.as_str())],
    ) else {
        return Vec::new();
    };

    let Ok(resp) = http
        .get(url)
        .header(
            "User-Agent",
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/126.0 Safari/537.36",
        )
        .timeout(Duration::from_secs(7))
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(html) = resp.text().await else {
        return Vec::new();
    };

    let name_lower = name_clean.to_lowercase();
    let mut out = Vec::new();
    for chunk in html.split("class=\"result__a\"").skip(1).take(12) {
        let Some(href_start) = chunk.find("href=\"") else {
            continue;
        };
        let rest_href = &chunk[href_start + 6..];
        let Some(href_end) = rest_href.find('"') else {
            continue;
        };
        let raw_href = decode_html_entities(&rest_href[..href_end]);
        let clean_url = if raw_href.contains("uddg=") {
            let candidate = if raw_href.starts_with("//") {
                format!("https:{raw_href}")
            } else if raw_href.starts_with('/') {
                format!("https://duckduckgo.com{raw_href}")
            } else {
                raw_href.clone()
            };
            url::Url::parse(&candidate)
                .ok()
                .and_then(|u| {
                    u.query_pairs()
                        .find(|(k, _)| k == "uddg")
                        .map(|(_, v)| v.into_owned())
                })
                .unwrap_or(raw_href)
        } else {
            raw_href
        };

        let Some(title_gt) = chunk.find('>') else {
            continue;
        };
        let after_gt = &chunk[title_gt + 1..];
        let Some(title_end) = after_gt.find("</a>") else {
            continue;
        };
        let title = strip_html_tags(&after_gt[..title_end]);

        let snippet = if let Some(snip_pos) = after_gt.find("class=\"result__snippet\"") {
            let snip_rest = &after_gt[snip_pos..];
            if let Some(sg) = snip_rest.find('>') {
                let s_body = &snip_rest[sg + 1..];
                let end_pos = s_body.find("</a>").or_else(|| s_body.find("</div>")).unwrap_or(0);
                strip_html_tags(&s_body[..end_pos])
            } else {
                String::new()
            }
        } else {
            String::new()
        };

        let domain = url::Url::parse(&clean_url)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string()))
            .unwrap_or_default();
        if domain.is_empty() {
            continue;
        }

        let combined = format!("{title} {snippet}").to_lowercase();
        if !text_mentions_target(&combined, &name_lower, bot_id) {
            continue;
        }
        let sig = count_threat_signals(&combined);
        if sig <= 0 {
            continue;
        }

        let bonus = trusted_domain_bonus(&domain);
        out.push(WebEvidence {
            domain,
            title,
            snippet,
            url: clean_url,
            weight: sig + bonus,
        });
    }
    out
}

async fn gemini_verify_reports(
    http: &reqwest::Client,
    api_key: &str,
    bot_name: &str,
    evidences: &[WebEvidence],
) -> Option<(bool, i64, String)> {
    let mut lines = Vec::new();
    for (idx, ev) in evidences.iter().take(8).enumerate() {
        lines.push(format!(
            "{}. [{}] {} — {} ({})",
            idx + 1,
            ev.domain,
            ev.title,
            ev.snippet,
            ev.url
        ));
    }
    let prompt = format!(
        "Analyze these real web/Reddit/GitHub search results for Discord bot \"{bot_name}\".\n\
         Decide whether people genuinely report \"{bot_name}\" as a malicious Discord raid bot, server nuker/crasher, token grabber, or scam bot.\n\
         Do NOT flag if reports are about a different unrelated bot or benign help questions.\n\
         Return ONLY strict JSON: {{\"malicious\": true/false, \"confidence\": 0-100, \"reason\": \"short Russian explanation\"}}\n\n\
         Results:\n{}",
        lines.join("\n")
    );

    let url = "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent";
    let body = json!({
        "contents": [{
            "role": "user",
            "parts": [{ "text": prompt }]
        }],
        "generationConfig": {
            "responseMimeType": "application/json",
            "temperature": 0.1
        }
    });

    let resp = http
        .post(url)
        .header("x-goog-api-key", api_key)
        .json(&body)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let payload: Value = resp.json().await.ok()?;
    let raw = payload["candidates"][0]["content"]["parts"][0]["text"]
        .as_str()?
        .trim();
    let parsed: Value = serde_json::from_str(raw).ok()?;
    let malicious = parsed["malicious"].as_bool()?;
    let confidence = parsed["confidence"].as_i64().unwrap_or(50).clamp(0, 100);
    let reason = parsed["reason"]
        .as_str()
        .unwrap_or("Найдены жалобы в сети.")
        .trim()
        .to_string();
    Some((malicious, confidence, reason))
}

pub async fn investigate_bot_threat(
    state: &BotState,
    config: &AppConfig,
    bot_id: Option<&str>,
    raw_name: &str,
    force_refresh: bool,
) -> ThreatAssessment {
    let clean_name = clean_bot_label(raw_name);

    if !force_refresh {
        if let Some(existing) = state.get_threat_intel(bot_id, &clean_name).await {
            if existing.verdict == "trusted" {
                return ThreatAssessment {
                    bot_name: clean_name,
                    bot_id: bot_id.map(|s| s.to_string()),
                    verdict: "trusted".to_string(),
                    is_malicious: false,
                    risk_score: 0,
                    summary: "Бот добавлен в доверенный список администратором.".to_string(),
                    sources: existing.sources,
                };
            }
            if existing.verdict == "malicious" {
                return ThreatAssessment {
                    bot_name: clean_name,
                    bot_id: bot_id.map(|s| s.to_string()).or(existing.bot_id),
                    verdict: "malicious".to_string(),
                    is_malicious: true,
                    risk_score: existing.risk_score,
                    summary: existing.summary,
                    sources: existing.sources,
                };
            }
        }
    }

    if clean_name.chars().count() < 3 && bot_id.is_none() {
        return ThreatAssessment {
            bot_name: clean_name,
            bot_id: bot_id.map(|s| s.to_string()),
            verdict: "clean".to_string(),
            is_malicious: false,
            risk_score: 0,
            summary: "Слишком короткое имя для надёжной веб-проверки.".to_string(),
            sources: Vec::new(),
        };
    }

    let (reddit_ev, github_ev, ddg_ev) = tokio::join!(
        search_reddit_complaints(&state.http_client, &clean_name, bot_id),
        search_github_complaints(&state.http_client, &clean_name, bot_id),
        search_web_duckduckgo(&state.http_client, &clean_name, bot_id),
    );

    let mut evidences = Vec::new();
    let mut seen_urls = HashSet::new();
    for ev in reddit_ev.into_iter().chain(github_ev).chain(ddg_ev) {
        if seen_urls.insert(ev.url.clone()) {
            evidences.push(ev);
        }
    }
    evidences.sort_by(|a, b| b.weight.cmp(&a.weight));

    if evidences.is_empty() {
        return ThreatAssessment {
            bot_name: clean_name,
            bot_id: bot_id.map(|s| s.to_string()),
            verdict: "clean".to_string(),
            is_malicious: false,
            risk_score: 0,
            summary: "Жалоб о сносах, рейдах или скаме на Reddit/GitHub/в поиске не найдено."
                .to_string(),
            sources: Vec::new(),
        };
    }

    let mut distinct_domains = HashSet::new();
    let mut raw_score = 0_i64;
    let mut sources = Vec::new();
    for ev in evidences.iter().take(8) {
        distinct_domains.insert(ev.domain.clone());
        raw_score += ev.weight;
        if sources.len() < 5 {
            sources.push(format!("[{}] {}", ev.domain, ev.url));
        }
    }

    let (is_malicious, risk_score, summary) =
        if let Some(gemini_key) = config.gemini_api_key.as_deref() {
            if let Some((ai_mal, ai_conf, ai_reason)) =
                gemini_verify_reports(&state.http_client, gemini_key, &clean_name, &evidences).await
            {
                let confirmed = ai_mal && ai_conf >= 70;
                (confirmed, ai_conf, ai_reason)
            } else {
                let confirmed = (evidences.len() >= 2 && raw_score >= 65)
                    || (distinct_domains.len() >= 2 && raw_score >= 55);
                let risk = raw_score.clamp(0, 100);
                let msg = format!(
                    "Найдено совпадений с жалобами: {} (источников: {}).",
                    evidences.len(),
                    distinct_domains.len()
                );
                (confirmed, risk, msg)
            }
        } else {
            let confirmed = (evidences.len() >= 2 && raw_score >= 65)
                || (distinct_domains.len() >= 2 && raw_score >= 55);
            let risk = raw_score.clamp(0, 100);
            let msg = format!(
                "Найдено совпадений с жалобами: {} (источников: {}).",
                evidences.len(),
                distinct_domains.len()
            );
            (confirmed, risk, msg)
        };

    let verdict = if is_malicious {
        "malicious".to_string()
    } else if risk_score >= 35 {
        "suspicious".to_string()
    } else {
        "clean".to_string()
    };

    if is_malicious {
        record_global_malicious(state, bot_id, &clean_name, risk_score, &summary, &sources).await;
    }

    ThreatAssessment {
        bot_name: clean_name,
        bot_id: bot_id.map(|s| s.to_string()),
        verdict,
        is_malicious,
        risk_score,
        summary,
        sources,
    }
}

pub async fn record_global_malicious(
    state: &BotState,
    bot_id: Option<&str>,
    bot_name: &str,
    risk_score: i64,
    summary: &str,
    sources: &[String],
) {
    let now_str = Utc::now().to_rfc3339();
    let clean_name = clean_bot_label(bot_name);

    if let Some(id) = bot_id {
        if !id.is_empty() {
            state
                .upsert_threat_intel(&ThreatRecord {
                    entity_key: format!("id:{id}"),
                    bot_id: Some(id.to_string()),
                    bot_name: clean_name.clone(),
                    verdict: "malicious".to_string(),
                    risk_score,
                    summary: summary.to_string(),
                    sources: sources.to_vec(),
                    updated_at: now_str.clone(),
                })
                .await;
        }
    }

    let lower = clean_name.to_lowercase();
    if lower.chars().count() >= 3 {
        state
            .upsert_threat_intel(&ThreatRecord {
                entity_key: format!("name:{lower}"),
                bot_id: bot_id.map(|s| s.to_string()),
                bot_name: clean_name,
                verdict: "malicious".to_string(),
                risk_score,
                summary: summary.to_string(),
                sources: sources.to_vec(),
                updated_at: now_str,
            })
            .await;
    }
}

pub async fn ban_threat_everywhere(
    ctx: &serenity::Context,
    state: &BotState,
    target_id: UserId,
    bot_name: &str,
    summary: &str,
    sources: &[String],
) -> usize {
    let guild_ids: Vec<GuildId> = ctx.cache.guilds();
    let mut banned_count = 0_usize;
    let reason = format!("Vivian Anti-Nuke Global Ban: {summary}");
    let safe_reason: String = reason.chars().take(480).collect();

    for gid in guild_ids {
        let gid_str = gid.to_string();
        let settings = state.get_or_init_guild_settings(&gid_str).await;
        if !settings.nukeguard_enabled {
            continue;
        }

        if gid.ban_with_reason(&ctx.http, target_id, 7, &safe_reason).await.is_ok() {
            banned_count += 1;
            state
                .push_audit_log(
                    &gid_str,
                    "nukeguard_global_ban",
                    "Vivian Guard",
                    &format!("{bot_name} ({target_id})"),
                    &safe_reason,
                )
                .await;

            if let Some(ch_id) = settings
                .log_channel_id
                .as_deref()
                .and_then(|s| s.parse::<u64>().ok())
            {
                let mut desc = format!(
                    "Обнаружен опасный рейд/снос-бот **{bot_name}** (`{target_id}`).\n\
                     Выполнен автоматический бан.\n\n**Причина:** {summary}"
                );
                if !sources.is_empty() {
                    desc.push_str(&format!("\n\n**Источники:**\n{}", sources.join("\n")));
                }
                let embed = CreateEmbed::new()
                    .title("Anti-Nuke · Автоматический глобальный бан")
                    .description(desc)
                    .color(EMBED_DANGER);
                let _ = serenity::ChannelId::new(ch_id)
                    .send_message(&ctx.http, CreateMessage::new().embed(embed))
                    .await;
            }
        }
    }
    banned_count
}

use crate::models::{LoopMode, MusicState, MusicTrack};
use crate::store::BotState;
use anyhow::{anyhow, Result};
use poise::serenity_prelude::{self as serenity, ChannelId, GuildId};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde::Deserialize;
use serde_json::Value;
use songbird::events::{Event, EventContext, EventHandler as VoiceEventHandler, TrackEvent};
use songbird::input::{ChildContainer, HttpRequest, Input, RawAdapter};
use songbird::Songbird;
use std::collections::HashMap;
use std::process::{Command as StdCommand, Stdio};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use symphonia::core::io::ReadOnlySource;
use tokio::process::Command;
use tokio::sync::RwLock;

const YTDLP_COOKIES_TIMEOUT_SECS: u64 = 14;
const YTDLP_COOKIELESS_TIMEOUT_SECS: u64 = 10;
const YTDLP_SOUNDCLOUD_TIMEOUT_SECS: u64 = 12;
const STREAM_CACHE_TTL_SECS: u64 = 900;

#[derive(Clone, Copy)]
enum YtdlpMode {
    YoutubeCookiesWeb,
    YoutubeCookieless,
    Other,
}

#[derive(Clone)]
struct CachedStream {
    url: String,
    headers: Vec<(String, String)>,
    content_length: Option<u64>,
    protocol: Option<String>,
    cached_at: Instant,
}

#[derive(Clone)]
struct YtdlpRuntime {
    ytdlp_bin: String,
    cookies_path: Option<String>,
    proxy: Option<String>,
}

static YTDLP_RUNTIME: OnceLock<YtdlpRuntime> = OnceLock::new();
static STREAM_CACHE: OnceLock<RwLock<HashMap<String, CachedStream>>> = OnceLock::new();

fn stream_cache() -> &'static RwLock<HashMap<String, CachedStream>> {
    STREAM_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn decode_base64_str(input: &str) -> Option<Vec<u8>> {
    let mut cleaned = Vec::with_capacity(input.len());
    for &b in input.as_bytes() {
        if !b.is_ascii_whitespace() {
            cleaned.push(b);
        }
    }
    if cleaned.is_empty() || cleaned.len() % 4 != 0 {
        return None;
    }

    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' | b'-' => Some(62),
            b'/' | b'_' => Some(63),
            _ => None,
        }
    }

    let mut out = Vec::with_capacity((cleaned.len() / 4) * 3);
    for chunk in cleaned.chunks_exact(4) {
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        out.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            let c = val(chunk[2])?;
            out.push((b << 4) | (c >> 2));
            if chunk[3] != b'=' {
                let d = val(chunk[3])?;
                out.push((c << 6) | d);
            }
        }
    }
    Some(out)
}

pub fn init_ytdlp_runtime(ytdlp_bin: &str) {
    let _ = YTDLP_RUNTIME.get_or_init(|| {
        let mut cookies_path = std::env::var("YTDLP_COOKIES_FILE")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty() && std::path::Path::new(v).exists());

        if cookies_path.is_none() {
            let target_path = "/tmp/yt-cookies.txt";
            if let Ok(b64) = std::env::var("YTDLP_COOKIES_B64") {
                let trimmed = b64.trim();
                if !trimmed.is_empty() {
                    if let Some(decoded) = decode_base64_str(trimmed) {
                        if std::fs::write(target_path, decoded).is_ok() {
                            cookies_path = Some(target_path.to_string());
                        }
                    } else {
                        tracing::warn!("YTDLP_COOKIES_B64 is not valid base64");
                    }
                }
            } else if let Ok(raw) = std::env::var("YTDLP_COOKIES") {
                let trimmed = raw.trim();
                if !trimmed.is_empty() {
                    let normalized = trimmed.replace("\\n", "\n");
                    if std::fs::write(target_path, normalized.as_bytes()).is_ok() {
                        cookies_path = Some(target_path.to_string());
                    }
                }
            }
        }

        let proxy = std::env::var("YTDLP_PROXY")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());

        if cookies_path.is_some() {
            tracing::info!("yt-dlp cookies configured");
        }
        if proxy.is_some() {
            tracing::info!("yt-dlp proxy configured");
        }

        YtdlpRuntime {
            ytdlp_bin: ytdlp_bin.to_string(),
            cookies_path,
            proxy,
        }
    });
}

fn ytdlp_runtime() -> &'static YtdlpRuntime {
    YTDLP_RUNTIME.get_or_init(|| YtdlpRuntime {
        ytdlp_bin: "yt-dlp".to_string(),
        cookies_path: None,
        proxy: None,
    })
}

fn ytdlp_args_for_mode(mode: YtdlpMode) -> Vec<String> {
    let rt = ytdlp_runtime();
    let mut args = vec![
        "-4".to_string(),
        "--no-playlist".to_string(),
        "--no-warnings".to_string(),
        "--no-check-formats".to_string(),
        "--socket-timeout".to_string(),
        "6".to_string(),
        "--retries".to_string(),
        "1".to_string(),
        "--extractor-retries".to_string(),
        "1".to_string(),
        "-S".to_string(),
        "proto,abr".to_string(),
    ];

    match mode {
        YtdlpMode::YoutubeCookiesWeb => {
            args.push("--js-runtimes".to_string());
            args.push("deno".to_string());
            if let Some(cookies) = &rt.cookies_path {
                args.push("--cookies".to_string());
                args.push(cookies.clone());
            }
            args.push("--extractor-args".to_string());
            args.push("youtube:player_client=web".to_string());
        }
        YtdlpMode::YoutubeCookieless => {
            args.push("--js-runtimes".to_string());
            args.push("deno".to_string());
            args.push("--extractor-args".to_string());
            args.push("youtube:player_client=android_vr,tv".to_string());
        }
        YtdlpMode::Other => {}
    }

    if let Some(proxy) = &rt.proxy {
        args.push("--proxy".to_string());
        args.push(proxy.clone());
    }

    args
}

pub fn spawn_ytdlp_warmup(ytdlp_bin: String) {
    tokio::spawn(async move {
        let mode = if ytdlp_runtime().cookies_path.is_some() {
            YtdlpMode::YoutubeCookiesWeb
        } else {
            YtdlpMode::YoutubeCookieless
        };
        let mut args = ytdlp_args_for_mode(mode);
        args.extend([
            "--simulate".to_string(),
            "--quiet".to_string(),
            "-f".to_string(),
            "ba[protocol!*=m3u8]/ba".to_string(),
            "ytsearch1:lofi".to_string(),
        ]);
        let started = Instant::now();
        let mut cmd = Command::new(&ytdlp_bin);
        cmd.args(&args).kill_on_drop(true);
        match tokio::time::timeout(Duration::from_secs(30), cmd.output()).await {
            Ok(Ok(out)) if out.status.success() => {
                tracing::info!(
                    "yt-dlp and Deno cache warmed up in {:.2}s",
                    started.elapsed().as_secs_f32()
                );
            }
            Ok(Ok(out)) => {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                tracing::warn!(
                    "yt-dlp warm-up failed in {:.2}s: {stderr}",
                    started.elapsed().as_secs_f32()
                );
            }
            Ok(Err(err)) => {
                tracing::warn!("yt-dlp warm-up failed to launch: {err}");
            }
            Err(_) => {
                tracing::warn!("yt-dlp warm-up timed out after 30s");
            }
        }
    });
}

#[derive(Deserialize)]
struct SpotifyOEmbed {
    title: Option<String>,
    author_name: Option<String>,
}

struct ParsedMetadata {
    title: String,
    artist: String,
    source_url: String,
    source_platform: String,
    duration_seconds: u64,
    stream_url: Option<String>,
    stream_headers: Vec<(String, String)>,
    content_length: Option<u64>,
    protocol: Option<String>,
}

pub fn detect_platform(query_or_url: &str) -> &'static str {
    let lower = query_or_url.to_lowercase();
    if lower.contains("open.spotify.com") || lower.starts_with("spotify:") {
        "Spotify"
    } else if lower.contains("music.yandex") {
        "Yandex Music"
    } else if lower.contains("soundcloud.com") {
        "SoundCloud"
    } else if lower.contains("youtube.com") || lower.contains("youtu.be") {
        "YouTube"
    } else if lower.starts_with("http://") || lower.starts_with("https://") {
        "Direct Stream"
    } else {
        "YouTube Search"
    }
}

fn is_hls_stream(protocol: Option<&str>, url: &str) -> bool {
    if let Some(proto) = protocol {
        if proto.to_ascii_lowercase().contains("m3u8") {
            return true;
        }
    }
    url.to_ascii_lowercase().contains(".m3u8")
}

fn is_hls_entry(entry: &Value) -> bool {
    let proto = entry.get("protocol").and_then(|v| v.as_str());
    let url = extract_stream_url(entry).unwrap_or_default();
    is_hls_stream(proto, &url)
}

fn normalize_spotify_url(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix("spotify:track:") {
        return format!("https://open.spotify.com/track/{rest}");
    }
    raw.to_string()
}

async fn resolve_external_title(
    client: &reqwest::Client,
    url: &str,
    platform: &str,
) -> Option<String> {
    if platform == "Spotify" {
        let normalized = normalize_spotify_url(url);
        let endpoint = url::Url::parse_with_params(
            "https://open.spotify.com/oembed",
            &[("url", normalized.as_str())],
        )
        .ok()?;
        let resp = client.get(endpoint.as_str()).send().await.ok()?;
        if resp.status().is_success() {
            let data = resp.json::<SpotifyOEmbed>().await.ok()?;
            let title = data.title?;
            if let Some(author) = data.author_name {
                return Some(format!("{author} - {title}"));
            }
            return Some(title);
        }
    }

    if platform == "Yandex Music" {
        let resp = client
            .get(url)
            .header("User-Agent", "Mozilla/5.0")
            .send()
            .await
            .ok()?;
        if resp.status().is_success() {
            let html = resp.text().await.ok()?;
            if let Some(start) = html.find("<title>") {
                if let Some(end) = html[start + 7..].find("</title>") {
                    let raw_title = html[start + 7..start + 7 + end]
                        .replace("— Яндекс Музыка", "")
                        .replace("Яндекс Музыка", "")
                        .trim()
                        .to_string();
                    if !raw_title.is_empty() {
                        return Some(raw_title);
                    }
                }
            }
        }
    }

    None
}

fn extract_ytdlp_entry(root: &Value) -> Option<&Value> {
    if let Some(entries) = root.get("entries").and_then(|v| v.as_array()) {
        if let Some(progressive) = entries
            .iter()
            .find(|e| e.is_object() && extract_stream_url(e).is_some() && !is_hls_entry(e))
        {
            return Some(progressive);
        }
        if let Some(with_stream) = entries
            .iter()
            .find(|e| e.is_object() && extract_stream_url(e).is_some())
        {
            return Some(with_stream);
        }
        if let Some(first) = entries.iter().find(|e| e.is_object()) {
            return Some(first);
        }
    }
    if root.is_object() {
        Some(root)
    } else {
        None
    }
}

fn extract_stream_headers(entry: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let header_obj = entry
        .get("http_headers")
        .or_else(|| {
            entry
                .get("requested_downloads")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.first())
                .and_then(|d| d.get("http_headers"))
        })
        .and_then(|v| v.as_object());

    if let Some(map) = header_obj {
        for (k, v) in map {
            if let Some(val_str) = v.as_str() {
                out.push((k.clone(), val_str.to_string()));
            }
        }
    }
    out
}

fn extract_stream_url(entry: &Value) -> Option<String> {
    let candidate = entry
        .get("url")
        .and_then(|v| v.as_str())
        .or_else(|| {
            entry
                .get("requested_downloads")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.first())
                .and_then(|d| d.get("url"))
                .and_then(|v| v.as_str())
        })
        .or_else(|| {
            entry
                .get("requested_formats")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.first())
                .and_then(|d| d.get("url"))
                .and_then(|v| v.as_str())
        })?;
    if candidate.starts_with("http://") || candidate.starts_with("https://") {
        Some(candidate.to_string())
    } else {
        None
    }
}

async fn query_ytdlp_with_mode(
    ytdlp_bin: &str,
    target: &str,
    fallback_platform: &str,
    mode: YtdlpMode,
    timeout_secs: u64,
) -> std::result::Result<ParsedMetadata, String> {
    let mut args = ytdlp_args_for_mode(mode);
    args.extend([
        "--dump-single-json".to_string(),
        "--quiet".to_string(),
        "-f".to_string(),
        "ba[protocol!*=m3u8][acodec^=opus]/ba[protocol!*=m3u8]/ba/bestaudio/best".to_string(),
        target.to_string(),
    ]);

    let started = Instant::now();
    let mut cmd = Command::new(ytdlp_bin);
    cmd.args(&args).kill_on_drop(true);
    let fut = cmd.output();
    let output = tokio::time::timeout(Duration::from_secs(timeout_secs), fut)
        .await
        .map_err(|_| {
            tracing::warn!(
                "yt-dlp timed out after {timeout_secs}s for {target}"
            );
            format!("yt-dlp timed out after {timeout_secs}s")
        })?
        .map_err(|e| format!("failed to start yt-dlp: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        tracing::warn!(
            "yt-dlp lookup failed in {:.2}s for {target}: {stderr}",
            started.elapsed().as_secs_f32()
        );
        return Err(if stderr.is_empty() {
            "yt-dlp exited with an error".to_string()
        } else {
            stderr
        });
    }

    let root: Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("invalid yt-dlp json output: {e}"))?;
    let entry =
        extract_ytdlp_entry(&root).ok_or_else(|| "no matching tracks found".to_string())?;
    let source_url = entry
        .get("webpage_url")
        .or_else(|| entry.get("original_url"))
        .or_else(|| entry.get("url"))
        .and_then(|v| v.as_str())
        .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
        .ok_or_else(|| "track URL missing from yt-dlp result".to_string())?
        .to_string();
    let title = entry
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or(target)
        .to_string();
    let artist = entry
        .get("artist")
        .or_else(|| entry.get("uploader"))
        .or_else(|| entry.get("channel"))
        .and_then(|v| v.as_str())
        .unwrap_or(fallback_platform)
        .to_string();
    let source_platform = entry
        .get("extractor_key")
        .and_then(|v| v.as_str())
        .unwrap_or(fallback_platform)
        .to_string();
    let duration_seconds = entry
        .get("duration")
        .and_then(|v| v.as_f64())
        .unwrap_or(180.0)
        .max(0.0) as u64;
    let stream_url = extract_stream_url(entry);
    let stream_headers = extract_stream_headers(entry);
    let content_length = entry
        .get("filesize")
        .or_else(|| entry.get("filesize_approx"))
        .and_then(|v| v.as_u64());
    let protocol = entry
        .get("protocol")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    tracing::info!(
        "Resolved '{}' via {} in {:.2}s (protocol={:?}, direct_stream={})",
        title,
        source_platform,
        started.elapsed().as_secs_f32(),
        protocol,
        stream_url.is_some()
    );

    Ok(ParsedMetadata {
        title,
        artist,
        source_url,
        source_platform,
        duration_seconds,
        stream_url,
        stream_headers,
        content_length,
        protocol,
    })
}

async fn query_youtube_target(
    ytdlp_bin: &str,
    target: &str,
) -> std::result::Result<ParsedMetadata, String> {
    if ytdlp_runtime().cookies_path.is_some() {
        match query_ytdlp_with_mode(
            ytdlp_bin,
            target,
            "YouTube",
            YtdlpMode::YoutubeCookiesWeb,
            YTDLP_COOKIES_TIMEOUT_SECS,
        )
        .await
        {
            Ok(meta) => return Ok(meta),
            Err(cookie_err) => {
                tracing::warn!(
                    "YouTube cookies lookup failed for {target}, trying cookieless mobile fallback: {cookie_err}"
                );
                if let Ok(meta) = query_ytdlp_with_mode(
                    ytdlp_bin,
                    target,
                    "YouTube",
                    YtdlpMode::YoutubeCookieless,
                    YTDLP_COOKIELESS_TIMEOUT_SECS,
                )
                .await
                {
                    return Ok(meta);
                }
                return Err(cookie_err);
            }
        }
    }

    query_ytdlp_with_mode(
        ytdlp_bin,
        target,
        "YouTube",
        YtdlpMode::YoutubeCookieless,
        YTDLP_COOKIELESS_TIMEOUT_SECS,
    )
    .await
}

async fn query_ytdlp_smart(
    ytdlp_bin: &str,
    target: &str,
    fallback_platform: &str,
) -> std::result::Result<ParsedMetadata, String> {
    let lower = target.to_ascii_lowercase();
    let is_youtube = lower.starts_with("ytsearch")
        || lower.contains("youtube.com")
        || lower.contains("youtu.be")
        || fallback_platform == "YouTube";
    if is_youtube {
        query_youtube_target(ytdlp_bin, target).await
    } else {
        query_ytdlp_with_mode(
            ytdlp_bin,
            target,
            fallback_platform,
            YtdlpMode::Other,
            YTDLP_SOUNDCLOUD_TIMEOUT_SECS,
        )
        .await
    }
}

async fn cache_stream_and_build_track(
    meta: ParsedMetadata,
    title_override: Option<String>,
    platform_override: Option<String>,
    requested_by: &str,
) -> MusicTrack {
    let track_id = uuid::Uuid::new_v4().to_string();
    if let Some(stream_url) = meta.stream_url {
        let mut cache = stream_cache().write().await;
        if cache.len() > 256 {
            cache.retain(|_, v| v.cached_at.elapsed().as_secs() < STREAM_CACHE_TTL_SECS);
        }
        cache.insert(
            track_id.clone(),
            CachedStream {
                url: stream_url,
                headers: meta.stream_headers,
                content_length: meta.content_length,
                protocol: meta.protocol,
                cached_at: Instant::now(),
            },
        );
    }

    MusicTrack {
        id: track_id,
        title: title_override.unwrap_or(meta.title),
        artist: meta.artist,
        source_url: meta.source_url,
        source_platform: platform_override.unwrap_or(meta.source_platform),
        duration_seconds: meta.duration_seconds,
        requested_by: requested_by.to_string(),
    }
}

fn is_youtube_bot_check(err: &str) -> bool {
    let lower = err.to_lowercase();
    lower.contains("confirm you")
        || lower.contains("not a bot")
        || lower.contains("sign in")
        || lower.contains("cookies")
}

async fn search_youtube_with_soundcloud_fallback(
    ytdlp_bin: &str,
    search_term: &str,
    requested_by: &str,
    platform_label: Option<&str>,
) -> Result<MusicTrack> {
    let yt_query = format!("ytsearch1:{search_term}");
    match query_youtube_target(ytdlp_bin, &yt_query).await {
        Ok(meta) => {
            Ok(cache_stream_and_build_track(
                meta,
                None,
                platform_label.map(|p| p.to_string()),
                requested_by,
            )
            .await)
        }
        Err(yt_err) => {
            let sc_query = format!("scsearch5:{search_term}");
            if let Ok(sc_meta) = query_ytdlp_with_mode(
                ytdlp_bin,
                &sc_query,
                "SoundCloud",
                YtdlpMode::Other,
                YTDLP_SOUNDCLOUD_TIMEOUT_SECS,
            )
            .await
            {
                let label = if is_youtube_bot_check(&yt_err) {
                    "SoundCloud (YouTube fallback)"
                } else {
                    "SoundCloud"
                };
                return Ok(cache_stream_and_build_track(
                    sc_meta,
                    None,
                    Some(label.to_string()),
                    requested_by,
                )
                .await);
            }

            if is_youtube_bot_check(&yt_err) {
                return Err(anyhow!(
                    "YouTube заблокировал IP сервера (нужны cookies: добавьте YTDLP_COOKIES_B64 в секреты Fly.io), и запасной поиск не дал результатов."
                ));
            }
            Err(anyhow!("Не удалось найти трек: {yt_err}"))
        }
    }
}

pub async fn resolve_track_metadata(
    client: &reqwest::Client,
    ytdlp_bin: &str,
    query: &str,
    requested_by: &str,
) -> Result<MusicTrack> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("Введите название трека или ссылку."));
    }
    let platform = detect_platform(trimmed);

    if platform == "Spotify" || platform == "Yandex Music" {
        if let Some(resolved_title) = resolve_external_title(client, trimmed, platform).await {
            return search_youtube_with_soundcloud_fallback(
                ytdlp_bin,
                &resolved_title,
                requested_by,
                Some(platform),
            )
            .await;
        }
        return Err(anyhow!(
            "Не удалось прочитать название трека из ссылки {platform}. Попробуйте отправить название песни текстом."
        ));
    }

    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return match query_ytdlp_smart(ytdlp_bin, trimmed, platform).await {
            Ok(meta) => {
                Ok(
                    cache_stream_and_build_track(meta, None, None, requested_by).await,
                )
            }
            Err(err) => {
                if is_youtube_bot_check(&err) {
                    Err(anyhow!(
                        "YouTube требует cookies на этом сервере (Sign in to confirm you're not a bot). Добавьте YTDLP_COOKIES_B64 в секреты Fly.io или отправьте название трека текстом."
                    ))
                } else {
                    Err(anyhow!("Не удалось загрузить трек по ссылке: {err}"))
                }
            }
        };
    }

    search_youtube_with_soundcloud_fallback(ytdlp_bin, trimmed, requested_by, None).await
}

struct TrackEndNotifier {
    guild_id: String,
    state: BotState,
    manager: Arc<Songbird>,
    discord_guild_id: GuildId,
}

#[serenity::async_trait]
impl VoiceEventHandler for TrackEndNotifier {
    async fn act(&self, _ctx: &EventContext<'_>) -> Option<Event> {
        self.state.track_handles.write().await.remove(&self.guild_id);

        let (next_track, should_leave) = {
            let mut music_map = self.state.music.write().await;
            let entry = music_map
                .entry(self.guild_id.clone())
                .or_insert_with(|| MusicState::empty(&self.guild_id));

            let next = match entry.loop_mode {
                LoopMode::Track => entry.current.clone(),
                LoopMode::Queue => {
                    if let Some(prev) = entry.current.take() {
                        entry.queue.push(prev);
                    }
                    if !entry.queue.is_empty() {
                        let head = entry.queue.remove(0);
                        entry.current = Some(head.clone());
                        Some(head)
                    } else {
                        entry.is_playing = false;
                        entry.is_paused = false;
                        None
                    }
                }
                LoopMode::Off => {
                    if !entry.queue.is_empty() {
                        let head = entry.queue.remove(0);
                        entry.current = Some(head.clone());
                        Some(head)
                    } else {
                        entry.current = None;
                        entry.is_playing = false;
                        entry.is_paused = false;
                        None
                    }
                }
            };
            let leave = next.is_none() && !entry.stay_247;
            if leave {
                entry.voice_channel_name = None;
            }
            (next, leave)
        };

        if let Some(track) = next_track {
            if let Err(err) = start_playback_with_manager(
                &self.manager,
                &self.state,
                self.discord_guild_id,
                &track,
            )
            .await
            {
                tracing::error!("Failed to advance queue track: {err}");
            }
        } else if should_leave {
            let _ = self.manager.remove(self.discord_guild_id).await;
        }
        None
    }
}

struct TrackErrorNotifier {
    guild_id: String,
}

#[serenity::async_trait]
impl VoiceEventHandler for TrackErrorNotifier {
    async fn act(&self, ctx: &EventContext<'_>) -> Option<Event> {
        if let EventContext::Track(list) = ctx {
            for (state, handle) in *list {
                tracing::error!(
                    "Songbird track error in guild {} (uuid={}): {:?}",
                    self.guild_id,
                    handle.uuid(),
                    state.playing
                );
            }
        }
        None
    }
}

async fn join_with_retry(
    manager: &Arc<Songbird>,
    guild_id: GuildId,
    channel_id: ChannelId,
) -> Result<Arc<tokio::sync::Mutex<songbird::Call>>> {
    match manager.join(guild_id, channel_id).await {
        Ok(lock) => Ok(lock),
        Err(first_err) => {
            tracing::warn!("First voice join attempt failed ({first_err}), retrying once...");
            tokio::time::sleep(Duration::from_millis(350)).await;
            manager
                .join(guild_id, channel_id)
                .await
                .map_err(|err| anyhow!("failed to join voice channel: {err}"))
        }
    }
}

pub async fn ensure_voice_connection(
    ctx: &serenity::Context,
    state: &BotState,
    guild_id: GuildId,
    channel_id: ChannelId,
) -> Result<()> {
    let manager = songbird::get(ctx)
        .await
        .ok_or_else(|| anyhow!("Songbird voice client is not initialized"))?;

    if let Some(existing_lock) = manager.get(guild_id) {
        let current_ch = existing_lock.lock().await.current_channel();
        if current_ch.map(|c| c.0.get()) != Some(channel_id.get()) {
            join_with_retry(&manager, guild_id, channel_id).await?;
        }
    } else {
        let handler_lock = join_with_retry(&manager, guild_id, channel_id).await?;
        let mut handler = handler_lock.lock().await;
        handler.add_global_event(
            Event::Track(TrackEvent::End),
            TrackEndNotifier {
                guild_id: guild_id.to_string(),
                state: state.clone(),
                manager: manager.clone(),
                discord_guild_id: guild_id,
            },
        );
        handler.add_global_event(
            Event::Track(TrackEvent::Error),
            TrackErrorNotifier {
                guild_id: guild_id.to_string(),
            },
        );
    }
    Ok(())
}

fn spawn_ffmpeg_input(url: &str, headers: &[(String, String)]) -> Result<Input> {
    let mut cmd = StdCommand::new("ffmpeg");
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-reconnect",
        "1",
        "-reconnect_streamed",
        "1",
        "-reconnect_delay_max",
        "5",
    ]);

    if !headers.is_empty() {
        let mut header_lines = String::new();
        for (k, v) in headers {
            let clean_k = k.replace(['\r', '\n'], "");
            let clean_v = v.replace(['\r', '\n'], "");
            if !clean_k.is_empty() && !clean_v.is_empty() {
                header_lines.push_str(&format!("{clean_k}: {clean_v}\r\n"));
            }
        }
        if !header_lines.is_empty() {
            cmd.arg("-headers").arg(header_lines);
        }
    }

    cmd.arg("-i")
        .arg(url)
        .args([
            "-vn",
            "-f",
            "f32le",
            "-acodec",
            "pcm_f32le",
            "-ac",
            "2",
            "-ar",
            "48000",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());

    let child = cmd
        .spawn()
        .map_err(|e| anyhow!("failed to launch ffmpeg for audio stream: {e}"))?;
    let source = ReadOnlySource::new(ChildContainer::from(child));
    Ok(RawAdapter::new(source, 48000, 2).into())
}

fn build_audio_input(
    client: &reqwest::Client,
    url: &str,
    headers_list: &[(String, String)],
    content_length: Option<u64>,
    protocol: Option<&str>,
) -> Result<Input> {
    if is_hls_stream(protocol, url) {
        tracing::info!("Streaming HLS track via ffmpeg pipe (protocol={:?})", protocol);
        return spawn_ffmpeg_input(url, headers_list);
    }

    let mut headers = HeaderMap::new();
    for (k, v) in headers_list {
        if let (Ok(name), Ok(val)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(v),
        ) {
            headers.insert(name, val);
        }
    }
    let mut req = HttpRequest::new_with_headers(client.clone(), url.to_string(), headers);
    req.content_length = content_length;
    Ok(req.into())
}

pub async fn start_playback_with_manager(
    manager: &Arc<Songbird>,
    state: &BotState,
    guild_id: GuildId,
    track: &MusicTrack,
) -> Result<()> {
    let handler_lock = manager
        .get(guild_id)
        .ok_or_else(|| anyhow!("Bot is not connected to a voice channel"))?;

    let volume_scalar = {
        let music_map = state.music.read().await;
        music_map
            .get(&guild_id.to_string())
            .map(|m| f32::from(m.volume) / 100.0)
            .unwrap_or(0.85)
    };

    let cached_stream = {
        let cache = stream_cache().read().await;
        cache.get(&track.id).and_then(|item| {
            if item.cached_at.elapsed().as_secs() < STREAM_CACHE_TTL_SECS {
                Some(item.clone())
            } else {
                None
            }
        })
    };

    let input = if let Some(cached) = cached_stream {
        build_audio_input(
            &state.http_client,
            &cached.url,
            &cached.headers,
            cached.content_length,
            cached.protocol.as_deref(),
        )?
    } else {
        let ytdlp_bin = &ytdlp_runtime().ytdlp_bin;
        match query_ytdlp_smart(ytdlp_bin, &track.source_url, &track.source_platform).await {
            Ok(meta) => {
                let stream_url = meta
                    .stream_url
                    .ok_or_else(|| anyhow!("No stream URL resolved for {}", track.title))?;
                build_audio_input(
                    &state.http_client,
                    &stream_url,
                    &meta.stream_headers,
                    meta.content_length,
                    meta.protocol.as_deref(),
                )?
            }
            Err(err) => {
                if track.source_url.starts_with("http://")
                    || track.source_url.starts_with("https://")
                {
                    tracing::warn!(
                        "yt-dlp refresh failed for '{}', falling back to direct ffmpeg: {err}",
                        track.title
                    );
                    spawn_ffmpeg_input(&track.source_url, &[])?
                } else {
                    return Err(anyhow!("Failed to resolve stream for '{}': {err}", track.title));
                }
            }
        }
    };

    let mut handler = handler_lock.lock().await;
    let handle = handler.play_only_input(input);
    let _ = handle.set_volume(volume_scalar);
    state
        .track_handles
        .write()
        .await
        .insert(guild_id.to_string(), handle);

    Ok(())
}

pub async fn start_playback(
    ctx: &serenity::Context,
    state: &BotState,
    guild_id: GuildId,
    track: &MusicTrack,
) -> Result<()> {
    let manager = songbird::get(ctx)
        .await
        .ok_or_else(|| anyhow!("Songbird voice client is not initialized"))?;
    start_playback_with_manager(&manager, state, guild_id, track).await
}

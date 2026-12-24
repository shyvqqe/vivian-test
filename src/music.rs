use crate::models::{LoopMode, MusicState, MusicTrack};
use crate::store::BotState;
use anyhow::{anyhow, Result};
use poise::serenity_prelude::{self as serenity, ChannelId, GuildId};
use serde::Deserialize;
use serde_json::Value;
use songbird::events::{Event, EventContext, EventHandler as VoiceEventHandler, TrackEvent};
use songbird::input::{Compose, YoutubeDl};
use songbird::Songbird;
use std::sync::Arc;
use tokio::process::Command;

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

fn normalize_spotify_url(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix("spotify:track:") {
        return format!("https://open.spotify.com/track/{rest}");
    }
    raw.to_string()
}

fn is_blocked_internal_host(host: &str) -> bool {
    let h = host.trim().trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase();
    if h.is_empty() || h == "localhost" || h.ends_with(".localhost") || h.ends_with(".local") {
        return true;
    }
    if let Ok(ip) = h.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                let o = v4.octets();
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_broadcast()
                    || (o[0] == 100 && (64..=127).contains(&o[1]))
            }
            std::net::IpAddr::V6(v6) => {
                let segs = v6.segments();
                v6.is_loopback()
                    || v6.is_unspecified()
                    || (segs[0] & 0xfe00) == 0xfc00
                    || (segs[0] & 0xffc0) == 0xfe80
            }
        };
    }
    false
}

fn validate_safe_external_http_url(raw: &str) -> Option<url::Url> {
    let parsed = url::Url::parse(raw).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    let host = parsed.host_str()?;
    if is_blocked_internal_host(host) {
        return None;
    }
    Some(parsed)
}

fn validate_yandex_music_url(raw: &str) -> Option<url::Url> {
    let parsed = validate_safe_external_http_url(raw)?;
    if parsed.scheme() != "https" {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    if matches!(
        host.as_str(),
        "music.yandex.ru" | "music.yandex.com" | "music.yandex.by" | "music.yandex.kz"
    ) {
        Some(parsed)
    } else {
        None
    }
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
        let resp = client.get(endpoint).send().await.ok()?;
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
        let safe_yandex_url = validate_yandex_music_url(url)?;
        let resp = client
            .get(safe_yandex_url)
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

async fn query_ytdlp(ytdlp_bin: &str, target: &str, fallback_platform: &str) -> Option<ParsedMetadata> {
    if target.starts_with('-') {
        return None;
    }
    let output = Command::new(ytdlp_bin)
        .args([
            "--dump-single-json",
            "--no-playlist",
            "--no-warnings",
            "--quiet",
            "--",
            target,
        ])
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        tracing::warn!("yt-dlp metadata lookup failed for {target}: {stderr}");
        return None;
    }

    let root: Value = serde_json::from_slice(&output.stdout).ok()?;
    let entry = extract_ytdlp_entry(&root)?;
    let source_url = entry
        .get("webpage_url")
        .or_else(|| entry.get("url"))
        .and_then(|v| v.as_str())
        .filter(|u| u.starts_with("http://") || u.starts_with("https://"))?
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

    Some(ParsedMetadata {
        title,
        artist,
        source_url,
        source_platform,
        duration_seconds,
    })
}

async fn search_via_songbird(
    client: &reqwest::Client,
    query: &str,
    platform_label: &str,
) -> Option<ParsedMetadata> {
    let mut ytdl = YoutubeDl::new_search(client.clone(), query.to_string());
    let mut results = ytdl.search(Some(1)).await.ok()?;
    let meta = results.next()?;
    let source_url = meta
        .source_url
        .filter(|u| u.starts_with("http://") || u.starts_with("https://"))?;
    let title = meta
        .title
        .or(meta.track)
        .unwrap_or_else(|| query.to_string());
    let artist = meta
        .artist
        .or(meta.channel)
        .unwrap_or_else(|| platform_label.to_string());
    let duration_seconds = meta.duration.map(|d| d.as_secs()).unwrap_or(180);

    Some(ParsedMetadata {
        title,
        artist,
        source_url,
        source_platform: platform_label.to_string(),
        duration_seconds,
    })
}

pub async fn resolve_track_metadata(
    client: &reqwest::Client,
    ytdlp_bin: &str,
    query: &str,
    requested_by: &str,
) -> Result<MusicTrack> {
    let trimmed = query.trim();
    let platform = detect_platform(trimmed);

    if platform == "Spotify" || platform == "Yandex Music" {
        if let Some(resolved_title) = resolve_external_title(client, trimmed, platform).await {
            if let Some(meta) = search_via_songbird(client, &resolved_title, platform).await {
                return Ok(MusicTrack {
                    id: uuid::Uuid::new_v4().to_string(),
                    title: resolved_title,
                    artist: meta.artist,
                    source_url: meta.source_url,
                    source_platform: platform.to_string(),
                    duration_seconds: meta.duration_seconds,
                    requested_by: requested_by.to_string(),
                });
            }
            let yt_query = format!("ytsearch1:{resolved_title}");
            if let Some(meta) = query_ytdlp(ytdlp_bin, &yt_query, platform).await {
                return Ok(MusicTrack {
                    id: uuid::Uuid::new_v4().to_string(),
                    title: resolved_title,
                    artist: meta.artist,
                    source_url: meta.source_url,
                    source_platform: platform.to_string(),
                    duration_seconds: meta.duration_seconds,
                    requested_by: requested_by.to_string(),
                });
            }
            return Ok(MusicTrack {
                id: uuid::Uuid::new_v4().to_string(),
                title: resolved_title,
                artist: platform.to_string(),
                source_url: yt_query,
                source_platform: platform.to_string(),
                duration_seconds: 180,
                requested_by: requested_by.to_string(),
            });
        }
    }

    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let Some(safe_url) = validate_safe_external_http_url(trimmed) else {
            return Err(anyhow!("URL must point to a public HTTP(S) media host."));
        };
        let safe_str = safe_url.to_string();
        let mut ytdl = YoutubeDl::new(client.clone(), safe_str.clone());
        if let Ok(meta) = ytdl.aux_metadata().await {
            return Ok(MusicTrack {
                id: uuid::Uuid::new_v4().to_string(),
                title: meta
                    .title
                    .or(meta.track)
                    .unwrap_or_else(|| trimmed.to_string()),
                artist: meta
                    .artist
                    .or(meta.channel)
                    .unwrap_or_else(|| platform.to_string()),
                source_url: meta.source_url.unwrap_or_else(|| trimmed.to_string()),
                source_platform: platform.to_string(),
                duration_seconds: meta.duration.map(|d| d.as_secs()).unwrap_or(180),
                requested_by: requested_by.to_string(),
            });
        }
        if let Some(meta) = query_ytdlp(ytdlp_bin, trimmed, platform).await {
            return Ok(MusicTrack {
                id: uuid::Uuid::new_v4().to_string(),
                title: meta.title,
                artist: meta.artist,
                source_url: meta.source_url,
                source_platform: meta.source_platform,
                duration_seconds: meta.duration_seconds,
                requested_by: requested_by.to_string(),
            });
        }
        return Ok(MusicTrack {
            id: uuid::Uuid::new_v4().to_string(),
            title: trimmed.to_string(),
            artist: platform.to_string(),
            source_url: trimmed.to_string(),
            source_platform: platform.to_string(),
            duration_seconds: 180,
            requested_by: requested_by.to_string(),
        });
    }

    if let Some(meta) = search_via_songbird(client, trimmed, "YouTube").await {
        return Ok(MusicTrack {
            id: uuid::Uuid::new_v4().to_string(),
            title: meta.title,
            artist: meta.artist,
            source_url: meta.source_url,
            source_platform: meta.source_platform,
            duration_seconds: meta.duration_seconds,
            requested_by: requested_by.to_string(),
        });
    }

    let yt_query = format!("ytsearch1:{trimmed}");
    if let Some(meta) = query_ytdlp(ytdlp_bin, &yt_query, "YouTube").await {
        return Ok(MusicTrack {
            id: uuid::Uuid::new_v4().to_string(),
            title: meta.title,
            artist: meta.artist,
            source_url: meta.source_url,
            source_platform: meta.source_platform,
            duration_seconds: meta.duration_seconds,
            requested_by: requested_by.to_string(),
        });
    }

    Ok(MusicTrack {
        id: uuid::Uuid::new_v4().to_string(),
        title: trimmed.to_string(),
        artist: "YouTube".to_string(),
        source_url: yt_query,
        source_platform: "YouTube".to_string(),
        duration_seconds: 180,
        requested_by: requested_by.to_string(),
    })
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
            manager.join(guild_id, channel_id).await?;
        }
    } else {
        let handler_lock = manager.join(guild_id, channel_id).await?;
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
    }
    Ok(())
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

    let src = if let Some(search_query) = track.source_url.strip_prefix("ytsearch1:") {
        YoutubeDl::new_search(state.http_client.clone(), search_query.to_string())
    } else if !track.source_url.starts_with("http://") && !track.source_url.starts_with("https://")
    {
        YoutubeDl::new_search(state.http_client.clone(), track.source_url.clone())
    } else {
        YoutubeDl::new(state.http_client.clone(), track.source_url.clone())
    };

    let mut handler = handler_lock.lock().await;
    let handle = handler.play_only_input(src.into());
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

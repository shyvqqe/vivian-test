use crate::models::{LoopMode, MusicState, MusicTrack};
use crate::store::BotState;
use anyhow::{anyhow, Result};
use poise::serenity_prelude::{self as serenity, ChannelId, GuildId};
use serde::Deserialize;
use songbird::events::{Event, EventContext, EventHandler as VoiceEventHandler, TrackEvent};
use songbird::input::YoutubeDl;
use songbird::Songbird;
use std::sync::Arc;
use tokio::process::Command;

#[derive(Deserialize)]
struct YtDlpMetadata {
    title: Option<String>,
    uploader: Option<String>,
    webpage_url: Option<String>,
    duration: Option<f64>,
    extractor_key: Option<String>,
}

#[derive(Deserialize)]
struct SpotifyOEmbed {
    title: Option<String>,
    author_name: Option<String>,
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

async fn resolve_external_title(client: &reqwest::Client, url: &str, platform: &str) -> Option<String> {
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

async fn query_ytdlp(ytdlp_bin: &str, target: &str) -> Option<YtDlpMetadata> {
    let output = Command::new(ytdlp_bin)
        .args(["--dump-single-json", "--no-playlist", "--quiet", target])
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice::<YtDlpMetadata>(&output.stdout).ok()
}

pub async fn resolve_track_metadata(
    client: &reqwest::Client,
    ytdlp_bin: &str,
    query: &str,
    requested_by: &str,
) -> Result<MusicTrack> {
    let platform = detect_platform(query);

    if platform == "Spotify" || platform == "Yandex Music" {
        if let Some(resolved_title) = resolve_external_title(client, query, platform).await {
            let yt_query = format!("ytsearch1:{resolved_title}");
            if let Some(meta) = query_ytdlp(ytdlp_bin, &yt_query).await {
                return Ok(MusicTrack {
                    id: uuid::Uuid::new_v4().to_string(),
                    title: resolved_title,
                    artist: meta.uploader.unwrap_or_else(|| platform.to_string()),
                    source_url: meta.webpage_url.unwrap_or(yt_query),
                    source_platform: platform.to_string(),
                    duration_seconds: meta.duration.unwrap_or(180.0).max(0.0) as u64,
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

    let search_target = if query.starts_with("http://") || query.starts_with("https://") {
        query.to_string()
    } else {
        format!("ytsearch1:{query}")
    };

    if let Some(meta) = query_ytdlp(ytdlp_bin, &search_target).await {
        return Ok(MusicTrack {
            id: uuid::Uuid::new_v4().to_string(),
            title: meta.title.unwrap_or_else(|| query.to_string()),
            artist: meta.uploader.unwrap_or_else(|| platform.to_string()),
            source_url: meta.webpage_url.unwrap_or(search_target),
            source_platform: meta.extractor_key.unwrap_or_else(|| platform.to_string()),
            duration_seconds: meta.duration.unwrap_or(180.0).max(0.0) as u64,
            requested_by: requested_by.to_string(),
        });
    }

    Ok(MusicTrack {
        id: uuid::Uuid::new_v4().to_string(),
        title: query.to_string(),
        artist: platform.to_string(),
        source_url: format!("ytsearch1:{query}"),
        source_platform: platform.to_string(),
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
            let _ = start_playback_with_manager(
                &self.manager,
                &self.state,
                self.discord_guild_id,
                &track,
            )
            .await;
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

    if manager.get(guild_id).is_none() {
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

    let src = YoutubeDl::new(state.http_client.clone(), track.source_url.clone());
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

use crate::models::{LoopMode, MusicState, MusicTrack};
use crate::store::BotState;
use anyhow::{anyhow, Result};
use poise::serenity_prelude::{self as serenity, ChannelId, GuildId};
use serde::Deserialize;
use songbird::events::{Event, EventContext, EventHandler as VoiceEventHandler, TrackEvent};
use songbird::input::YoutubeDl;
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
        "Stream"
    } else {
        "YouTube Search"
    }
}

pub async fn resolve_track_metadata(
    ytdlp_bin: &str,
    query: &str,
    requested_by: &str,
) -> Result<MusicTrack> {
    let platform = detect_platform(query);
    let search_target = if query.starts_with("http://") || query.starts_with("https://") {
        // For Spotify / Yandex Music links, yt-dlp or oEmbed fallback resolves title -> ytsearch1
        query.to_string()
    } else {
        format!("ytsearch1:{query}")
    };

    let output = Command::new(ytdlp_bin)
        .args(["--dump-single-json", "--no-playlist", "--quiet", &search_target])
        .output()
        .await;

    if let Ok(out) = output {
        if out.status.success() {
            if let Ok(meta) = serde_json::from_slice::<YtDlpMetadata>(&out.stdout) {
                return Ok(MusicTrack {
                    id: uuid::Uuid::new_v4().to_string(),
                    title: meta.title.unwrap_or_else(|| query.to_string()),
                    artist: meta.uploader.unwrap_or_else(|| platform.to_string()),
                    source_url: meta.webpage_url.unwrap_or_else(|| search_target.clone()),
                    source_platform: meta
                        .extractor_key
                        .unwrap_or_else(|| platform.to_string()),
                    duration_seconds: meta.duration.unwrap_or(180.0).max(0.0) as u64,
                    requested_by: requested_by.to_string(),
                });
            }
        }
    }

    // Fallback: search via ytsearch1 when direct extractor (e.g. Spotify DRM) cannot stream directly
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
    ctx: serenity::Context,
    discord_guild_id: GuildId,
}

#[serenity::async_trait]
impl VoiceEventHandler for TrackEndNotifier {
    async fn act(&self, _ctx: &EventContext<'_>) -> Option<Event> {
        let next_track = {
            let mut music_map = self.state.music.write().await;
            let entry = music_map
                .entry(self.guild_id.clone())
                .or_insert_with(|| MusicState::empty(&self.guild_id));

            match entry.loop_mode {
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
            }
        };

        if let Some(track) = next_track {
            let _ = start_playback(&self.ctx, &self.state, self.discord_guild_id, &track).await;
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
                ctx: ctx.clone(),
                discord_guild_id: guild_id,
            },
        );
    }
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
    let handle = handler.play_input(src.into());
    let _ = handle.set_volume(volume_scalar);

    Ok(())
}

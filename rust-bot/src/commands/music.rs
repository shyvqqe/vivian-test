use crate::commands::{Context, Error};
use crate::models::{LoopMode, MusicState};
use crate::music::{
    ensure_voice_connection, load_tts_track, resolve_track_metadata, start_playback,
    synthesize_fish_audio_tts,
};
use poise::serenity_prelude::CreateEmbed;
use rand::seq::SliceRandom;

const EMBED_ACCENT: u32 = 0xBFB0D0;

fn format_duration(seconds: u64) -> String {
    let mins = seconds / 60;
    let secs = seconds % 60;
    format!("{mins}:{secs:02}")
}

#[doc = "Play a track or URL (YouTube, SoundCloud, Spotify, VK Music, Yandex Music)"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn play(
    ctx: Context<'_>,
    #[description = "Track name or URL"] query: String,
) -> Result<(), Error> {
    ctx.defer().await?;
    let guild_id = ctx.guild_id().ok_or_else(|| anyhow::anyhow!("Guild only"))?;
    let voice_channel_id = ctx
        .guild()
        .and_then(|g| g.voice_states.get(&ctx.author().id).and_then(|vs| vs.channel_id))
        .ok_or_else(|| anyhow::anyhow!("Join a voice channel first."))?;

    let state = &ctx.data().state;
    let settings = state.get_or_init_guild_settings(&guild_id.to_string()).await;
    if !settings.music_queue_enabled {
        ctx.say("Music queue is disabled on this server.").await?;
        return Ok(());
    }

    let (_, track) = tokio::try_join!(
        ensure_voice_connection(state, guild_id, voice_channel_id),
        resolve_track_metadata(&state.nodelink, &query, &ctx.author().name)
    )?;

    let channel_name = ctx
        .guild()
        .and_then(|g| g.channels.get(&voice_channel_id).map(|c| c.name.clone()))
        .unwrap_or_else(|| format!("Voice {voice_channel_id}"));

    let started_now = {
        let mut map = state.music.write().await;
        let entry = map
            .entry(guild_id.to_string())
            .or_insert_with(|| MusicState::empty(guild_id.to_string()));
        entry.voice_channel_name = Some(channel_name);
        if entry.current.is_none() {
            entry.current = Some(track.clone());
            entry.is_playing = true;
            entry.is_paused = false;
            true
        } else {
            entry.queue.push(track.clone());
            false
        }
    };

    if started_now {
        if let Err(err) = start_playback(state, guild_id, &track).await {
            let mut map = state.music.write().await;
            if let Some(entry) = map.get_mut(&guild_id.to_string()) {
                entry.current = None;
                entry.is_playing = false;
                entry.is_paused = false;
            }
            ctx.say(format!("Failed to start playback: {err}")).await?;
            return Ok(());
        }
    }

    let embed = CreateEmbed::new()
        .title(if started_now { "Now playing" } else { "Added to queue" })
        .description(format!(
            "**{}** — {} `[{}]`\nSource: {}",
            track.title,
            track.artist,
            format_duration(track.duration_seconds),
            track.source_platform
        ))
        .color(EMBED_ACCENT);
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

#[doc = "Speak text in your voice channel using Fish Audio TTS"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn voice(
    ctx: Context<'_>,
    #[description = "Text to speak aloud"] text: String,
    #[description = "Optional Fish Audio voice/reference ID"] voice_id: Option<String>,
) -> Result<(), Error> {
    ctx.defer().await?;
    let guild_id = ctx.guild_id().ok_or_else(|| anyhow::anyhow!("Guild only"))?;
    let voice_channel_id = ctx
        .guild()
        .and_then(|g| g.voice_states.get(&ctx.author().id).and_then(|vs| vs.channel_id))
        .ok_or_else(|| anyhow::anyhow!("Join a voice channel first."))?;

    let state = &ctx.data().state;
    let config = &ctx.data().config;
    let settings = state.get_or_init_guild_settings(&guild_id.to_string()).await;
    if !settings.music_queue_enabled {
        ctx.say("Music & voice queue is disabled on this server.").await?;
        return Ok(());
    }

    let Some(api_key) = config.fish_audio_api_key.as_deref() else {
        ctx.say("FISH_AUDIO_API_KEY is not configured on the bot host.")
            .await?;
        return Ok(());
    };

    let selected_voice = voice_id
        .as_deref()
        .or(config.fish_audio_voice_id.as_deref());
    let selected_model = config.fish_audio_model.as_deref();

    let (_, audio_bytes) = tokio::try_join!(
        ensure_voice_connection(state, guild_id, voice_channel_id),
        synthesize_fish_audio_tts(
            &state.http_client,
            api_key,
            &text,
            selected_voice,
            selected_model,
        )
    )?;

    let clip_id = uuid::Uuid::new_v4().to_string();
    {
        let mut clips = state.tts_clips.write().await;
        if clips.len() >= 24 {
            if let Some(oldest_key) = clips.keys().next().cloned() {
                clips.remove(&oldest_key);
            }
        }
        clips.insert(clip_id.clone(), audio_bytes.clone());
    }

    let clean_text = text.trim();
    let preview: String = clean_text.chars().take(72).collect();
    let title = if clean_text.chars().count() > 72 {
        format!("TTS: {preview}...")
    } else {
        format!("TTS: {preview}")
    };

    let track = load_tts_track(
        &state.nodelink,
        config.local_http_port,
        &clip_id,
        &audio_bytes,
        &title,
        &ctx.author().name,
    )
    .await?;

    let channel_name = ctx
        .guild()
        .and_then(|g| g.channels.get(&voice_channel_id).map(|c| c.name.clone()))
        .unwrap_or_else(|| format!("Voice {voice_channel_id}"));

    let started_now = {
        let mut map = state.music.write().await;
        let entry = map
            .entry(guild_id.to_string())
            .or_insert_with(|| MusicState::empty(guild_id.to_string()));
        entry.voice_channel_name = Some(channel_name);
        if entry.current.is_none() {
            entry.current = Some(track.clone());
            entry.is_playing = true;
            entry.is_paused = false;
            true
        } else {
            entry.queue.push(track.clone());
            false
        }
    };

    if started_now {
        if let Err(err) = start_playback(state, guild_id, &track).await {
            let mut map = state.music.write().await;
            if let Some(entry) = map.get_mut(&guild_id.to_string()) {
                entry.current = None;
                entry.is_playing = false;
                entry.is_paused = false;
            }
            ctx.say(format!("Failed to start voice playback: {err}")).await?;
            return Ok(());
        }
    }

    let embed = CreateEmbed::new()
        .title(if started_now {
            "Speaking in voice"
        } else {
            "Added voice clip to queue"
        })
        .description(format!(
            "{}\nSource: Fish Audio TTS",
            preview
        ))
        .color(EMBED_ACCENT);
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

#[doc = "Pause the currently playing track"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn pause(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let _ = ctx.data().state.nodelink.set_paused(&guild_id, true).await;
    if let Some(entry) = ctx.data().state.music.write().await.get_mut(&guild_id) {
        entry.is_paused = true;
        entry.is_playing = false;
    }
    ctx.say("Playback paused.").await?;
    Ok(())
}

#[doc = "Resume paused playback"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn resume(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let _ = ctx.data().state.nodelink.set_paused(&guild_id, false).await;
    if let Some(entry) = ctx.data().state.music.write().await.get_mut(&guild_id) {
        entry.is_paused = false;
        entry.is_playing = entry.current.is_some();
    }
    ctx.say("Playback resumed.").await?;
    Ok(())
}

#[doc = "Skip the current track"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn skip(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    let gid = guild_id.to_string();
    let state = &ctx.data().state;
    let (next_track, volume, should_leave) = {
        let mut map = state.music.write().await;
        let entry = map
            .entry(gid.clone())
            .or_insert_with(|| MusicState::empty(&gid));
        if entry.loop_mode == LoopMode::Queue {
            if let Some(curr) = entry.current.take() {
                entry.queue.push(curr);
            }
        }
        let next = if entry.queue.is_empty() {
            None
        } else {
            Some(entry.queue.remove(0))
        };
        entry.current = next.clone();
        entry.is_playing = entry.current.is_some();
        entry.is_paused = false;
        let leave = entry.current.is_none() && !entry.stay_247;
        if leave {
            entry.voice_channel_name = None;
        }
        (next, entry.volume, leave)
    };

    if let Some(track) = next_track {
        let _ = state.nodelink.play_track(&gid, &track, volume).await;
    } else if should_leave {
        let _ = state.nodelink.leave_voice(guild_id).await;
    } else {
        let _ = state.nodelink.stop_track(&gid).await;
    }
    ctx.say("Skipped track.").await?;
    Ok(())
}

#[doc = "Stop playback and clear the queue"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn stop(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    ctx.data()
        .state
        .music
        .write()
        .await
        .insert(guild_id.to_string(), MusicState::empty(guild_id.to_string()));
    let _ = ctx.data().state.nodelink.leave_voice(guild_id).await;
    ctx.say("Stopped playback and cleared the queue.").await?;
    Ok(())
}

#[doc = "Seek to a specific timestamp in seconds"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn seek(
    ctx: Context<'_>,
    #[description = "Position in seconds"] seconds: u64,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let has_track = ctx
        .data()
        .state
        .music
        .read()
        .await
        .get(&guild_id)
        .and_then(|e| e.current.as_ref())
        .is_some();
    if has_track {
        let _ = ctx
            .data()
            .state
            .nodelink
            .seek(&guild_id, seconds.saturating_mul(1000))
            .await;
        ctx.say(format!("Seeked to **{seconds}s**.")).await?;
    } else {
        ctx.say("Nothing is playing right now.").await?;
    }
    Ok(())
}

#[doc = "Set player volume (0-200%)"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn volume(
    ctx: Context<'_>,
    #[description = "Volume percentage (0-200)"] level: u8,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let clamped = level.min(200);
    {
        let mut map = ctx.data().state.music.write().await;
        let entry = map
            .entry(guild_id.clone())
            .or_insert_with(|| MusicState::empty(&guild_id));
        entry.volume = clamped;
    }
    let _ = ctx.data().state.nodelink.set_volume(&guild_id, clamped).await;
    ctx.say(format!("Volume set to **{clamped}%**.")).await?;
    Ok(())
}

#[doc = "Set loop mode: off, track, or queue"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn loop_mode(
    ctx: Context<'_>,
    #[description = "Repeat mode"] mode: LoopMode,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let mut map = ctx.data().state.music.write().await;
    let entry = map
        .entry(guild_id.clone())
        .or_insert_with(|| MusicState::empty(&guild_id));
    entry.loop_mode = mode;
    ctx.say(format!("Loop mode updated to **{:?}**.", mode))
        .await?;
    Ok(())
}

#[doc = "Shuffle the upcoming queue"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn shuffle(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let mut map = ctx.data().state.music.write().await;
    if let Some(entry) = map.get_mut(&guild_id) {
        let mut rng = rand::thread_rng();
        entry.queue.shuffle(&mut rng);
    }
    ctx.say("Shuffled upcoming queue.").await?;
    Ok(())
}

#[doc = "Remove a queued track by position (1-based)"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn remove(
    ctx: Context<'_>,
    #[description = "Queue position (1-based)"] position: usize,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let mut map = ctx.data().state.music.write().await;
    let Some(entry) = map.get_mut(&guild_id) else {
        ctx.say("The queue is empty.").await?;
        return Ok(());
    };
    if position == 0 || position > entry.queue.len() {
        ctx.say("Invalid queue position.").await?;
        return Ok(());
    }
    let removed = entry.queue.remove(position - 1);
    ctx.say(format!("Removed **{}** from the queue.", removed.title))
        .await?;
    Ok(())
}

#[doc = "Clear all upcoming tracks while keeping the current track playing"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn clear(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    if let Some(entry) = ctx.data().state.music.write().await.get_mut(&guild_id) {
        entry.queue.clear();
    }
    ctx.say("Cleared upcoming queue.").await?;
    Ok(())
}

#[doc = "Toggle 24/7 voice presence"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn stay_247(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let mut map = ctx.data().state.music.write().await;
    let entry = map
        .entry(guild_id.clone())
        .or_insert_with(|| MusicState::empty(&guild_id));
    entry.stay_247 = !entry.stay_247;
    ctx.say(if entry.stay_247 {
        "24/7 mode enabled."
    } else {
        "24/7 mode disabled."
    })
    .await?;
    Ok(())
}

#[doc = "Show the currently playing track"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn nowplaying(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let map = ctx.data().state.music.read().await;
    let Some(now) = map.get(&guild_id).and_then(|e| e.current.as_ref()) else {
        ctx.say("Nothing is playing right now.").await?;
        return Ok(());
    };
    let embed = CreateEmbed::new()
        .title("Now playing")
        .description(format!(
            "**{}** — {} `[{}]`\nPlatform: {} · Requested by {}",
            now.title,
            now.artist,
            format_duration(now.duration_seconds),
            now.source_platform,
            now.requested_by
        ))
        .color(EMBED_ACCENT);
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

#[doc = "View the active music queue"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn queue(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let map = ctx.data().state.music.read().await;
    let Some(entry) = map.get(&guild_id) else {
        ctx.say("The queue is empty.").await?;
        return Ok(());
    };

    let mut lines = Vec::new();
    if let Some(now) = &entry.current {
        lines.push(format!(
            "**Now:** {} — {} `[{}]`",
            now.title,
            now.artist,
            format_duration(now.duration_seconds)
        ));
    }
    for (idx, item) in entry.queue.iter().take(12).enumerate() {
        lines.push(format!(
            "{}. {} — {} `[{}]`",
            idx + 1,
            item.title,
            item.artist,
            format_duration(item.duration_seconds)
        ));
    }
    if lines.is_empty() {
        lines.push("Nothing queued yet. Use `/play`.".to_string());
    }

    let embed = CreateEmbed::new()
        .title("Server Music Queue")
        .description(lines.join("\n"))
        .color(EMBED_ACCENT);
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

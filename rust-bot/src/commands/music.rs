use crate::commands::{Context, Error};
use crate::models::{LoopMode, MusicState};
use crate::music::{ensure_voice_connection, resolve_track_metadata, start_playback};
use poise::serenity_prelude::CreateEmbed;
use rand::seq::SliceRandom;

const EMBED_ACCENT: u32 = 0xBFB0D0;

/// Play a track or URL (YouTube, SoundCloud, Spotify, Yandex Music)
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
    let config = &ctx.data().config;
    let settings = state.get_or_init_guild_settings(&guild_id.to_string()).await;
    if !settings.music_queue_enabled {
        ctx.say("Music queue is disabled on this server.").await?;
        return Ok(());
    }

    ensure_voice_connection(ctx.serenity_context(), state, guild_id, voice_channel_id).await?;
    let track = resolve_track_metadata(&config.ytdlp_bin, &query, &ctx.author().name).await?;

    let started_now = {
        let mut map = state.music.write().await;
        let entry = map
            .entry(guild_id.to_string())
            .or_insert_with(|| MusicState::empty(guild_id.to_string()));
        entry.voice_channel_name = Some(format!("Channel {}", voice_channel_id));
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
        start_playback(ctx.serenity_context(), state, guild_id, &track).await?;
    }

    let embed = CreateEmbed::new()
        .title(if started_now { "Now playing" } else { "Added to queue" })
        .description(format!("**{}** — {}\nSource: {}", track.title, track.artist, track.source_platform))
        .color(EMBED_ACCENT);
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

/// Pause playback
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn pause(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    if let Some(manager) = songbird::get(ctx.serenity_context()).await {
        if let Some(lock) = manager.get(guild_id) {
            let handler = lock.lock().await;
            let _ = handler.queue().pause();
        }
    }
    if let Some(entry) = ctx.data().state.music.write().await.get_mut(&guild_id.to_string()) {
        entry.is_paused = true;
    }
    ctx.say("Playback paused.").await?;
    Ok(())
}

/// Resume playback
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn resume(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    if let Some(manager) = songbird::get(ctx.serenity_context()).await {
        if let Some(lock) = manager.get(guild_id) {
            let handler = lock.lock().await;
            let _ = handler.queue().resume();
        }
    }
    if let Some(entry) = ctx.data().state.music.write().await.get_mut(&guild_id.to_string()) {
        entry.is_paused = false;
    }
    ctx.say("Playback resumed.").await?;
    Ok(())
}

/// Skip the current track
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn skip(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    if let Some(manager) = songbird::get(ctx.serenity_context()).await {
        if let Some(lock) = manager.get(guild_id) {
            let mut handler = lock.lock().await;
            handler.stop();
        }
    }
    ctx.say("Skipped track.").await?;
    Ok(())
}

/// Stop playback and clear queue
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn stop(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    if let Some(manager) = songbird::get(ctx.serenity_context()).await {
        if let Some(lock) = manager.get(guild_id) {
            let mut handler = lock.lock().await;
            handler.stop();
        }
        let _ = manager.remove(guild_id).await;
    }
    ctx.data()
        .state
        .music
        .write()
        .await
        .insert(guild_id.to_string(), MusicState::empty(guild_id.to_string()));
    ctx.say("Stopped playback and cleared the queue.").await?;
    Ok(())
}

/// Set player volume (0-200%)
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn volume(
    ctx: Context<'_>,
    #[description = "Volume percentage (0-200)"] level: u8,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    let clamped = level.min(200);
    if let Some(entry) = ctx.data().state.music.write().await.get_mut(&guild_id.to_string()) {
        entry.volume = clamped;
    }
    if let Some(manager) = songbird::get(ctx.serenity_context()).await {
        if let Some(lock) = manager.get(guild_id) {
            let handler = lock.lock().await;
            if let Some(track) = handler.queue().current() {
                let _ = track.set_volume(f32::from(clamped) / 100.0);
            }
        }
    }
    ctx.say(format!("Volume set to **{clamped}%**.")).await?;
    Ok(())
}

/// Set loop mode: off, track, or queue
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn loop_mode(
    ctx: Context<'_>,
    #[description = "off, track, or queue"] mode: String,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    let parsed = match mode.to_lowercase().as_str() {
        "track" => LoopMode::Track,
        "queue" => LoopMode::Queue,
        _ => LoopMode::Off,
    };
    let mut map = ctx.data().state.music.write().await;
    let entry = map
        .entry(guild_id.to_string())
        .or_insert_with(|| MusicState::empty(guild_id.to_string()));
    entry.loop_mode = parsed;
    ctx.say(format!("Loop mode updated to **{:?}**.", parsed)).await?;
    Ok(())
}

/// Shuffle the upcoming queue
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn shuffle(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    let mut map = ctx.data().state.music.write().await;
    if let Some(entry) = map.get_mut(&guild_id.to_string()) {
        let mut rng = rand::thread_rng();
        entry.queue.shuffle(&mut rng);
    }
    ctx.say("Shuffled upcoming queue.").await?;
    Ok(())
}

/// Toggle 24/7 voice presence
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn stay_247(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    let mut map = ctx.data().state.music.write().await;
    let entry = map
        .entry(guild_id.to_string())
        .or_insert_with(|| MusicState::empty(guild_id.to_string()));
    entry.stay_247 = !entry.stay_247;
    ctx.say(if entry.stay_247 {
        "24/7 mode enabled."
    } else {
        "24/7 mode disabled."
    })
    .await?;
    Ok(())
}

/// View the active music queue
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn queue(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    let map = ctx.data().state.music.read().await;
    let Some(entry) = map.get(&guild_id.to_string()) else {
        ctx.say("The queue is empty.").await?;
        return Ok(());
    };

    let mut lines = Vec::new();
    if let Some(now) = &entry.current {
        lines.push(format!("**Now:** {} — {}", now.title, now.artist));
    }
    for (idx, item) in entry.queue.iter().take(10).enumerate() {
        lines.push(format!("{}. {} — {}", idx + 1, item.title, item.artist));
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

use crate::models::{LoopMode, MusicState, MusicTrack};
use crate::store::BotState;
use anyhow::{anyhow, Result};
use futures::channel::mpsc::UnboundedSender;
use futures::StreamExt;
use poise::serenity_prelude::{
    self as serenity, ChannelId, GuildId, ShardRunnerMessage, UserId, VoiceGatewayManager,
    VoiceState,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Notify, RwLock};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use url::Url;

#[derive(Clone, Default)]
struct GuildVoiceData {
    channel_id: Option<String>,
    session_id: Option<String>,
    token: Option<String>,
    endpoint: Option<String>,
    sent_to_nodelink: bool,
}

#[derive(Deserialize)]
struct LoadTracksResponse {
    #[serde(rename = "loadType")]
    load_type: String,
    #[serde(default)]
    data: Value,
}

#[derive(Deserialize)]
struct NodeLinkTrack {
    encoded: String,
    info: NodeLinkTrackInfo,
}

#[derive(Deserialize)]
struct NodeLinkTrackInfo {
    title: Option<String>,
    author: Option<String>,
    length: Option<u64>,
    uri: Option<String>,
    #[serde(rename = "sourceName")]
    source_name: Option<String>,
}

#[derive(Deserialize)]
struct NodeLinkPlaylistData {
    #[serde(default)]
    tracks: Vec<NodeLinkTrack>,
}

pub struct NodeLinkManager {
    base_url: String,
    ws_url: String,
    password: String,
    http: reqwest::Client,
    bot_state: RwLock<Option<BotState>>,
    bot_user_id: RwLock<Option<UserId>>,
    shard_count: RwLock<u32>,
    shards: RwLock<HashMap<u32, UnboundedSender<ShardRunnerMessage>>>,
    session_id: RwLock<Option<String>>,
    session_notify: Arc<Notify>,
    voices: RwLock<HashMap<String, GuildVoiceData>>,
    voice_notify: Arc<Notify>,
}

fn to_ws_url(base: &str) -> String {
    let trimmed = base.trim_end_matches('/');
    if let Some(rest) = trimmed.strip_prefix("https://") {
        format!("wss://{rest}/v4/websocket")
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        format!("ws://{rest}/v4/websocket")
    } else {
        format!("ws://{trimmed}/v4/websocket")
    }
}

impl NodeLinkManager {
    pub fn new(base_url: String, password: String, http: reqwest::Client) -> Arc<Self> {
        let trimmed = base_url.trim_end_matches('/').to_string();
        let ws_url = to_ws_url(&trimmed);
        Arc::new(Self {
            base_url: trimmed,
            ws_url,
            password,
            http,
            bot_state: RwLock::new(None),
            bot_user_id: RwLock::new(None),
            shard_count: RwLock::new(1),
            shards: RwLock::new(HashMap::new()),
            session_id: RwLock::new(None),
            session_notify: Arc::new(Notify::new()),
            voices: RwLock::new(HashMap::new()),
            voice_notify: Arc::new(Notify::new()),
        })
    }

    pub async fn attach_bot_state(&self, state: BotState) {
        *self.bot_state.write().await = Some(state);
    }

    pub fn spawn_ws_loop(self: &Arc<Self>) {
        let manager = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                let user_id = loop {
                    if let Some(uid) = *manager.bot_user_id.read().await {
                        break uid;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                };

                if let Err(err) = manager.run_ws_session(user_id).await {
                    tracing::warn!("NodeLink WebSocket disconnected: {err}");
                }
                *manager.session_id.write().await = None;
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        });
    }

    async fn run_ws_session(self: &Arc<Self>, user_id: UserId) -> Result<()> {
        let mut req = self.ws_url.as_str().into_client_request()?;
        req.headers_mut()
            .insert("Authorization", HeaderValue::from_str(&self.password)?);
        req.headers_mut()
            .insert("User-Id", HeaderValue::from_str(&user_id.to_string())?);
        req.headers_mut()
            .insert("Client-Name", HeaderValue::from_static("vivian-bot/2.0.0"));

        let (ws_stream, _) = connect_async(req).await?;
        tracing::info!("Connected to NodeLink WebSocket at {}", self.ws_url);
        let (_, mut read) = ws_stream.split();

        while let Some(msg_res) = read.next().await {
            let msg = msg_res?;
            let WsMessage::Text(text) = msg else {
                continue;
            };
            let Ok(payload) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            match payload.get("op").and_then(|v| v.as_str()) {
                Some("ready") => {
                    if let Some(sid) = payload.get("sessionId").and_then(|v| v.as_str()) {
                        *self.session_id.write().await = Some(sid.to_string());
                        self.session_notify.notify_waiters();
                        tracing::info!("NodeLink session ready (sessionId={sid})");
                        self.resync_active_voices().await;
                    }
                }
                Some("event") => {
                    self.handle_nodelink_event(&payload).await;
                }
                _ => {}
            }
        }
        Ok(())
    }

    async fn resync_active_voices(&self) {
        let entries: Vec<(String, GuildVoiceData)> = {
            let guard = self.voices.read().await;
            guard
                .iter()
                .filter(|(_, v)| v.session_id.is_some() && v.token.is_some() && v.endpoint.is_some())
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        };
        for (guild_id, data) in entries {
            let _ = self.push_voice_to_nodelink(&guild_id, &data).await;
        }
    }

    async fn handle_nodelink_event(&self, payload: &Value) {
        let event_type = payload.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let guild_id = payload
            .get("guildId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if guild_id.is_empty() {
            return;
        }

        match event_type {
            "TrackEndEvent" => {
                let reason = payload.get("reason").and_then(|v| v.as_str()).unwrap_or("");
                if !matches!(reason, "finished" | "loadFailed") {
                    return;
                }
                self.advance_guild_queue(&guild_id).await;
            }
            "TrackExceptionEvent" => {
                let msg = payload
                    .get("exception")
                    .and_then(|e| e.get("message"))
                    .and_then(|m| m.as_str())
                    .unwrap_or("unknown exception");
                tracing::error!("NodeLink track exception in guild {guild_id}: {msg}");
            }
            "TrackStuckEvent" => {
                let threshold = payload
                    .get("thresholdMs")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                tracing::warn!("NodeLink track stuck in guild {guild_id} ({threshold}ms)");
            }
            "WebSocketClosedEvent" => {
                let code = payload.get("code").and_then(|v| v.as_u64()).unwrap_or(0);
                let reason = payload.get("reason").and_then(|v| v.as_str()).unwrap_or("");
                tracing::warn!(
                    "NodeLink voice websocket closed in guild {guild_id} (code={code}, reason={reason})"
                );
            }
            _ => {}
        }
    }

    async fn advance_guild_queue(&self, guild_id: &str) {
        let Some(state) = self.bot_state.read().await.clone() else {
            return;
        };

        let (next_track, volume, should_leave) = {
            let mut music_map = state.music.write().await;
            let entry = music_map
                .entry(guild_id.to_string())
                .or_insert_with(|| MusicState::empty(guild_id));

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
            (next, entry.volume, leave)
        };

        if let Some(track) = next_track {
            if let Err(err) = self.play_track(guild_id, &track, volume).await {
                tracing::error!("Failed to play next queued track in guild {guild_id}: {err}");
            }
        } else if should_leave {
            if let Ok(gid_num) = guild_id.parse::<u64>() {
                let _ = self.leave_voice(GuildId::new(gid_num)).await;
            }
        }
    }

    async fn require_session_id(&self) -> Result<String> {
        if let Some(sid) = self.session_id.read().await.clone() {
            return Ok(sid);
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(sid) = self.session_id.read().await.clone() {
                return Ok(sid);
            }
            let now = tokio::time::Instant::now();
            if now >= deadline {
                return Err(anyhow!("NodeLink session is not connected yet"));
            }
            let _ = tokio::time::timeout(deadline - now, self.session_notify.notified()).await;
        }
    }

    async fn patch_player(&self, guild_id: &str, body: Value) -> Result<()> {
        let sid = self.require_session_id().await?;
        let url = format!("{}/v4/sessions/{sid}/players/{guild_id}", self.base_url);
        let resp = self
            .http
            .patch(&url)
            .header("Authorization", &self.password)
            .json(&body)
            .send()
            .await?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(anyhow!("NodeLink PATCH player failed ({status}): {text}"));
        }
        Ok(())
    }

    async fn delete_player(&self, guild_id: &str) -> Result<()> {
        let Some(sid) = self.session_id.read().await.clone() else {
            return Ok(());
        };
        let url = format!("{}/v4/sessions/{sid}/players/{guild_id}", self.base_url);
        let _ = self
            .http
            .delete(&url)
            .header("Authorization", &self.password)
            .send()
            .await;
        Ok(())
    }

    async fn push_voice_to_nodelink(&self, guild_id: &str, data: &GuildVoiceData) -> Result<()> {
        let (Some(session_id), Some(token), Some(endpoint)) =
            (&data.session_id, &data.token, &data.endpoint)
        else {
            return Ok(());
        };

        let mut voice_obj = json!({
            "token": token,
            "endpoint": endpoint,
            "sessionId": session_id,
        });
        if let Some(ch) = &data.channel_id {
            voice_obj["channelId"] = json!(ch);
        }

        self.patch_player(guild_id, json!({ "voice": voice_obj })).await?;

        if let Some(entry) = self.voices.write().await.get_mut(guild_id) {
            entry.sent_to_nodelink = true;
        }
        self.voice_notify.notify_waiters();
        Ok(())
    }

    async fn send_gateway_voice_state(
        &self,
        guild_id: GuildId,
        channel_id: Option<ChannelId>,
    ) -> Result<()> {
        let shard_count = (*self.shard_count.read().await).max(1);
        let shard_id = ((guild_id.get() >> 22) % u64::from(shard_count)) as u32;
        let sender = self
            .shards
            .read()
            .await
            .get(&shard_id)
            .cloned()
            .ok_or_else(|| anyhow!("Discord gateway shard {shard_id} is not registered"))?;

        let payload = json!({
            "op": 4,
            "d": {
                "guild_id": guild_id.to_string(),
                "channel_id": channel_id.map(|c| c.to_string()),
                "self_mute": false,
                "self_deaf": true,
            }
        });

        sender
            .unbounded_send(ShardRunnerMessage::Message(WsMessage::Text(
                payload.to_string(),
            )))
            .map_err(|err| anyhow!("Failed to send voice state update to Discord: {err}"))
    }

    pub async fn is_connected_in_guild(&self, guild_id: &str) -> bool {
        self.voices
            .read()
            .await
            .get(guild_id)
            .map(|v| v.sent_to_nodelink && v.channel_id.is_some())
            .unwrap_or(false)
    }

    pub async fn ensure_voice_connection(
        &self,
        guild_id: GuildId,
        channel_id: ChannelId,
    ) -> Result<()> {
        let gid = guild_id.to_string();
        let target_ch = channel_id.to_string();
        let _ = self.require_session_id().await?;

        let (already_ready, needs_voice_push) = {
            let mut map = self.voices.write().await;
            let entry = map.entry(gid.clone()).or_default();
            if entry.channel_id.as_deref() == Some(target_ch.as_str()) && entry.sent_to_nodelink {
                (true, false)
            } else {
                let has_server = entry.session_id.is_some()
                    && entry.token.is_some()
                    && entry.endpoint.is_some();
                let same_ch = entry.channel_id.as_deref() == Some(target_ch.as_str());
                if !same_ch {
                    entry.sent_to_nodelink = false;
                }
                (false, same_ch && has_server)
            }
        };

        if already_ready {
            return Ok(());
        }

        if needs_voice_push {
            if let Some(data) = self.voices.read().await.get(&gid).cloned() {
                self.push_voice_to_nodelink(&gid, &data).await?;
                return Ok(());
            }
        }

        self.send_gateway_voice_state(guild_id, Some(channel_id))
            .await?;

        let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
        loop {
            if let Some(entry) = self.voices.read().await.get(&gid) {
                if entry.sent_to_nodelink && entry.channel_id.as_deref() == Some(target_ch.as_str())
                {
                    return Ok(());
                }
            }
            let now = tokio::time::Instant::now();
            if now >= deadline {
                return Err(anyhow!(
                    "Timed out waiting for Discord voice server confirmation"
                ));
            }
            let _ = tokio::time::timeout(deadline - now, self.voice_notify.notified()).await;
        }
    }

    pub async fn leave_voice(&self, guild_id: GuildId) -> Result<()> {
        let gid = guild_id.to_string();
        self.voices.write().await.remove(&gid);
        self.delete_player(&gid).await?;
        let _ = self.send_gateway_voice_state(guild_id, None).await;
        Ok(())
    }

    pub async fn load_tracks(&self, identifier: &str) -> Result<LoadTracksResponse> {
        let mut url = Url::parse(&format!("{}/v4/loadtracks", self.base_url))?;
        url.query_pairs_mut().append_pair("identifier", identifier);

        let resp = self
            .http
            .get(url)
            .header("Authorization", &self.password)
            .send()
            .await?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(anyhow!("NodeLink loadtracks failed ({status}): {text}"));
        }

        let parsed = resp.json::<LoadTracksResponse>().await?;
        Ok(parsed)
    }

    pub async fn play_track(&self, guild_id: &str, track: &MusicTrack, volume: u8) -> Result<()> {
        let track_payload = if let Some(encoded) = &track.encoded {
            json!({ "encoded": encoded })
        } else {
            json!({ "identifier": track.source_url })
        };
        let body = json!({
            "track": track_payload,
            "volume": u32::from(volume.min(200)),
            "paused": false
        });
        self.patch_player(guild_id, body).await
    }

    pub async fn stop_track(&self, guild_id: &str) -> Result<()> {
        self.patch_player(guild_id, json!({ "track": { "encoded": null } }))
            .await
    }

    pub async fn set_paused(&self, guild_id: &str, paused: bool) -> Result<()> {
        self.patch_player(guild_id, json!({ "paused": paused }))
            .await
    }

    pub async fn set_volume(&self, guild_id: &str, volume: u8) -> Result<()> {
        self.patch_player(guild_id, json!({ "volume": u32::from(volume.min(200)) }))
            .await
    }

    pub async fn seek(&self, guild_id: &str, position_ms: u64) -> Result<()> {
        self.patch_player(guild_id, json!({ "position": position_ms }))
            .await
    }
}

#[serenity::async_trait]
impl VoiceGatewayManager for NodeLinkManager {
    async fn initialise(&self, shard_count: u32, user_id: UserId) {
        *self.shard_count.write().await = shard_count.max(1);
        *self.bot_user_id.write().await = Some(user_id);
    }

    async fn register_shard(&self, shard_id: u32, sender: UnboundedSender<ShardRunnerMessage>) {
        self.shards.write().await.insert(shard_id, sender);
    }

    async fn deregister_shard(&self, shard_id: u32) {
        self.shards.write().await.remove(&shard_id);
    }

    async fn server_update(&self, guild_id: GuildId, endpoint: &Option<String>, token: &str) {
        let gid = guild_id.to_string();
        let Some(ep) = endpoint.clone() else {
            return;
        };

        let snapshot = {
            let mut map = self.voices.write().await;
            let entry = map.entry(gid.clone()).or_default();
            entry.token = Some(token.to_string());
            entry.endpoint = Some(ep);
            entry.sent_to_nodelink = false;
            entry.clone()
        };

        if let Err(err) = self.push_voice_to_nodelink(&gid, &snapshot).await {
            tracing::warn!("Failed to push voice server update to NodeLink: {err}");
        }
    }

    async fn state_update(&self, guild_id: GuildId, voice_state: &VoiceState) {
        if Some(voice_state.user_id) != *self.bot_user_id.read().await {
            return;
        }
        let gid = guild_id.to_string();

        if let Some(channel_id) = voice_state.channel_id {
            let snapshot = {
                let mut map = self.voices.write().await;
                let entry = map.entry(gid.clone()).or_default();
                let new_ch = Some(channel_id.to_string());
                let changed = entry.session_id.as_deref() != Some(voice_state.session_id.as_str())
                    || entry.channel_id != new_ch;
                entry.session_id = Some(voice_state.session_id.clone());
                entry.channel_id = new_ch;
                if changed {
                    entry.sent_to_nodelink = false;
                }
                entry.clone()
            };

            if let Err(err) = self.push_voice_to_nodelink(&gid, &snapshot).await {
                tracing::warn!("Failed to push voice state update to NodeLink: {err}");
            }
        } else {
            self.voices.write().await.remove(&gid);
            let _ = self.delete_player(&gid).await;
            if let Some(state) = self.bot_state.read().await.clone() {
                let mut music_map = state.music.write().await;
                if let Some(entry) = music_map.get_mut(&gid) {
                    entry.current = None;
                    entry.is_playing = false;
                    entry.is_paused = false;
                    entry.voice_channel_name = None;
                }
            }
        }
    }
}

pub fn detect_platform(query_or_url: &str) -> &'static str {
    let lower = query_or_url.to_lowercase();
    if lower.contains("open.spotify.com") || lower.starts_with("spotify:") {
        "Spotify"
    } else if lower.contains("vk.com/audio")
        || lower.contains("vk.com/music")
        || lower.contains("m.vk.com/")
        || lower.starts_with("vk:")
        || lower.starts_with("vkm:")
        || lower.starts_with("vkmsearch:")
    {
        "VK Music"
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

fn format_platform_name(raw: Option<&str>, fallback: &str) -> String {
    match raw.unwrap_or("").to_ascii_lowercase().as_str() {
        "youtube" | "ytmusic" => "YouTube".to_string(),
        "soundcloud" => "SoundCloud".to_string(),
        "spotify" => "Spotify".to_string(),
        "yandexmusic" => "Yandex Music".to_string(),
        "vkmusic" | "vk" => "VK Music".to_string(),
        "deezer" => "Deezer".to_string(),
        "http" => "Direct Stream".to_string(),
        "" => fallback.to_string(),
        other => other.to_string(),
    }
}

fn extract_html_meta_content(html: &str, needle: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let idx = lower.find(&needle.to_ascii_lowercase())?;
    let slice = &html[idx..];
    let content_key = slice.to_ascii_lowercase().find("content=")?;
    let after = &slice[content_key + 8..];
    let quote = after.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let inner = &after[1..];
    let end = inner.find(quote)?;
    let raw = inner[..end].trim();
    if raw.is_empty() {
        None
    } else {
        Some(
            raw.replace("&amp;", "&")
                .replace("&quot;", "\"")
                .replace("&#39;", "'")
                .replace(" | VK", "")
                .replace(" — слушать онлайн бесплатно", "")
                .trim()
                .to_string(),
        )
    }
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

fn validate_safe_external_http_url(raw: &str) -> Option<Url> {
    let parsed = Url::parse(raw).ok()?;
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

fn validate_vk_url(raw: &str) -> Option<Url> {
    let parsed = validate_safe_external_http_url(raw)?;
    if parsed.scheme() != "https" {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    if matches!(host.as_str(), "vk.com" | "m.vk.com" | "vk.ru" | "m.vk.ru") {
        Some(parsed)
    } else {
        None
    }
}

async fn extract_vk_fallback_query(http: &reqwest::Client, vk_url: &str) -> Option<String> {
    let safe_vk_url = validate_vk_url(vk_url)?;
    let resp = http
        .get(safe_vk_url)
        .header(
            reqwest::header::USER_AGENT,
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36",
        )
        .timeout(Duration::from_secs(6))
        .send()
        .await
        .ok()?;
    let html = resp.text().await.ok()?;
    if let Some(og_title) = extract_html_meta_content(&html, "property=\"og:title\"")
        .or_else(|| extract_html_meta_content(&html, "property='og:title'"))
    {
        let lower = og_title.to_lowercase();
        if !lower.contains("вконтакте") && !lower.contains("vk") && og_title.len() >= 3 {
            return Some(og_title);
        }
    }
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<title>")? + 7;
    let end = lower[start..].find("</title>")?;
    let title = html[start..start + end]
        .replace("&amp;", "&")
        .replace(" | ВКонтакте", "")
        .replace(" | VK", "")
        .trim()
        .to_string();
    if title.is_empty() || title.to_lowercase() == "вконтакте" || title.to_lowercase() == "vk" {
        None
    } else {
        Some(title)
    }
}

fn map_nodelink_track(
    item: NodeLinkTrack,
    fallback_title: &str,
    fallback_platform: &str,
    requested_by: &str,
) -> MusicTrack {
    MusicTrack {
        id: uuid::Uuid::new_v4().to_string(),
        title: item
            .info
            .title
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| fallback_title.to_string()),
        artist: item
            .info
            .author
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| fallback_platform.to_string()),
        source_url: item
            .info
            .uri
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| fallback_title.to_string()),
        source_platform: format_platform_name(item.info.source_name.as_deref(), fallback_platform),
        duration_seconds: item.info.length.unwrap_or(0) / 1000,
        requested_by: requested_by.to_string(),
        encoded: Some(item.encoded),
    }
}

fn extract_first_track(
    resp: LoadTracksResponse,
    fallback_title: &str,
    fallback_platform: &str,
    requested_by: &str,
) -> std::result::Result<MusicTrack, String> {
    match resp.load_type.as_str() {
        "track" => {
            let track: NodeLinkTrack = serde_json::from_value(resp.data)
                .map_err(|e| format!("invalid track payload: {e}"))?;
            Ok(map_nodelink_track(
                track,
                fallback_title,
                fallback_platform,
                requested_by,
            ))
        }
        "search" => {
            let list: Vec<NodeLinkTrack> = serde_json::from_value(resp.data)
                .map_err(|e| format!("invalid search payload: {e}"))?;
            let first = list
                .into_iter()
                .next()
                .ok_or_else(|| "no matching tracks found".to_string())?;
            Ok(map_nodelink_track(
                first,
                fallback_title,
                fallback_platform,
                requested_by,
            ))
        }
        "playlist" => {
            let playlist: NodeLinkPlaylistData = serde_json::from_value(resp.data)
                .map_err(|e| format!("invalid playlist payload: {e}"))?;
            let first = playlist
                .tracks
                .into_iter()
                .next()
                .ok_or_else(|| "playlist is empty".to_string())?;
            Ok(map_nodelink_track(
                first,
                fallback_title,
                fallback_platform,
                requested_by,
            ))
        }
        "empty" => Err("no matching tracks found".to_string()),
        "error" => {
            let msg = resp
                .data
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("NodeLink failed to load track");
            Err(msg.to_string())
        }
        other => Err(format!("unexpected NodeLink loadType: {other}")),
    }
}

async fn search_nodelink_prefixes(
    nodelink: &NodeLinkManager,
    query: &str,
    requested_by: &str,
    prefixes: &[(&str, &str)],
) -> Result<MusicTrack> {
    let mut last_err = String::from("no matching tracks found");
    for &(prefix, fallback_platform) in prefixes {
        let identifier = format!("{prefix}:{query}");
        match nodelink.load_tracks(&identifier).await {
            Ok(resp) => {
                match extract_first_track(resp, query, fallback_platform, requested_by) {
                    Ok(track) => {
                        tracing::info!(
                            "NodeLink resolved '{}' via {} ({})",
                            track.title,
                            track.source_platform,
                            prefix
                        );
                        return Ok(track);
                    }
                    Err(err) => {
                        tracing::warn!("NodeLink {prefix} lookup empty/failed: {err}");
                        last_err = err;
                    }
                }
            }
            Err(err) => {
                tracing::warn!("NodeLink {prefix} request error: {err}");
                last_err = err.to_string();
            }
        }
    }
    Err(anyhow!("Не удалось найти трек: {last_err}"))
}

pub async fn resolve_track_metadata(
    nodelink: &NodeLinkManager,
    query: &str,
    requested_by: &str,
) -> Result<MusicTrack> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("Введите название трека или ссылку."));
    }

    let normalized = normalize_spotify_url(trimmed);
    let platform = detect_platform(&normalized);

    if normalized.starts_with("http://") || normalized.starts_with("https://") {
        if validate_safe_external_http_url(&normalized).is_none() {
            return Err(anyhow!("Ссылка должна вести на публичный HTTP(S) ресурс."));
        }
        match nodelink.load_tracks(&normalized).await {
            Ok(resp) => {
                match extract_first_track(resp, &normalized, platform, requested_by) {
                    Ok(track) => return Ok(track),
                    Err(err) => {
                        if platform == "VK Music" {
                            if let Some(fallback_q) = extract_vk_fallback_query(&nodelink.http, &normalized).await {
                                if let Ok(mut track) = search_nodelink_prefixes(
                                    nodelink,
                                    &fallback_q,
                                    requested_by,
                                    &[("ymsearch", "Yandex Music"), ("ytsearch", "YouTube"), ("scsearch", "SoundCloud")],
                                )
                                .await
                                {
                                    track.source_platform = "VK Music".to_string();
                                    return Ok(track);
                                }
                            }
                        }
                        return Err(anyhow!("Не удалось загрузить трек по ссылке: {err}"));
                    }
                }
            }
            Err(err) => {
                if platform == "VK Music" {
                    if let Some(fallback_q) = extract_vk_fallback_query(&nodelink.http, &normalized).await {
                        if let Ok(mut track) = search_nodelink_prefixes(
                            nodelink,
                            &fallback_q,
                            requested_by,
                            &[("ymsearch", "Yandex Music"), ("ytsearch", "YouTube"), ("scsearch", "SoundCloud")],
                        )
                        .await
                        {
                            track.source_platform = "VK Music".to_string();
                            return Ok(track);
                        }
                    }
                }
                return Err(err);
            }
        }
    }

    let lower = normalized.to_lowercase();
    let vk_tail = if lower.starts_with("vkmsearch:") {
        Some(normalized[10..].trim())
    } else if lower.starts_with("vkm:") {
        Some(normalized[4..].trim())
    } else if lower.starts_with("vk:") {
        Some(normalized[3..].trim())
    } else {
        None
    };
    if let Some(clean_q) = vk_tail {
        if clean_q.is_empty() {
            return Err(anyhow!("Введите название трека после префикса VK."));
        }
        return search_nodelink_prefixes(
            nodelink,
            clean_q,
            requested_by,
            &[
                ("vkmsearch", "VK Music"),
                ("ymsearch", "Yandex Music"),
                ("ytsearch", "YouTube"),
                ("scsearch", "SoundCloud"),
            ],
        )
        .await;
    }

    search_nodelink_prefixes(
        nodelink,
        &normalized,
        requested_by,
        &[
            ("ytsearch", "YouTube"),
            ("scsearch", "SoundCloud"),
            ("ymsearch", "Yandex Music"),
            ("vkmsearch", "VK Music"),
        ],
    )
    .await
}

pub async fn synthesize_fish_audio_tts(
    http: &reqwest::Client,
    api_key: &str,
    text: &str,
    voice_id: Option<&str>,
    model: Option<&str>,
) -> Result<Vec<u8>> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("Введите текст для озвучки."));
    }
    if trimmed.chars().count() > 800 {
        return Err(anyhow!("Текст слишком длинный (максимум 800 символов)."));
    }

    let mut body = serde_json::Map::new();
    body.insert("text".to_string(), json!(trimmed));
    body.insert("format".to_string(), json!("mp3"));
    if let Some(ref_id) = voice_id.map(str::trim).filter(|s| !s.is_empty()) {
        body.insert("reference_id".to_string(), json!(ref_id));
    }

    let selected_model = model
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("s3-pro");

    let resp = http
        .post("https://api.fish.audio/v1/tts")
        .bearer_auth(api_key)
        .header("model", selected_model)
        .json(&Value::Object(body))
        .send()
        .await?;

    if !resp.status().is_success() {
        let status = resp.status();
        let err_text = resp.text().await.unwrap_or_default();
        return Err(anyhow!("Fish Audio API error ({status}): {err_text}"));
    }

    let bytes = resp.bytes().await?;
    if bytes.is_empty() {
        return Err(anyhow!("Fish Audio returned an empty audio stream"));
    }
    Ok(bytes.to_vec())
}

pub async fn load_tts_track(
    nodelink: &NodeLinkManager,
    local_http_port: u16,
    clip_id: &str,
    audio_bytes: &[u8],
    title: &str,
    requested_by: &str,
) -> Result<MusicTrack> {
    let http_url = format!("http://127.0.0.1:{local_http_port}/tts/{clip_id}.mp3");
    if let Ok(resp) = nodelink.load_tracks(&http_url).await {
        if let Ok(mut track) = extract_first_track(resp, title, "Fish Audio TTS", requested_by) {
            track.title = title.to_string();
            track.artist = "Fish Audio".to_string();
            track.source_platform = "Fish Audio TTS".to_string();
            return Ok(track);
        }
    }

    let tts_dir = std::path::Path::new("/tmp/vivian_tts");
    let _ = tokio::fs::create_dir_all(tts_dir).await;
    let file_path = tts_dir.join(format!("{clip_id}.mp3"));
    tokio::fs::write(&file_path, audio_bytes).await?;

    let local_id = format!("local:{clip_id}.mp3");
    let resp = match nodelink.load_tracks(&local_id).await {
        Ok(r) => r,
        Err(_) => {
            let abs_str = file_path.to_string_lossy().to_string();
            nodelink.load_tracks(&abs_str).await?
        }
    };

    let mut track = extract_first_track(resp, title, "Fish Audio TTS", requested_by)
        .map_err(|err| anyhow!("Не удалось загрузить озвучку через NodeLink: {err}"))?;
    track.title = title.to_string();
    track.artist = "Fish Audio".to_string();
    track.source_platform = "Fish Audio TTS".to_string();
    Ok(track)
}

pub async fn ensure_voice_connection(
    state: &BotState,
    guild_id: GuildId,
    channel_id: ChannelId,
) -> Result<()> {
    state
        .nodelink
        .ensure_voice_connection(guild_id, channel_id)
        .await
}

pub async fn start_playback(
    state: &BotState,
    guild_id: GuildId,
    track: &MusicTrack,
) -> Result<()> {
    let volume = {
        let music_map = state.music.read().await;
        music_map
            .get(&guild_id.to_string())
            .map(|m| m.volume)
            .unwrap_or(85)
    };
    state
        .nodelink
        .play_track(&guild_id.to_string(), track, volume)
        .await
}

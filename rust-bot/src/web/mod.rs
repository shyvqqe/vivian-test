use crate::config::AppConfig;
use crate::models::{
    DiscordChannelStub, DiscordRoleStub, GuildSettings, LoopMode, MemberRecord, MemberStub,
    MusicState, MusicTrack, WallPost, MAX_SETTINGS_PATCH_KEYS,
};
use crate::music::{detect_platform, resolve_track_metadata, start_playback};
use crate::store::BotState;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Json, Redirect, Response};
use axum::routing::{get, post};
use axum::Router;
use chrono::Utc;
use hmac::{Hmac, Mac};
use poise::serenity_prelude::{ChannelType, GuildId, GuildPagination};
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Sha256;
use tower_http::services::{ServeDir, ServeFile};

type HmacSha256 = Hmac<Sha256>;

#[derive(Clone)]
pub struct WebState {
    pub bot: BotState,
    pub config: AppConfig,
}

#[derive(Clone, Serialize, Deserialize)]
struct SessionCookiePayload {
    user_id: String,
    username: String,
    display_name: String,
    access_token: String,
    csrf: String,
    exp: i64,
}

#[derive(Deserialize)]
pub struct PatchPayload {
    pub patch: serde_json::Map<String, Value>,
}

#[derive(Deserialize)]
pub struct OAuthCallbackQuery {
    pub code: Option<String>,
    pub state: Option<String>,
}

#[derive(Deserialize)]
pub struct MusicActionPayload {
    pub action: String,
    pub query: Option<String>,
    pub volume: Option<i64>,
    pub loop_mode: Option<LoopMode>,
    pub track_id: Option<String>,
}

#[derive(Deserialize)]
pub struct WallPostInput {
    pub text: String,
}

#[derive(Deserialize)]
pub struct ProfileUpdateInput {
    pub public_profile: Option<bool>,
    pub mood: Option<String>,
    pub status_text: Option<String>,
}

#[derive(Deserialize)]
struct DiscordTokenResponse {
    access_token: String,
}

#[derive(Deserialize)]
struct DiscordUserMe {
    id: String,
    username: String,
    global_name: Option<String>,
}

#[derive(Deserialize)]
struct DiscordPartialGuild {
    id: String,
    name: String,
    permissions: String,
    approximate_member_count: Option<u64>,
}

#[derive(Serialize)]
struct PublicProfileResponse<'a> {
    id: &'a str,
    display_name: &'a str,
    avatar_url: &'a Option<String>,
    guild: Value,
    mood: &'a Option<String>,
    status_text: &'a Option<String>,
    level: u32,
    messages: u64,
    total_xp: u64,
    friend_count: usize,
    xp_into: u64,
    xp_required: u64,
    badges: &'a Vec<String>,
    economy: Value,
    relationship: &'a Option<MemberStub>,
    friends: &'a Vec<MemberStub>,
    wall: &'a Vec<WallPost>,
}

fn sign_payload(secret: &[u8], data: &str) -> String {
    let mut mac = HmacSha256::new_from_slice(secret).unwrap();
    mac.update(data.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

fn verify_signature(secret: &[u8], data: &str, sig_hex: &str) -> bool {
    let Ok(sig_bytes) = hex::decode(sig_hex) else {
        return false;
    };
    let mut mac = HmacSha256::new_from_slice(secret).unwrap();
    mac.update(data.as_bytes());
    mac.verify_slice(&sig_bytes).is_ok()
}

fn encode_session_cookie(secret: &[u8], payload: &SessionCookiePayload) -> Option<String> {
    let json_bytes = serde_json::to_vec(payload).ok()?;
    let hex_body = hex::encode(json_bytes);
    let sig = sign_payload(secret, &hex_body);
    Some(format!("{hex_body}.{sig}"))
}

fn decode_session_cookie(secret: &[u8], headers: &HeaderMap) -> Option<SessionCookiePayload> {
    let cookie_header = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in cookie_header.split(';') {
        let trimmed = part.trim();
        if let Some(val) = trimmed.strip_prefix("vivian_sid=") {
            let (hex_body, sig) = val.split_once('.')?;
            if !verify_signature(secret, hex_body, sig) {
                return None;
            }
            let bytes = hex::decode(hex_body).ok()?;
            let session = serde_json::from_slice::<SessionCookiePayload>(&bytes).ok()?;
            if session.exp < Utc::now().timestamp() {
                return None;
            }
            return Some(session);
        }
    }
    None
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let a_bytes = a.as_bytes();
    let b_bytes = b.as_bytes();
    if a_bytes.len() != b_bytes.len() {
        return false;
    }
    a_bytes
        .iter()
        .zip(b_bytes.iter())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

fn validate_csrf(headers: &HeaderMap, session: &SessionCookiePayload) -> bool {
    headers
        .get("x-csrf-token")
        .and_then(|h| h.to_str().ok())
        .map(|token| constant_time_eq(token, &session.csrf))
        .unwrap_or(false)
}

fn extract_cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let cookie_header = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in cookie_header.split(';') {
        let trimmed = part.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            if k.trim() == name {
                return Some(v.trim());
            }
        }
    }
    None
}

fn is_https_request(headers: &HeaderMap) -> bool {
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(|s| s.trim().eq_ignore_ascii_case("https"))
        .unwrap_or(false)
}

fn format_cookie(headers: &HeaderMap, name: &str, value: &str, max_age_secs: i64) -> String {
    if is_https_request(headers) {
        format!(
            "{name}={value}; Path=/; HttpOnly; SameSite=None; Secure; Partitioned; Max-Age={max_age_secs}"
        )
    } else {
        format!("{name}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age_secs}")
    }
}

fn is_valid_snowflake(id: &str) -> bool {
    let trimmed = id.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 20
        && !trimmed.starts_with('0')
        && trimmed.chars().all(|c| c.is_ascii_digit())
}

async fn api_health() -> impl IntoResponse {
    Json(json!({ "ok": true, "runtime": "rust" }))
}

pub async fn serve_tts_clip(bot: &BotState, raw_id: &str) -> Response {
    let clip_id = raw_id.trim_end_matches(".mp3");
    let bytes = bot.tts_clips.read().await.get(clip_id).cloned();
    match bytes {
        Some(data) => {
            let mut resp = Response::new(Body::from(data));
            resp.headers_mut().insert(
                header::CONTENT_TYPE,
                header::HeaderValue::from_static("audio/mpeg"),
            );
            resp
        }
        None => (StatusCode::NOT_FOUND, "TTS clip not found").into_response(),
    }
}

async fn api_tts_clip(
    State(state): State<WebState>,
    Path(clip_id): Path<String>,
) -> impl IntoResponse {
    serve_tts_clip(&state.bot, &clip_id).await
}

async fn api_session(State(state): State<WebState>, headers: HeaderMap) -> impl IntoResponse {
    let Some(session) = decode_session_cookie(&state.config.session_secret, &headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Discord sign-in required." })),
        )
            .into_response();
    };
    Json(json!({
        "authenticated": true,
        "csrf": session.csrf,
        "user": {
            "id": session.user_id,
            "username": session.username,
            "display_name": session.display_name,
        }
    }))
    .into_response()
}

async fn auth_login_get(State(state): State<WebState>, req_headers: HeaderMap) -> impl IntoResponse {
    if state.config.client_id.is_empty() || state.config.client_secret.is_empty() {
        return Redirect::to("/?auth=missing_oauth_config").into_response();
    }
    let oauth_state = uuid::Uuid::new_v4().to_string();
    let sig = sign_payload(&state.config.session_secret, &oauth_state);
    let combined_state = format!("{oauth_state}.{sig}");
    let auth_url = url::Url::parse_with_params(
        "https://discord.com/oauth2/authorize",
        &[
            ("client_id", state.config.client_id.as_str()),
            ("redirect_uri", state.config.redirect_uri.as_str()),
            ("response_type", "code"),
            ("scope", "identify guilds"),
            ("state", combined_state.as_str()),
        ],
    )
    .map(|u| u.to_string())
    .unwrap_or_else(|_| "/".to_string());

    let mut headers = HeaderMap::new();
    headers.insert(
        header::SET_COOKIE,
        format_cookie(&req_headers, "vivian_oauth", &combined_state, 600)
            .parse()
            .unwrap(),
    );
    (headers, Redirect::to(&auth_url)).into_response()
}

fn clear_oauth_redirect(req_headers: &HeaderMap, target: &str) -> Response {
    let mut clear_headers = HeaderMap::new();
    clear_headers.insert(
        header::SET_COOKIE,
        format_cookie(req_headers, "vivian_oauth", "", 0)
            .parse()
            .unwrap(),
    );
    (clear_headers, Redirect::to(target)).into_response()
}

async fn auth_callback(
    State(state): State<WebState>,
    headers: HeaderMap,
    Query(query): Query<OAuthCallbackQuery>,
) -> impl IntoResponse {
    let Some(code) = query.code else {
        return clear_oauth_redirect(&headers, "/?error=oauth_cancelled");
    };
    let Some(state_param) = query.state else {
        return clear_oauth_redirect(&headers, "/?error=invalid_state");
    };

    let Some(cookie_state) = extract_cookie(&headers, "vivian_oauth") else {
        return clear_oauth_redirect(&headers, "/?error=oauth_csrf_mismatch");
    };
    let Some((raw_state, sig)) = state_param.split_once('.') else {
        return clear_oauth_redirect(&headers, "/?error=oauth_csrf_mismatch");
    };
    if !constant_time_eq(cookie_state, &state_param)
        || !verify_signature(&state.config.session_secret, raw_state, sig)
    {
        return clear_oauth_redirect(&headers, "/?error=oauth_csrf_mismatch");
    }

    let token_res = state
        .bot
        .http_client
        .post("https://discord.com/api/v10/oauth2/token")
        .form(&[
            ("client_id", state.config.client_id.as_str()),
            ("client_secret", state.config.client_secret.as_str()),
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", state.config.redirect_uri.as_str()),
        ])
        .send()
        .await;

    let Ok(resp) = token_res else {
        return clear_oauth_redirect(&headers, "/?error=oauth_exchange_failed");
    };
    if !resp.status().is_success() {
        return clear_oauth_redirect(&headers, "/?error=oauth_exchange_failed");
    }
    let Ok(tokens) = resp.json::<DiscordTokenResponse>().await else {
        return clear_oauth_redirect(&headers, "/?error=oauth_token_decode");
    };

    let user_res = state
        .bot
        .http_client
        .get("https://discord.com/api/v10/users/@me")
        .bearer_auth(&tokens.access_token)
        .send()
        .await;
    let Ok(user_resp) = user_res else {
        return clear_oauth_redirect(&headers, "/?error=discord_user_fetch");
    };
    if !user_resp.status().is_success() {
        return clear_oauth_redirect(&headers, "/?error=discord_user_fetch");
    }
    let Ok(me) = user_resp.json::<DiscordUserMe>().await else {
        return clear_oauth_redirect(&headers, "/?error=discord_user_decode");
    };

    let session = SessionCookiePayload {
        user_id: me.id,
        display_name: me.global_name.unwrap_or_else(|| me.username.clone()),
        username: me.username,
        access_token: tokens.access_token,
        csrf: hex::encode(uuid::Uuid::new_v4().as_bytes()),
        exp: Utc::now().timestamp() + 86_400 * 7,
    };

    let Some(cookie_val) = encode_session_cookie(&state.config.session_secret, &session) else {
        return clear_oauth_redirect(&headers, "/?error=session_encode");
    };

    let mut out_headers = HeaderMap::new();
    out_headers.append(
        header::SET_COOKIE,
        format_cookie(&headers, "vivian_sid", &cookie_val, 604_800)
            .parse()
            .unwrap(),
    );
    out_headers.append(
        header::SET_COOKIE,
        format_cookie(&headers, "vivian_oauth", "", 0)
            .parse()
            .unwrap(),
    );
    (out_headers, Redirect::to("/")).into_response()
}

async fn auth_logout(State(state): State<WebState>, headers: HeaderMap) -> impl IntoResponse {
    if let Some(session) = decode_session_cookie(&state.config.session_secret, &headers) {
        if !validate_csrf(&headers, &session) {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "Invalid CSRF token." })),
            )
                .into_response();
        }
    }
    let mut out_headers = HeaderMap::new();
    out_headers.insert(
        header::SET_COOKIE,
        format_cookie(&headers, "vivian_sid", "", 0)
            .parse()
            .unwrap(),
    );
    (out_headers, Json(json!({ "ok": true }))).into_response()
}

async fn user_can_manage_guild(state: &WebState, session: &SessionCookiePayload, guild_id: &str) -> bool {
    if !is_valid_snowflake(guild_id) {
        return false;
    }
    let resp = state
        .bot
        .http_client
        .get("https://discord.com/api/v10/users/@me/guilds")
        .bearer_auth(&session.access_token)
        .send()
        .await;
    let Ok(r) = resp else {
        return false;
    };
    if !r.status().is_success() {
        return false;
    }
    let Ok(list) = r.json::<Vec<DiscordPartialGuild>>().await else {
        return false;
    };
    list.into_iter().any(|g| {
        if g.id != guild_id {
            return false;
        }
        let bits = g.permissions.parse::<u64>().unwrap_or(0);
        (bits & 0x20) != 0 || (bits & 0x8) != 0
    })
}

async fn api_list_guilds(State(state): State<WebState>, headers: HeaderMap) -> impl IntoResponse {
    let Some(session) = decode_session_cookie(&state.config.session_secret, &headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Discord sign-in required." })),
        )
            .into_response();
    };

    let user_guilds = state
        .bot
        .http_client
        .get("https://discord.com/api/v10/users/@me/guilds")
        .bearer_auth(&session.access_token)
        .send()
        .await;
    let Ok(resp) = user_guilds else {
        return (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": "Failed to fetch Discord servers." })),
        )
            .into_response();
    };
    let Ok(parsed_user_guilds) = resp.json::<Vec<DiscordPartialGuild>>().await else {
        return (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": "Unable to decode Discord servers." })),
        )
            .into_response();
    };

    let bot_guild_ids: std::collections::HashSet<String> = {
        let http_guard = state.bot.serenity_http.read().await;
        if let Some(http) = http_guard.as_ref() {
            http.get_guilds(Some(GuildPagination::After(GuildId::new(1))), Some(200))
                .await
                .unwrap_or_default()
                .into_iter()
                .map(|g| g.id.to_string())
                .collect()
        } else {
            let db_guard = state.bot.db.read().await;
            db_guard.guilds.keys().cloned().collect()
        }
    };

    let manageable: Vec<Value> = parsed_user_guilds
        .into_iter()
        .filter(|g| {
            let bits = g.permissions.parse::<u64>().unwrap_or(0);
            let is_manager = (bits & 0x20) != 0 || (bits & 0x8) != 0;
            is_manager && bot_guild_ids.contains(&g.id)
        })
        .map(|g| {
            json!({
                "id": g.id,
                "name": g.name,
                "member_count": g.approximate_member_count.unwrap_or(0),
            })
        })
        .collect();

    Json(json!({ "guilds": manageable })).into_response()
}

async fn api_get_guild(
    State(state): State<WebState>,
    Path(guild_id): Path<String>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let Some(session) = decode_session_cookie(&state.config.session_secret, &headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Discord sign-in required." })),
        )
            .into_response();
    };
    if !is_valid_snowflake(&guild_id) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Invalid Discord server ID." })),
        )
            .into_response();
    }
    if !user_can_manage_guild(&state, &session, &guild_id).await {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Manage Server permission required." })),
        )
            .into_response();
    }

    let parsed_gid = guild_id.parse::<u64>().ok().map(GuildId::new);
    let mut guild_name = guild_id.clone();
    let mut member_count = 0_u64;
    let mut roles: Vec<DiscordRoleStub> = Vec::new();
    let mut channels: Vec<DiscordChannelStub> = Vec::new();

    if let Some(gid) = parsed_gid {
        if let Some(cache) = state.bot.serenity_cache.read().await.as_ref() {
            if let Some(cached) = cache.guild(gid) {
                guild_name = cached.name.clone();
                member_count = cached.member_count;
                roles = cached
                    .roles
                    .values()
                    .map(|r| DiscordRoleStub {
                        id: r.id.to_string(),
                        name: r.name.clone(),
                        managed: r.managed,
                    })
                    .collect();
                channels = cached
                    .channels
                    .values()
                    .filter_map(|c| {
                        let kind = match c.kind {
                            ChannelType::Text | ChannelType::News | ChannelType::Forum => "text",
                            ChannelType::Voice | ChannelType::Stage => "voice",
                            ChannelType::Category => "category",
                            _ => return None,
                        };
                        Some(DiscordChannelStub {
                            id: c.id.to_string(),
                            name: c.name.clone(),
                            kind: kind.to_string(),
                        })
                    })
                    .collect();
            }
        }
    }

    let mut guard = state.bot.db.write().await;
    let guild = guard.guilds.entry(guild_id.clone()).or_default();
    if guild_name != guild_id {
        guild.name = Some(guild_name.clone());
    } else if let Some(stored_name) = &guild.name {
        guild_name = stored_name.clone();
    }
    if member_count == 0 {
        member_count = guild.member_count.max(guild.stats.tracked_members);
    } else {
        guild.member_count = member_count;
    }

    Json(json!({
        "guild": { "id": guild_id, "name": guild_name, "member_count": member_count },
        "stats": guild.stats,
        "roles": roles,
        "channels": channels,
        "settings": guild.settings,
    }))
    .into_response()
}

async fn api_patch_guild_settings(
    State(state): State<WebState>,
    Path(guild_id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<PatchPayload>,
) -> impl IntoResponse {
    let Some(session) = decode_session_cookie(&state.config.session_secret, &headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Discord sign-in required." })),
        )
            .into_response();
    };
    if !validate_csrf(&headers, &session) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Invalid CSRF token." })),
        )
            .into_response();
    }
    if !user_can_manage_guild(&state, &session, &guild_id).await {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Manage Server permission required." })),
        )
            .into_response();
    }
    if body.patch.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "No settings changed." })),
        )
            .into_response();
    }
    if body.patch.len() > MAX_SETTINGS_PATCH_KEYS {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Save at most 30 changed settings at a time." })),
        )
            .into_response();
    }

    let change_count = body.patch.len();
    let (updated, guild_label): (GuildSettings, String) = {
        let mut guard = state.bot.db.write().await;
        let guild = guard.guilds.entry(guild_id.clone()).or_default();
        let mut merged =
            serde_json::to_value(&guild.settings).unwrap_or(Value::Object(Default::default()));
        if let Some(obj) = merged.as_object_mut() {
            for (k, v) in body.patch {
                if obj.contains_key(&k) {
                    obj.insert(k, v);
                } else {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(json!({ "error": format!("Unknown setting \"{k}\".") })),
                    )
                        .into_response();
                }
            }
        }
        match serde_json::from_value::<GuildSettings>(merged) {
            Ok(mut parsed) => {
                parsed.daily_reset_hour = parsed.daily_reset_hour.clamp(0, 23);
                parsed.antiraid_join_threshold = parsed.antiraid_join_threshold.max(1);
                parsed.moderate_newcomer_days = parsed.moderate_newcomer_days.clamp(0, 3650);
                let action_norm = parsed.moderate_newcomer_action.trim().to_lowercase();
                parsed.moderate_newcomer_action = if matches!(action_norm.as_str(), "log" | "jail" | "kick" | "ban") {
                    action_norm
                } else {
                    "jail".to_string()
                };
                parsed.jail_duration_minutes = parsed.jail_duration_minutes.max(1);
                parsed.voice_room_limit = parsed.voice_room_limit.clamp(0, 99);
                parsed.daily_reward_amount = parsed.daily_reward_amount.max(0);
                parsed.xp_cooldown_seconds = parsed.xp_cooldown_seconds.max(0);
                guild.settings = parsed.clone();
                (
                    parsed,
                    guild.name.clone().unwrap_or_else(|| guild_id.clone()),
                )
            }
            Err(err) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": format!("Invalid settings value: {err}") })),
                )
                    .into_response();
            }
        }
    };

    state
        .bot
        .push_audit_log(
            &guild_id,
            "settings_updated",
            &session.display_name,
            &guild_label,
            &format!("Updated {change_count} setting(s)"),
        )
        .await;
    Json(json!({ "settings": updated })).into_response()
}

async fn api_get_logs(
    State(state): State<WebState>,
    Path(guild_id): Path<String>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let Some(session) = decode_session_cookie(&state.config.session_secret, &headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Discord sign-in required." })),
        )
            .into_response();
    };
    if !user_can_manage_guild(&state, &session, &guild_id).await {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Manage Server permission required." })),
        )
            .into_response();
    }
    let guard = state.bot.db.read().await;
    let logs = guard
        .guilds
        .get(&guild_id)
        .map(|g| g.logs.clone())
        .unwrap_or_default();
    Json(json!({ "logs": logs })).into_response()
}

async fn api_get_music(
    State(state): State<WebState>,
    Path(guild_id): Path<String>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let Some(session) = decode_session_cookie(&state.config.session_secret, &headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Discord sign-in required." })),
        )
            .into_response();
    };
    if !user_can_manage_guild(&state, &session, &guild_id).await {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Manage Server permission required." })),
        )
            .into_response();
    }
    let guard = state.bot.music.read().await;
    let music = guard
        .get(&guild_id)
        .cloned()
        .unwrap_or_else(|| MusicState::empty(guild_id));
    Json(music).into_response()
}

async fn api_music_action(
    State(state): State<WebState>,
    Path(guild_id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<MusicActionPayload>,
) -> impl IntoResponse {
    let Some(session) = decode_session_cookie(&state.config.session_secret, &headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Discord sign-in required." })),
        )
            .into_response();
    };
    if !validate_csrf(&headers, &session) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Invalid CSRF token." })),
        )
            .into_response();
    }
    if !user_can_manage_guild(&state, &session, &guild_id).await {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Manage Server permission required." })),
        )
            .into_response();
    }
    let settings = state.bot.get_or_init_guild_settings(&guild_id).await;
    if !settings.music_queue_enabled {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Music queue is disabled in server settings." })),
        )
            .into_response();
    }

    let discord_gid = guild_id.parse::<u64>().ok().map(GuildId::new);

    match body.action.as_str() {
        "toggle_pause" => {
            let paused = {
                let mut map = state.bot.music.write().await;
                let entry = map
                    .entry(guild_id.clone())
                    .or_insert_with(|| MusicState::empty(&guild_id));
                if entry.current.is_some() {
                    entry.is_paused = !entry.is_paused;
                    entry.is_playing = !entry.is_paused;
                }
                entry.is_paused
            };
            let _ = state.bot.nodelink.set_paused(&guild_id, paused).await;
        }
        "skip" => {
            let (next_track, volume, should_leave) = {
                let mut map = state.bot.music.write().await;
                let entry = map
                    .entry(guild_id.clone())
                    .or_insert_with(|| MusicState::empty(&guild_id));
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
                let _ = state.bot.nodelink.play_track(&guild_id, &track, volume).await;
            } else if should_leave {
                if let Some(gid) = discord_gid {
                    let _ = state.bot.nodelink.leave_voice(gid).await;
                }
            } else {
                let _ = state.bot.nodelink.stop_track(&guild_id).await;
            }
        }
        "stop" => {
            state
                .bot
                .music
                .write()
                .await
                .insert(guild_id.clone(), MusicState::empty(&guild_id));
            if let Some(gid) = discord_gid {
                let _ = state.bot.nodelink.leave_voice(gid).await;
            }
        }
        "shuffle" => {
            let mut map = state.bot.music.write().await;
            if let Some(entry) = map.get_mut(&guild_id) {
                let mut rng = rand::thread_rng();
                entry.queue.shuffle(&mut rng);
            }
        }
        "toggle_247" => {
            let mut map = state.bot.music.write().await;
            let entry = map
                .entry(guild_id.clone())
                .or_insert_with(|| MusicState::empty(&guild_id));
            entry.stay_247 = !entry.stay_247;
        }
        "set_volume" => {
            let Some(vol) = body.volume else {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": "Volume must be between 0 and 200%." })),
                )
                    .into_response();
            };
            if !(0..=200).contains(&vol) {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": "Volume must be between 0 and 200%." })),
                )
                    .into_response();
            }
            let vol_u8 = vol as u8;
            {
                let mut map = state.bot.music.write().await;
                let entry = map
                    .entry(guild_id.clone())
                    .or_insert_with(|| MusicState::empty(&guild_id));
                entry.volume = vol_u8;
            }
            let _ = state.bot.nodelink.set_volume(&guild_id, vol_u8).await;
        }
        "set_loop" => {
            if let Some(mode) = body.loop_mode {
                let mut map = state.bot.music.write().await;
                let entry = map
                    .entry(guild_id.clone())
                    .or_insert_with(|| MusicState::empty(&guild_id));
                entry.loop_mode = mode;
            }
        }
        "enqueue" => {
            let raw_query = body.query.unwrap_or_default().trim().to_string();
            if raw_query.is_empty() || raw_query.chars().count() > 300 {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": "Enter a track name or URL (up to 300 characters)." })),
                )
                    .into_response();
            }
            {
                let map = state.bot.music.read().await;
                if let Some(entry) = map.get(&guild_id) {
                    if entry.queue.len() >= 100 {
                        return (
                            StatusCode::BAD_REQUEST,
                            Json(json!({ "error": "Queue limit reached (100 tracks)." })),
                        )
                            .into_response();
                    }
                }
            }
            let track = match resolve_track_metadata(
                &state.bot.nodelink,
                &raw_query,
                &session.display_name,
            )
            .await
            {
                Ok(t) => t,
                Err(err) => {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(json!({ "error": err.to_string() })),
                    )
                        .into_response();
                }
            };

            let started_now = {
                let mut map = state.bot.music.write().await;
                let entry = map
                    .entry(guild_id.clone())
                    .or_insert_with(|| MusicState::empty(&guild_id));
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
                if let Some(gid) = discord_gid {
                    if state.bot.nodelink.is_connected_in_guild(&guild_id).await {
                        let _ = start_playback(&state.bot, gid, &track).await;
                    }
                }
            }
        }
        "remove" => {
            if let Some(tid) = body.track_id {
                let mut map = state.bot.music.write().await;
                if let Some(entry) = map.get_mut(&guild_id) {
                    entry.queue.retain(|t| t.id != tid);
                }
            }
        }
        "clear" => {
            let mut map = state.bot.music.write().await;
            if let Some(entry) = map.get_mut(&guild_id) {
                entry.queue.clear();
            }
        }
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "Unknown music action." })),
            )
                .into_response();
        }
    }

    let snapshot = state
        .bot
        .music
        .read()
        .await
        .get(&guild_id)
        .cloned()
        .unwrap_or_else(|| MusicState::empty(guild_id));
    Json(snapshot).into_response()
}

async fn api_public_overview(State(state): State<WebState>) -> impl IntoResponse {
    let guard = state.bot.db.read().await;
    let music_guard = state.bot.music.read().await;
    let guilds_count = guard.guilds.len();
    let mut tracked_members = 0_u64;
    let mut total_messages = 0_u64;
    let mut total_commands = 0_u64;
    let mut public_profiles_count = 0_usize;

    for guild in guard.guilds.values() {
        tracked_members += guild.stats.tracked_members;
        total_messages += guild.stats.messages;
        total_commands += guild.stats.commands;
        if guild.settings.public_profiles_enabled {
            public_profiles_count += guild.members.values().filter(|m| m.public_profile).count();
        }
    }

    let active_music_sessions = music_guard
        .values()
        .filter(|m| m.is_playing || m.current.is_some())
        .count();

    Json(json!({
        "oauth_configured": !state.config.client_id.is_empty() && !state.config.client_secret.is_empty(),
        "redirect_uri": state.config.redirect_uri,
        "guilds_count": guilds_count,
        "tracked_members": tracked_members,
        "total_messages": total_messages,
        "total_commands": total_commands,
        "public_profiles_count": public_profiles_count,
        "active_music_sessions": active_music_sessions,
    }))
    .into_response()
}

async fn api_public_directory(State(state): State<WebState>) -> impl IntoResponse {
    let guard = state.bot.db.read().await;
    let mut profiles = Vec::new();
    for (gid, guild) in &guard.guilds {
        if !guild.settings.public_profiles_enabled {
            continue;
        }
        let gname = guild.name.clone().unwrap_or_else(|| gid.clone());
        for member in guild.members.values() {
            if !member.public_profile {
                continue;
            }
            profiles.push(json!({
                "guild_id": gid,
                "guild_name": gname,
                "member_id": member.id,
                "display_name": member.display_name,
                "level": member.level,
                "avatar_url": member.avatar_url,
            }));
        }
    }
    Json(json!({ "profiles": profiles })).into_response()
}

async fn api_public_profile(
    State(state): State<WebState>,
    Path((guild_id, member_id)): Path<(String, String)>,
) -> impl IntoResponse {
    let guard = state.bot.db.read().await;
    let Some(guild) = guard.guilds.get(&guild_id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Server not found." })),
        )
            .into_response();
    };
    if !guild.settings.public_profiles_enabled {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Public profiles are disabled on this server." })),
        )
            .into_response();
    }
    let Some(member) = guild.members.get(&member_id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "No public profile was found for this member ID." })),
        )
            .into_response();
    };
    if !member.public_profile {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "This member has not published their public profile." })),
        )
            .into_response();
    }

    let guild_name = guild.name.clone().unwrap_or_else(|| guild_id.clone());
    let payload = PublicProfileResponse {
        id: &member.id,
        display_name: &member.display_name,
        avatar_url: &member.avatar_url,
        guild: json!({ "id": guild_id, "name": guild_name }),
        mood: &member.mood,
        status_text: &member.status_text,
        level: member.level,
        messages: member.messages,
        total_xp: member.total_xp,
        friend_count: member.friends.len(),
        xp_into: member.xp_into,
        xp_required: member.xp_required.max(1),
        badges: &member.badges,
        economy: json!({
            "balance": member.balance,
            "currency_name": guild.settings.currency_name,
        }),
        relationship: &member.relationship,
        friends: &member.friends,
        wall: &member.wall,
    };

    Json(payload).into_response()
}

async fn api_wall_post(
    State(state): State<WebState>,
    Path((guild_id, member_id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<WallPostInput>,
) -> impl IntoResponse {
    let Some(session) = decode_session_cookie(&state.config.session_secret, &headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Sign in with Discord to post on walls." })),
        )
            .into_response();
    };
    if !validate_csrf(&headers, &session) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Invalid CSRF token." })),
        )
            .into_response();
    }
    let text = body.text.trim().to_string();
    if text.is_empty() || text.len() > 500 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Wall message must be 1–500 characters." })),
        )
            .into_response();
    }

    {
        let mut guard = state.bot.db.write().await;
        let Some(guild) = guard.guilds.get_mut(&guild_id) else {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "Server not found." })),
            )
                .into_response();
        };
        if !guild.settings.public_profiles_enabled {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "Public profiles are disabled on this server." })),
            )
                .into_response();
        }
        let Some(member) = guild.members.get_mut(&member_id) else {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "Profile not found." })),
            )
                .into_response();
        };
        if !member.public_profile {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "This member has not published their public profile." })),
            )
                .into_response();
        }
        member.wall.insert(
            0,
            WallPost {
                id: uuid::Uuid::new_v4().to_string(),
                author: MemberStub {
                    id: session.user_id,
                    display_name: session.display_name,
                },
                text,
                likes: 0,
                liked_by: Vec::new(),
                created_at: Utc::now(),
                comments: Vec::new(),
            },
        );
        member.wall.truncate(30);
    }
    let _ = state.bot.persist().await;
    api_public_profile(State(state), Path((guild_id, member_id)))
        .await
        .into_response()
}

async fn api_wall_like(
    State(state): State<WebState>,
    Path((guild_id, member_id, post_id)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let Some(session) = decode_session_cookie(&state.config.session_secret, &headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Sign in with Discord to like posts." })),
        )
            .into_response();
    };
    if !validate_csrf(&headers, &session) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Invalid CSRF token." })),
        )
            .into_response();
    }
    {
        let mut guard = state.bot.db.write().await;
        let Some(guild) = guard.guilds.get_mut(&guild_id) else {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "Server not found." })),
            )
                .into_response();
        };
        if !guild.settings.public_profiles_enabled {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "Public profiles are disabled on this server." })),
            )
                .into_response();
        }
        let Some(member) = guild.members.get_mut(&member_id) else {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "Profile not found." })),
            )
                .into_response();
        };
        if !member.public_profile {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "This member has not published their public profile." })),
            )
                .into_response();
        }
        let Some(post) = member.wall.iter_mut().find(|p| p.id == post_id) else {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "Wall post not found." })),
            )
                .into_response();
        };
        if let Some(pos) = post.liked_by.iter().position(|u| u == &session.user_id) {
            post.liked_by.remove(pos);
            post.likes = post.likes.saturating_sub(1);
        } else {
            post.liked_by.push(session.user_id);
            post.likes += 1;
        }
    }
    let _ = state.bot.persist().await;
    api_public_profile(State(state), Path((guild_id, member_id)))
        .await
        .into_response()
}

async fn api_update_own_profile(
    State(state): State<WebState>,
    Path((guild_id, member_id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(body): Json<ProfileUpdateInput>,
) -> impl IntoResponse {
    if !is_valid_snowflake(&guild_id) || !is_valid_snowflake(&member_id) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Invalid Discord server or member ID." })),
        )
            .into_response();
    }
    let Some(session) = decode_session_cookie(&state.config.session_secret, &headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Discord sign-in required." })),
        )
            .into_response();
    };
    if !validate_csrf(&headers, &session) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Invalid CSRF token." })),
        )
            .into_response();
    }
    if session.user_id != member_id {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "You can only edit your own profile." })),
        )
            .into_response();
    }
    let still_public = {
        let mut guard = state.bot.db.write().await;
        let Some(guild) = guard.guilds.get_mut(&guild_id) else {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "Server not found." })),
            )
                .into_response();
        };
        if !guild.settings.public_profiles_enabled {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "Public profiles are disabled on this server." })),
            )
                .into_response();
        }
        let member = guild
            .members
            .entry(member_id.clone())
            .or_insert_with(|| MemberRecord {
                id: member_id.clone(),
                display_name: session.display_name.clone(),
                public_profile: true,
                level: 1,
                xp_required: 150,
                ..Default::default()
            });
        if let Some(pub_flag) = body.public_profile {
            member.public_profile = pub_flag;
        }
        if let Some(mood) = body.mood {
            let trimmed = mood.trim().to_string();
            if trimmed.chars().count() > 60 {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": "Mood must be 60 characters or fewer." })),
                )
                    .into_response();
            }
            member.mood = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            };
        }
        if let Some(status_text) = body.status_text {
            let trimmed = status_text.trim().to_string();
            if trimmed.chars().count() > 200 {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": "Status text must be 200 characters or fewer." })),
                )
                    .into_response();
            }
            member.status_text = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            };
        }
        member.public_profile
    };
    let _ = state.bot.persist().await;
    if !still_public {
        return Json(json!({ "ok": true, "public_profile": false })).into_response();
    }
    api_public_profile(State(state), Path((guild_id, member_id)))
        .await
        .into_response()
}

pub fn build_router(state: WebState) -> Router {
    let dist = state.config.frontend_dist_dir.clone();
    let index_html = dist.join("index.html");

    Router::new()
        .route("/api/health", get(api_health))
        .route("/tts/:id", get(api_tts_clip))
        .route("/api/session", get(api_session))
        .route("/auth/login", get(auth_login_get))
        .route("/auth/callback", get(auth_callback))
        .route("/auth/logout", post(auth_logout))
        .route("/api/guilds", get(api_list_guilds))
        .route("/api/guilds/:id", get(api_get_guild))
        .route("/api/guilds/:id/settings", post(api_patch_guild_settings))
        .route("/api/guilds/:id/logs", get(api_get_logs))
        .route("/api/guilds/:id/music", get(api_get_music))
        .route("/api/guilds/:id/music/action", post(api_music_action))
        .route("/api/public/overview", get(api_public_overview))
        .route("/api/public/directory", get(api_public_directory))
        .route(
            "/api/public/guilds/:guild_id/members/:member_id",
            get(api_public_profile),
        )
        .route(
            "/api/public/guilds/:guild_id/members/:member_id/wall",
            post(api_wall_post),
        )
        .route(
            "/api/public/guilds/:guild_id/members/:member_id/wall/:post_id/like",
            post(api_wall_like),
        )
        .route(
            "/api/public/guilds/:guild_id/members/:member_id/profile",
            post(api_update_own_profile),
        )
        .fallback_service(ServeDir::new(dist).not_found_service(ServeFile::new(index_html)))
        .with_state(state)
}

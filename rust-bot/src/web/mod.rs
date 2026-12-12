use crate::config::AppConfig;
use crate::models::{GuildSettings, MusicState, MAX_SETTINGS_PATCH_KEYS};
use crate::store::BotState;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Json};
use axum::routing::{get, post};
use axum::Router;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tower_http::services::{ServeDir, ServeFile};

#[derive(Clone)]
pub struct WebState {
    pub bot: BotState,
    pub config: AppConfig,
}

#[derive(Deserialize)]
pub struct PatchPayload {
    pub patch: serde_json::Map<String, Value>,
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
    relationship: &'a Option<crate::models::MemberStub>,
    friends: &'a Vec<crate::models::MemberStub>,
    wall: &'a Vec<crate::models::WallPost>,
}

async fn api_health() -> impl IntoResponse {
    Json(json!({ "ok": true, "runtime": "rust" }))
}

async fn api_get_guild(
    State(state): State<WebState>,
    Path(guild_id): Path<String>,
) -> impl IntoResponse {
    let guard = state.bot.db.read().await;
    let Some(guild) = guard.guilds.get(&guild_id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Server not found." })),
        )
            .into_response();
    };
    Json(json!({
        "guild": { "id": guild_id, "name": guild_id, "member_count": guild.stats.tracked_members },
        "stats": guild.stats,
        "settings": guild.settings,
        "logs": guild.logs,
    }))
    .into_response()
}

async fn api_patch_guild_settings(
    State(state): State<WebState>,
    Path(guild_id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<PatchPayload>,
) -> impl IntoResponse {
    if headers.get("x-csrf-token").is_none() {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "Missing CSRF token." })),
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

    let updated: GuildSettings = {
        let mut guard = state.bot.db.write().await;
        let guild = guard.guilds.entry(guild_id).or_default();
        let mut merged = serde_json::to_value(&guild.settings).unwrap_or(Value::Object(Default::default()));
        if let Some(obj) = merged.as_object_mut() {
            for (k, v) in body.patch {
                if obj.contains_key(&k) {
                    obj.insert(k, v);
                }
            }
        }
        match serde_json::from_value::<GuildSettings>(merged) {
            Ok(parsed) => {
                guild.settings = parsed.clone();
                parsed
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

    let _ = state.bot.persist().await;
    Json(json!({ "settings": updated })).into_response()
}

async fn api_get_music(
    State(state): State<WebState>,
    Path(guild_id): Path<String>,
) -> impl IntoResponse {
    let guard = state.bot.music.read().await;
    let music = guard
        .get(&guild_id)
        .cloned()
        .unwrap_or_else(|| MusicState::empty(guild_id));
    Json(music)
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

    let payload = PublicProfileResponse {
        id: &member.id,
        display_name: &member.display_name,
        avatar_url: &member.avatar_url,
        guild: json!({ "id": guild_id, "name": guild_id }),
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

pub fn build_router(state: WebState) -> Router {
    let dist = state.config.frontend_dist_dir.clone();
    let index_html = dist.join("index.html");

    Router::new()
        .route("/api/health", get(api_health))
        .route("/api/guilds/:id", get(api_get_guild))
        .route("/api/guilds/:id/settings", post(api_patch_guild_settings))
        .route("/api/guilds/:id/music", get(api_get_music))
        .route(
            "/api/public/guilds/:guild_id/members/:member_id",
            get(api_public_profile),
        )
        .fallback_service(ServeDir::new(dist).not_found_service(ServeFile::new(index_html)))
        .with_state(state)
}

use crate::models::{
    AuditLogEntry, GuildDataStore, GuildSettings, MemberRecord, MusicState, PersistentDatabase,
};
use anyhow::Result;
use chrono::Utc;
use poise::serenity_prelude::{Cache, Http};
use songbird::tracks::TrackHandle;
use songbird::Songbird;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::fs;
use tokio::sync::RwLock;

#[derive(Clone)]
pub struct BotState {
    pub db: Arc<RwLock<PersistentDatabase>>,
    pub music: Arc<RwLock<HashMap<String, MusicState>>>,
    pub track_handles: Arc<RwLock<HashMap<String, TrackHandle>>>,
    pub join_windows: Arc<RwLock<HashMap<String, VecDeque<i64>>>>,
    pub msg_dedup: Arc<RwLock<HashMap<String, VecDeque<(i64, String)>>>>,
    pub data_file: PathBuf,
    pub http_client: reqwest::Client,
    pub serenity_http: Arc<RwLock<Option<Arc<Http>>>>,
    pub serenity_cache: Arc<RwLock<Option<Arc<Cache>>>>,
    pub songbird: Arc<RwLock<Option<Arc<Songbird>>>>,
}

impl BotState {
    pub async fn load(data_dir: &PathBuf) -> Result<Self> {
        fs::create_dir_all(data_dir).await?;
        let data_file = data_dir.join("vivian_state.json");
        let db = if data_file.exists() {
            let raw = fs::read_to_string(&data_file).await?;
            serde_json::from_str::<PersistentDatabase>(&raw).unwrap_or_default()
        } else {
            PersistentDatabase::default()
        };

        Ok(Self {
            db: Arc::new(RwLock::new(db)),
            music: Arc::new(RwLock::new(HashMap::new())),
            track_handles: Arc::new(RwLock::new(HashMap::new())),
            join_windows: Arc::new(RwLock::new(HashMap::new())),
            msg_dedup: Arc::new(RwLock::new(HashMap::new())),
            data_file,
            http_client: reqwest::Client::new(),
            serenity_http: Arc::new(RwLock::new(None)),
            serenity_cache: Arc::new(RwLock::new(None)),
            songbird: Arc::new(RwLock::new(None)),
        })
    }

    pub async fn attach_discord_handles(
        &self,
        http: Arc<Http>,
        cache: Arc<Cache>,
        songbird: Option<Arc<Songbird>>,
    ) {
        *self.serenity_http.write().await = Some(http);
        *self.serenity_cache.write().await = Some(cache);
        *self.songbird.write().await = songbird;
    }

    pub async fn persist(&self) -> Result<()> {
        let snapshot = {
            let guard = self.db.read().await;
            serde_json::to_string_pretty(&*guard)?
        };
        let tmp = self.data_file.with_extension("json.tmp");
        fs::write(&tmp, snapshot).await?;
        fs::rename(&tmp, &self.data_file).await?;
        Ok(())
    }

    pub async fn get_or_init_guild_settings(&self, guild_id: &str) -> GuildSettings {
        let mut guard = self.db.write().await;
        let entry = guard
            .guilds
            .entry(guild_id.to_string())
            .or_insert_with(GuildDataStore::default);
        entry.settings.clone()
    }

    pub async fn increment_commands(&self, guild_id: &str) {
        let mut guard = self.db.write().await;
        let guild = guard
            .guilds
            .entry(guild_id.to_string())
            .or_insert_with(GuildDataStore::default);
        guild.stats.commands += 1;
    }

    pub async fn push_audit_log(
        &self,
        guild_id: &str,
        action: &str,
        actor_name: &str,
        target_name: &str,
        reason: &str,
    ) {
        {
            let mut guard = self.db.write().await;
            let guild = guard
                .guilds
                .entry(guild_id.to_string())
                .or_insert_with(GuildDataStore::default);
            guild.logs.insert(
                0,
                AuditLogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    action: action.to_string(),
                    actor_name: actor_name.to_string(),
                    target_name: target_name.to_string(),
                    reason: reason.to_string(),
                    created_at: Utc::now(),
                },
            );
            guild.logs.truncate(100);
        }
        let _ = self.persist().await;
    }

    pub async fn award_message_xp(
        &self,
        guild_id: &str,
        user_id: &str,
        display_name: &str,
        avatar_url: Option<String>,
    ) -> Option<u32> {
        let now = Utc::now();
        let mut leveled_up = None;

        {
            let mut guard = self.db.write().await;
            let guild = guard
                .guilds
                .entry(guild_id.to_string())
                .or_insert_with(GuildDataStore::default);
            guild.stats.messages += 1;

            if !guild.settings.leveling_enabled {
                return None;
            }

            let cooldown = guild.settings.xp_cooldown_seconds.max(5);
            let is_new = !guild.members.contains_key(user_id);
            let member = guild
                .members
                .entry(user_id.to_string())
                .or_insert_with(|| MemberRecord {
                    id: user_id.to_string(),
                    display_name: display_name.to_string(),
                    avatar_url: avatar_url.clone(),
                    public_profile: true,
                    level: 1,
                    xp_required: 150,
                    ..Default::default()
                });

            if is_new {
                guild.stats.tracked_members += 1;
            }

            member.display_name = display_name.to_string();
            if avatar_url.is_some() {
                member.avatar_url = avatar_url;
            }
            member.messages += 1;

            let can_gain = member
                .last_xp_at
                .map(|ts| (now - ts).num_seconds() >= cooldown)
                .unwrap_or(true);

            if can_gain {
                member.last_xp_at = Some(now);
                let gain = 15_u64 + (rand::random::<u64>() % 11);
                member.total_xp += gain;
                member.xp_into += gain;

                while member.xp_into >= member.xp_required.max(100) {
                    member.xp_into -= member.xp_required.max(100);
                    member.level += 1;
                    member.xp_required = 150 + u64::from(member.level) * 65;
                    leveled_up = Some(member.level);
                }
            }
        }

        let _ = self.persist().await;
        leveled_up
    }
}

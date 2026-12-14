use crate::models::{
    AuditLogEntry, GuildDataStore, GuildSettings, MemberRecord, MusicState, PersistentDatabase,
};
use crate::music::NodeLinkManager;
use anyhow::Result;
use chrono::Utc;
use poise::serenity_prelude::{Cache, Http};
use rusqlite::{params, Connection};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::fs;
use tokio::sync::RwLock;

#[derive(Clone)]
pub struct BotState {
    pub db: Arc<RwLock<PersistentDatabase>>,
    pub sqlite_conn: Arc<Mutex<Connection>>,
    pub music: Arc<RwLock<HashMap<String, MusicState>>>,
    pub join_windows: Arc<RwLock<HashMap<String, VecDeque<i64>>>>,
    pub msg_dedup: Arc<RwLock<HashMap<String, VecDeque<(i64, String)>>>>,
    pub ai_history: Arc<RwLock<HashMap<String, Vec<(String, String)>>>>,
    pub http_client: reqwest::Client,
    pub serenity_http: Arc<RwLock<Option<Arc<Http>>>>,
    pub serenity_cache: Arc<RwLock<Option<Arc<Cache>>>>,
    pub nodelink: Arc<NodeLinkManager>,
    pub tts_clips: Arc<RwLock<HashMap<String, Vec<u8>>>>,
}

impl BotState {
    pub async fn load(data_dir: &PathBuf, nodelink: Arc<NodeLinkManager>) -> Result<Self> {
        fs::create_dir_all(data_dir).await?;
        let db_path = data_dir.join("vivian.db");
        let legacy_file = data_dir.join("vivian_state.json");

        let legacy_raw = if legacy_file.exists() {
            fs::read_to_string(&legacy_file).await.ok()
        } else {
            None
        };

        let (conn, db) = tokio::task::spawn_blocking(move || -> Result<(Connection, PersistentDatabase)> {
            let conn = Connection::open(&db_path)?;
            conn.execute_batch(
                "PRAGMA journal_mode=WAL;
                 PRAGMA synchronous=NORMAL;
                 CREATE TABLE IF NOT EXISTS guild_records (
                     guild_id TEXT PRIMARY KEY,
                     payload TEXT NOT NULL,
                     updated_at TEXT NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS qa_entries (
                     id INTEGER PRIMARY KEY AUTOINCREMENT,
                     guild_id TEXT NOT NULL,
                     question TEXT NOT NULL,
                     answer TEXT NOT NULL,
                     author_name TEXT NOT NULL,
                     created_at TEXT NOT NULL
                 );",
            )?;

            let mut loaded = PersistentDatabase::default();
            {
                let mut stmt = conn.prepare("SELECT guild_id, payload FROM guild_records")?;
                let rows = stmt.query_map([], |row| {
                    let gid: String = row.get(0)?;
                    let payload: String = row.get(1)?;
                    Ok((gid, payload))
                })?;
                for row_res in rows {
                    if let Ok((gid, payload)) = row_res {
                        if let Ok(guild_store) = serde_json::from_str::<GuildDataStore>(&payload) {
                            loaded.guilds.insert(gid, guild_store);
                        }
                    }
                }
            }

            if loaded.guilds.is_empty() {
                if let Some(raw) = legacy_raw {
                    if let Ok(legacy_db) = serde_json::from_str::<PersistentDatabase>(&raw) {
                        let now_str = Utc::now().to_rfc3339();
                        for (gid, guild_store) in &legacy_db.guilds {
                            if let Ok(payload) = serde_json::to_string(guild_store) {
                                let _ = conn.execute(
                                    "INSERT INTO guild_records (guild_id, payload, updated_at)
                                     VALUES (?1, ?2, ?3)
                                     ON CONFLICT(guild_id) DO UPDATE SET
                                     payload = excluded.payload,
                                     updated_at = excluded.updated_at",
                                    params![gid, payload, now_str],
                                );
                            }
                        }
                        loaded = legacy_db;
                    }
                }
            }

            Ok((conn, loaded))
        })
        .await??;

        tracing::info!(
            "SQLite database ready ({} guild records loaded)",
            db.guilds.len()
        );

        Ok(Self {
            db: Arc::new(RwLock::new(db)),
            sqlite_conn: Arc::new(Mutex::new(conn)),
            music: Arc::new(RwLock::new(HashMap::new())),
            join_windows: Arc::new(RwLock::new(HashMap::new())),
            msg_dedup: Arc::new(RwLock::new(HashMap::new())),
            ai_history: Arc::new(RwLock::new(HashMap::new())),
            http_client: reqwest::Client::new(),
            serenity_http: Arc::new(RwLock::new(None)),
            serenity_cache: Arc::new(RwLock::new(None)),
            nodelink,
            tts_clips: Arc::new(RwLock::new(HashMap::new())),
        })
    }

    pub async fn attach_discord_handles(&self, http: Arc<Http>, cache: Arc<Cache>) {
        *self.serenity_http.write().await = Some(http);
        *self.serenity_cache.write().await = Some(cache);
    }

    pub async fn persist(&self) -> Result<()> {
        let entries: Vec<(String, String)> = {
            let guard = self.db.read().await;
            guard
                .guilds
                .iter()
                .filter_map(|(gid, store)| {
                    serde_json::to_string(store).ok().map(|s| (gid.clone(), s))
                })
                .collect()
        };

        let conn_arc = Arc::clone(&self.sqlite_conn);
        let now_str = Utc::now().to_rfc3339();
        tokio::task::spawn_blocking(move || -> Result<()> {
            let mut conn = conn_arc
                .lock()
                .map_err(|_| anyhow::anyhow!("SQLite mutex poisoned"))?;
            let tx = conn.transaction()?;
            {
                let mut stmt = tx.prepare(
                    "INSERT INTO guild_records (guild_id, payload, updated_at)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT(guild_id) DO UPDATE SET
                     payload = excluded.payload,
                     updated_at = excluded.updated_at",
                )?;
                for (gid, payload) in entries {
                    stmt.execute(params![gid, payload, now_str])?;
                }
            }
            tx.commit()?;
            Ok(())
        })
        .await??;
        Ok(())
    }

    pub async fn record_qa_entry(
        &self,
        guild_id: &str,
        question: &str,
        answer: &str,
        author_name: &str,
    ) {
        let conn_arc = Arc::clone(&self.sqlite_conn);
        let gid = guild_id.to_string();
        let q = question.to_string();
        let a = answer.to_string();
        let author = author_name.to_string();
        let now_str = Utc::now().to_rfc3339();
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(conn) = conn_arc.lock() {
                let _ = conn.execute(
                    "INSERT INTO qa_entries (guild_id, question, answer, author_name, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![gid, q, a, author, now_str],
                );
            }
        })
        .await;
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

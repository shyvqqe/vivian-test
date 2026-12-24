use crate::models::{
    AuditLogEntry, BackupSnapshot, BackupSummary, GuildDataStore, GuildSettings, MemberRecord,
    MusicState, PersistentDatabase, ThreatRecord,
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
    pub nuke_windows: Arc<RwLock<HashMap<String, VecDeque<i64>>>>,
    pub msg_dedup: Arc<RwLock<HashMap<String, VecDeque<(i64, String)>>>>,
    pub ai_history: Arc<RwLock<HashMap<String, Vec<(String, String)>>>>,
    pub vt_cache: Arc<RwLock<HashMap<String, (i64, bool, u64, u64, String)>>>,
    pub http_client: reqwest::Client,
    pub serenity_http: Arc<RwLock<Option<Arc<Http>>>>,
    pub serenity_cache: Arc<RwLock<Option<Arc<Cache>>>>,
    pub nodelink: Arc<NodeLinkManager>,
    pub tts_clips: Arc<RwLock<HashMap<String, Vec<u8>>>>,
    pub temp_voice_rooms: Arc<RwLock<HashMap<String, (String, String)>>>,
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
                 );
                 CREATE TABLE IF NOT EXISTS threat_intel (
                     entity_key TEXT PRIMARY KEY,
                     bot_id TEXT,
                     bot_name TEXT NOT NULL,
                     verdict TEXT NOT NULL,
                     risk_score INTEGER NOT NULL,
                     summary TEXT NOT NULL,
                     sources_json TEXT NOT NULL,
                     updated_at TEXT NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS server_backups (
                     backup_id TEXT PRIMARY KEY,
                     guild_id TEXT NOT NULL,
                     name TEXT NOT NULL,
                     creator_name TEXT NOT NULL,
                     payload TEXT NOT NULL,
                     created_at TEXT NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS temp_voice_rooms (
                     channel_id TEXT PRIMARY KEY,
                     guild_id TEXT NOT NULL,
                     owner_id TEXT NOT NULL,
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

            let mut loaded_rooms: HashMap<String, (String, String)> = HashMap::new();
            {
                let mut stmt = conn.prepare("SELECT channel_id, guild_id, owner_id FROM temp_voice_rooms")?;
                let rows = stmt.query_map([], |row| {
                    let ch_id: String = row.get(0)?;
                    let gid: String = row.get(1)?;
                    let uid: String = row.get(2)?;
                    Ok((ch_id, gid, uid))
                })?;
                for row_res in rows {
                    if let Ok((ch_id, gid, uid)) = row_res {
                        loaded_rooms.insert(ch_id, (gid, uid));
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

            Ok((conn, loaded, loaded_rooms))
        })
        .await??;

        let (conn, db, loaded_rooms) = (conn.0, conn.1, conn.2);

        tracing::info!(
            "SQLite database ready ({} guild records loaded)",
            db.guilds.len()
        );

        Ok(Self {
            db: Arc::new(RwLock::new(db)),
            sqlite_conn: Arc::new(Mutex::new(conn)),
            music: Arc::new(RwLock::new(HashMap::new())),
            join_windows: Arc::new(RwLock::new(HashMap::new())),
            nuke_windows: Arc::new(RwLock::new(HashMap::new())),
            msg_dedup: Arc::new(RwLock::new(HashMap::new())),
            ai_history: Arc::new(RwLock::new(HashMap::new())),
            vt_cache: Arc::new(RwLock::new(HashMap::new())),
            http_client: reqwest::Client::new(),
            serenity_http: Arc::new(RwLock::new(None)),
            serenity_cache: Arc::new(RwLock::new(None)),
            nodelink,
            tts_clips: Arc::new(RwLock::new(HashMap::new())),
            temp_voice_rooms: Arc::new(RwLock::new(loaded_rooms)),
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

    pub async fn get_threat_intel(&self, bot_id: Option<&str>, bot_name: &str) -> Option<ThreatRecord> {
        let conn_arc = Arc::clone(&self.sqlite_conn);
        let id_key = bot_id.map(|id| format!("id:{id}"));
        let clean_name = bot_name.trim().to_lowercase();
        let name_key = if clean_name.is_empty() {
            None
        } else {
            Some(format!("name:{clean_name}"))
        };

        tokio::task::spawn_blocking(move || -> Option<ThreatRecord> {
            let conn = conn_arc.lock().ok()?;
            for key_opt in [&id_key, &name_key] {
                let Some(key) = key_opt else { continue };
                let mut stmt = conn
                    .prepare(
                        "SELECT entity_key, bot_id, bot_name, verdict, risk_score, summary, sources_json, updated_at
                         FROM threat_intel WHERE entity_key = ?1 LIMIT 1",
                    )
                    .ok()?;
                let row = stmt.query_row(params![key], |r| {
                    let sources_raw: String = r.get(6)?;
                    let sources: Vec<String> = serde_json::from_str(&sources_raw).unwrap_or_default();
                    Ok(ThreatRecord {
                        entity_key: r.get(0)?,
                        bot_id: r.get(1)?,
                        bot_name: r.get(2)?,
                        verdict: r.get(3)?,
                        risk_score: r.get(4)?,
                        summary: r.get(5)?,
                        sources,
                        updated_at: r.get(7)?,
                    })
                });
                if let Ok(found) = row {
                    return Some(found);
                }
            }
            None
        })
        .await
        .ok()
        .flatten()
    }

    pub async fn upsert_threat_intel(&self, record: &ThreatRecord) {
        let conn_arc = Arc::clone(&self.sqlite_conn);
        let rec = record.clone();
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(conn) = conn_arc.lock() {
                let sources_json = serde_json::to_string(&rec.sources).unwrap_or_else(|_| "[]".to_string());
                let _ = conn.execute(
                    "INSERT INTO threat_intel (entity_key, bot_id, bot_name, verdict, risk_score, summary, sources_json, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                     ON CONFLICT(entity_key) DO UPDATE SET
                     bot_id = COALESCE(excluded.bot_id, threat_intel.bot_id),
                     bot_name = excluded.bot_name,
                     verdict = excluded.verdict,
                     risk_score = excluded.risk_score,
                     summary = excluded.summary,
                     sources_json = excluded.sources_json,
                     updated_at = excluded.updated_at",
                    params![
                        rec.entity_key,
                        rec.bot_id,
                        rec.bot_name,
                        rec.verdict,
                        rec.risk_score,
                        rec.summary,
                        sources_json,
                        rec.updated_at
                    ],
                );
            }
        })
        .await;
    }

    pub async fn list_threat_intel(&self, verdict: &str, limit: usize) -> Vec<ThreatRecord> {
        let conn_arc = Arc::clone(&self.sqlite_conn);
        let v = verdict.to_string();
        let lim = limit.clamp(1, 50) as i64;
        tokio::task::spawn_blocking(move || -> Vec<ThreatRecord> {
            let Ok(conn) = conn_arc.lock() else {
                return Vec::new();
            };
            let Ok(mut stmt) = conn.prepare(
                "SELECT entity_key, bot_id, bot_name, verdict, risk_score, summary, sources_json, updated_at
                 FROM threat_intel WHERE verdict = ?1 ORDER BY updated_at DESC LIMIT ?2",
            ) else {
                return Vec::new();
            };
            let Ok(rows) = stmt.query_map(params![v, lim], |r| {
                let sources_raw: String = r.get(6)?;
                let sources: Vec<String> = serde_json::from_str(&sources_raw).unwrap_or_default();
                Ok(ThreatRecord {
                    entity_key: r.get(0)?,
                    bot_id: r.get(1)?,
                    bot_name: r.get(2)?,
                    verdict: r.get(3)?,
                    risk_score: r.get(4)?,
                    summary: r.get(5)?,
                    sources,
                    updated_at: r.get(7)?,
                })
            }) else {
                return Vec::new();
            };
            rows.filter_map(|r| r.ok()).collect()
        })
        .await
        .unwrap_or_default()
    }

    pub async fn save_guild_backup(
        &self,
        guild_id: &str,
        name: &str,
        creator_name: &str,
        snapshot: &BackupSnapshot,
    ) -> Result<BackupSummary> {
        let conn_arc = Arc::clone(&self.sqlite_conn);
        let backup_id = uuid::Uuid::new_v4()
            .simple()
            .to_string()
            .chars()
            .take(8)
            .collect::<String>();
        let gid = guild_id.to_string();
        let bname = name.to_string();
        let cname = creator_name.to_string();
        let now_str = Utc::now().to_rfc3339();
        let role_count = snapshot.roles.len();
        let channel_count = snapshot.categories.len() + snapshot.channels.len();
        let payload = serde_json::to_string(snapshot)?;
        let bid_clone = backup_id.clone();
        let gid_clone = gid.clone();
        let bname_clone = bname.clone();
        let cname_clone = cname.clone();
        let created_clone = now_str.clone();

        tokio::task::spawn_blocking(move || -> Result<()> {
            let conn = conn_arc
                .lock()
                .map_err(|_| anyhow::anyhow!("SQLite mutex poisoned"))?;
            conn.execute(
                "INSERT INTO server_backups (backup_id, guild_id, name, creator_name, payload, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![bid_clone, gid_clone, bname_clone, cname_clone, payload, created_clone],
            )?;
            Ok(())
        })
        .await??;

        Ok(BackupSummary {
            backup_id,
            guild_id: gid,
            name: bname,
            creator_name: cname,
            created_at: now_str,
            role_count,
            channel_count,
        })
    }

    pub async fn list_guild_backups(&self, guild_id: &str) -> Vec<BackupSummary> {
        let conn_arc = Arc::clone(&self.sqlite_conn);
        let gid = guild_id.to_string();
        tokio::task::spawn_blocking(move || -> Vec<BackupSummary> {
            let Ok(conn) = conn_arc.lock() else {
                return Vec::new();
            };
            let Ok(mut stmt) = conn.prepare(
                "SELECT backup_id, guild_id, name, creator_name, payload, created_at
                 FROM server_backups WHERE guild_id = ?1 ORDER BY created_at DESC LIMIT 25",
            ) else {
                return Vec::new();
            };
            let Ok(rows) = stmt.query_map(params![gid], |r| {
                let payload_raw: String = r.get(4)?;
                let snap: Option<BackupSnapshot> = serde_json::from_str(&payload_raw).ok();
                let (role_count, channel_count) = snap
                    .map(|s| (s.roles.len(), s.categories.len() + s.channels.len()))
                    .unwrap_or((0, 0));
                Ok(BackupSummary {
                    backup_id: r.get(0)?,
                    guild_id: r.get(1)?,
                    name: r.get(2)?,
                    creator_name: r.get(3)?,
                    created_at: r.get(5)?,
                    role_count,
                    channel_count,
                })
            }) else {
                return Vec::new();
            };
            rows.filter_map(|r| r.ok()).collect()
        })
        .await
        .unwrap_or_default()
    }

    pub async fn get_guild_backup(
        &self,
        guild_id: &str,
        backup_id: &str,
    ) -> Option<(BackupSummary, BackupSnapshot)> {
        let conn_arc = Arc::clone(&self.sqlite_conn);
        let gid = guild_id.to_string();
        let bid = backup_id.trim().to_string();
        tokio::task::spawn_blocking(move || -> Option<(BackupSummary, BackupSnapshot)> {
            let conn = conn_arc.lock().ok()?;
            let mut stmt = conn
                .prepare(
                    "SELECT backup_id, guild_id, name, creator_name, payload, created_at
                     FROM server_backups WHERE guild_id = ?1 AND backup_id = ?2 LIMIT 1",
                )
                .ok()?;
            stmt.query_row(params![gid, bid], |r| {
                let payload_raw: String = r.get(4)?;
                let snap = serde_json::from_str::<BackupSnapshot>(&payload_raw)
                    .map_err(|_| rusqlite::Error::InvalidQuery)?;
                let summary = BackupSummary {
                    backup_id: r.get(0)?,
                    guild_id: r.get(1)?,
                    name: r.get(2)?,
                    creator_name: r.get(3)?,
                    created_at: r.get(5)?,
                    role_count: snap.roles.len(),
                    channel_count: snap.categories.len() + snap.channels.len(),
                };
                Ok((summary, snap))
            })
            .ok()
        })
        .await
        .ok()
        .flatten()
    }

    pub async fn delete_guild_backup(&self, guild_id: &str, backup_id: &str) -> bool {
        let conn_arc = Arc::clone(&self.sqlite_conn);
        let gid = guild_id.to_string();
        let bid = backup_id.trim().to_string();
        tokio::task::spawn_blocking(move || -> bool {
            let Ok(conn) = conn_arc.lock() else {
                return false;
            };
            conn.execute(
                "DELETE FROM server_backups WHERE guild_id = ?1 AND backup_id = ?2",
                params![gid, bid],
            )
            .map(|n| n > 0)
            .unwrap_or(false)
        })
        .await
        .unwrap_or(false)
    }

    pub async fn register_temp_voice_room(&self, channel_id: &str, guild_id: &str, owner_id: &str) {
        self.temp_voice_rooms.write().await.insert(
            channel_id.to_string(),
            (guild_id.to_string(), owner_id.to_string()),
        );
        let conn_arc = Arc::clone(&self.sqlite_conn);
        let ch = channel_id.to_string();
        let gid = guild_id.to_string();
        let uid = owner_id.to_string();
        let now_str = Utc::now().to_rfc3339();
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(conn) = conn_arc.lock() {
                let _ = conn.execute(
                    "INSERT INTO temp_voice_rooms (channel_id, guild_id, owner_id, created_at)
                     VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT(channel_id) DO UPDATE SET owner_id = excluded.owner_id",
                    params![ch, gid, uid, now_str],
                );
            }
        })
        .await;
    }

    pub async fn get_temp_voice_room(&self, channel_id: &str) -> Option<(String, String)> {
        self.temp_voice_rooms.read().await.get(channel_id).cloned()
    }

    pub async fn remove_temp_voice_room(&self, channel_id: &str) {
        self.temp_voice_rooms.write().await.remove(channel_id);
        let conn_arc = Arc::clone(&self.sqlite_conn);
        let ch = channel_id.to_string();
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(conn) = conn_arc.lock() {
                let _ = conn.execute(
                    "DELETE FROM temp_voice_rooms WHERE channel_id = ?1",
                    params![ch],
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
            } else if member.display_name != display_name {
                member.name_changes = member.name_changes.saturating_add(1);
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

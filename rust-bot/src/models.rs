use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const MAX_SETTINGS_PATCH_KEYS: usize = 30;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct QuietHours {
    pub enabled: bool,
    pub start_hour: u8,
    pub end_hour: u8,
}

impl Default for QuietHours {
    fn default() -> Self {
        Self {
            enabled: false,
            start_hour: 23,
            end_hour: 7,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct GuildSettings {
    pub leveling_enabled: bool,
    pub public_profiles_enabled: bool,
    pub music_queue_enabled: bool,
    pub welcome_enabled: bool,
    pub ai_assistant_enabled: bool,
    pub welcome_channel_id: Option<String>,
    pub log_channel_id: Option<String>,
    pub level_up_channel_id: Option<String>,
    pub ai_channel_id: Option<String>,
    pub allowed_command_channel_ids: Vec<String>,
    pub staff_role_ids: Vec<String>,
    pub auto_role_ids: Vec<String>,
    pub voice_lobby_channel_id: Option<String>,
    pub voice_category_id: Option<String>,
    pub voice_room_limit: i64,
    pub moderate_links_enabled: bool,
    pub moderate_spam_enabled: bool,
    pub moderate_antiraid_enabled: bool,
    pub virustotal_enabled: bool,
    pub nukeguard_enabled: bool,
    pub antiraid_join_threshold: i64,
    pub moderate_newcomer_days: i64,
    pub moderate_newcomer_action: String,
    pub jail_role_id: Option<String>,
    pub jail_duration_minutes: i64,
    pub currency_name: String,
    pub daily_reward_amount: i64,
    pub xp_cooldown_seconds: i64,
    pub season_style: String,
    pub daily_reset_hour: i64,
    pub quiet_hours: QuietHours,
    pub blocked_domains: Vec<String>,
}

impl Default for GuildSettings {
    fn default() -> Self {
        Self {
            leveling_enabled: true,
            public_profiles_enabled: true,
            music_queue_enabled: true,
            welcome_enabled: true,
            ai_assistant_enabled: true,
            welcome_channel_id: None,
            log_channel_id: None,
            level_up_channel_id: None,
            ai_channel_id: None,
            allowed_command_channel_ids: Vec::new(),
            staff_role_ids: Vec::new(),
            auto_role_ids: Vec::new(),
            voice_lobby_channel_id: None,
            voice_category_id: None,
            voice_room_limit: 0,
            moderate_links_enabled: true,
            moderate_spam_enabled: true,
            moderate_antiraid_enabled: true,
            virustotal_enabled: true,
            nukeguard_enabled: true,
            antiraid_join_threshold: 8,
            moderate_newcomer_days: 0,
            moderate_newcomer_action: "jail".to_string(),
            jail_role_id: None,
            jail_duration_minutes: 30,
            currency_name: "Stardust".to_string(),
            daily_reward_amount: 120,
            xp_cooldown_seconds: 45,
            season_style: "Warm Obsidian".to_string(),
            daily_reset_hour: 4,
            quiet_hours: QuietHours::default(),
            blocked_domains: vec!["bit.ly".to_string(), "tinyurl.com".to_string()],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackupRole {
    pub name: String,
    pub colour: u32,
    pub hoist: bool,
    pub mentionable: bool,
    pub permissions: u64,
    pub position: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackupChannel {
    pub name: String,
    pub kind: String,
    pub parent_name: Option<String>,
    pub topic: Option<String>,
    pub nsfw: bool,
    pub rate_limit_per_user: Option<u16>,
    pub position: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackupSnapshot {
    pub guild_name: String,
    pub roles: Vec<BackupRole>,
    pub categories: Vec<BackupChannel>,
    pub channels: Vec<BackupChannel>,
    pub settings: GuildSettings,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackupSummary {
    pub backup_id: String,
    pub guild_id: String,
    pub name: String,
    pub creator_name: String,
    pub created_at: String,
    pub role_count: usize,
    pub channel_count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ThreatRecord {
    pub entity_key: String,
    pub bot_id: Option<String>,
    pub bot_name: String,
    pub verdict: String,
    pub risk_score: i64,
    pub summary: String,
    pub sources: Vec<String>,
    pub updated_at: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GuildStats {
    pub messages: u64,
    pub tracked_members: u64,
    pub commands: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuditLogEntry {
    pub id: String,
    pub action: String,
    pub actor_name: String,
    pub target_name: String,
    pub reason: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MemberRecord {
    pub id: String,
    pub display_name: String,
    pub handle: Option<String>,
    pub avatar_url: Option<String>,
    pub public_profile: bool,
    pub mood: Option<String>,
    pub status_text: Option<String>,
    pub pinned_track: Option<String>,
    pub level: u32,
    pub total_xp: u64,
    pub xp_into: u64,
    pub xp_required: u64,
    pub messages: u64,
    pub balance: i64,
    pub daily_streak: u32,
    pub last_daily_at: Option<DateTime<Utc>>,
    pub last_xp_at: Option<DateTime<Utc>>,
    pub name_changes: u32,
    pub handle_changes: u32,
    pub badges: Vec<String>,
    pub relationship: Option<MemberStub>,
    pub friends: Vec<MemberStub>,
    pub wall: Vec<WallPost>,
    pub warnings: Vec<String>,
    pub jailed_until: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MemberStub {
    pub id: String,
    pub display_name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WallComment {
    pub id: String,
    pub author: MemberStub,
    pub text: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct WallPost {
    pub id: String,
    pub author: MemberStub,
    pub text: String,
    pub likes: u32,
    pub liked_by: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub comments: Vec<WallComment>,
}

impl Default for WallPost {
    fn default() -> Self {
        Self {
            id: String::new(),
            author: MemberStub {
                id: String::new(),
                display_name: "Member".to_string(),
            },
            text: String::new(),
            likes: 0,
            liked_by: Vec::new(),
            created_at: Utc::now(),
            comments: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, poise::ChoiceParameter)]
#[serde(rename_all = "lowercase")]
pub enum LoopMode {
    #[name = "off"]
    Off,
    #[name = "track"]
    Track,
    #[name = "queue"]
    Queue,
}

impl Default for LoopMode {
    fn default() -> Self {
        Self::Off
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MusicTrack {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub source_url: String,
    pub source_platform: String,
    pub duration_seconds: u64,
    pub requested_by: String,
    #[serde(default)]
    pub encoded: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MusicState {
    pub guild_id: String,
    pub voice_channel_name: Option<String>,
    pub is_playing: bool,
    pub is_paused: bool,
    pub stay_247: bool,
    pub volume: u8,
    pub loop_mode: LoopMode,
    pub current: Option<MusicTrack>,
    pub queue: Vec<MusicTrack>,
}

impl MusicState {
    pub fn empty(guild_id: impl Into<String>) -> Self {
        Self {
            guild_id: guild_id.into(),
            voice_channel_name: None,
            is_playing: false,
            is_paused: false,
            stay_247: false,
            volume: 85,
            loop_mode: LoopMode::Off,
            current: None,
            queue: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiscordRoleStub {
    pub id: String,
    pub name: String,
    pub managed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiscordChannelStub {
    pub id: String,
    pub name: String,
    pub kind: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GuildDataStore {
    pub name: Option<String>,
    pub member_count: u64,
    pub settings: GuildSettings,
    pub stats: GuildStats,
    pub members: HashMap<String, MemberRecord>,
    pub logs: Vec<AuditLogEntry>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistentDatabase {
    pub guilds: HashMap<String, GuildDataStore>,
}

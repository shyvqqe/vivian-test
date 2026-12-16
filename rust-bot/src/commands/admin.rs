use crate::commands::{Context, Error};
use poise::serenity_prelude::{CreateEmbed, GuildChannel, Role};

const EMBED_ACCENT: u32 = 0xBFB0D0;

#[derive(Debug, poise::ChoiceParameter)]
pub enum ToggleSetting {
    #[name = "leveling"]
    Leveling,
    #[name = "music"]
    Music,
    #[name = "welcome"]
    Welcome,
    #[name = "antiraid"]
    Antiraid,
    #[name = "links"]
    Links,
    #[name = "spam"]
    Spam,
    #[name = "virustotal"]
    Virustotal,
    #[name = "nukeguard"]
    Nukeguard,
    #[name = "ai"]
    Ai,
    #[name = "profiles"]
    Profiles,
}

impl ToggleSetting {
    fn label(&self) -> &'static str {
        match self {
            Self::Leveling => "leveling",
            Self::Music => "music",
            Self::Welcome => "welcome",
            Self::Antiraid => "antiraid",
            Self::Links => "links",
            Self::Spam => "spam",
            Self::Virustotal => "virustotal",
            Self::Nukeguard => "nukeguard",
            Self::Ai => "ai",
            Self::Profiles => "profiles",
        }
    }
}

#[derive(Debug, poise::ChoiceParameter)]
pub enum NewcomerAction {
    #[name = "log"]
    Log,
    #[name = "jail"]
    Jail,
    #[name = "kick"]
    Kick,
    #[name = "ban"]
    Ban,
}

impl NewcomerAction {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Log => "log",
            Self::Jail => "jail",
            Self::Kick => "kick",
            Self::Ban => "ban",
        }
    }
}

#[doc = "Configure core channels and roles for Vivian directly in Discord"]
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "MANAGE_GUILD"
)]
pub async fn setup(
    ctx: Context<'_>,
    #[description = "Welcome channel"] welcome_channel: Option<GuildChannel>,
    #[description = "Moderation audit log channel"] log_channel: Option<GuildChannel>,
    #[description = "Level-up announcements channel"] level_up_channel: Option<GuildChannel>,
    #[description = "AI Q&A channel where Vivian answers questions"] ai_channel: Option<GuildChannel>,
    #[description = "Quarantine role for /jail and anti-raid"] jail_role: Option<Role>,
    #[description = "Role automatically given to new members"] auto_role: Option<Role>,
    #[description = "Moderator/staff role exempt from automod"] staff_role: Option<Role>,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let state = &ctx.data().state;
    let mut updated = Vec::new();

    {
        let mut guard = state.db.write().await;
        let guild = guard.guilds.entry(guild_id.clone()).or_default();
        if let Some(ch) = &welcome_channel {
            guild.settings.welcome_channel_id = Some(ch.id.to_string());
            guild.settings.welcome_enabled = true;
            updated.push(format!("Welcome -> <#{}>", ch.id));
        }
        if let Some(ch) = &log_channel {
            guild.settings.log_channel_id = Some(ch.id.to_string());
            updated.push(format!("Audit log -> <#{}>", ch.id));
        }
        if let Some(ch) = &level_up_channel {
            guild.settings.level_up_channel_id = Some(ch.id.to_string());
            updated.push(format!("Level-up -> <#{}>", ch.id));
        }
        if let Some(ch) = &ai_channel {
            guild.settings.ai_channel_id = Some(ch.id.to_string());
            guild.settings.ai_assistant_enabled = true;
            updated.push(format!("AI Q&A -> <#{}>", ch.id));
        }
        if let Some(role) = &jail_role {
            guild.settings.jail_role_id = Some(role.id.to_string());
            updated.push(format!("Jail role -> <@&{}>", role.id));
        }
        if let Some(role) = &auto_role {
            let rid = role.id.to_string();
            if !guild.settings.auto_role_ids.contains(&rid) {
                guild.settings.auto_role_ids.push(rid);
            }
            updated.push(format!("Auto role -> <@&{}>", role.id));
        }
        if let Some(role) = &staff_role {
            let rid = role.id.to_string();
            if !guild.settings.staff_role_ids.contains(&rid) {
                guild.settings.staff_role_ids.push(rid);
            }
            updated.push(format!("Staff role -> <@&{}>", role.id));
        }
    }

    if updated.is_empty() {
        ctx.say("Provide at least one channel or role option in `/setup`.").await?;
        return Ok(());
    }

    let _ = state.persist().await;
    state
        .push_audit_log(
            &guild_id,
            "setup_updated",
            &ctx.author().name,
            "Server configuration",
            &updated.join(", "),
        )
        .await;

    let embed = CreateEmbed::new()
        .title("Server setup updated")
        .description(updated.join("\n"))
        .color(EMBED_ACCENT);
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

#[doc = "View or change Vivian module toggles, limits, and blocked domains in Discord"]
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "MANAGE_GUILD"
)]
pub async fn config(
    ctx: Context<'_>,
    #[description = "Module to toggle"] module: Option<ToggleSetting>,
    #[description = "Enable or disable the chosen module"] enabled: Option<bool>,
    #[description = "Anti-raid join threshold per 15s"] antiraid_threshold: Option<i64>,
    #[description = "Minimum Discord account age in days (0 = disabled)"] newcomer_days: Option<i64>,
    #[description = "Action for newcomer accounts below minimum age"] newcomer_action: Option<NewcomerAction>,
    #[description = "Default jail duration in minutes"] jail_minutes: Option<i64>,
    #[description = "Daily reward amount"] daily_reward: Option<i64>,
    #[description = "Server currency name"] currency_name: Option<String>,
    #[description = "Add a domain to blocklist"] block_domain: Option<String>,
    #[description = "Remove a domain from blocklist"] unblock_domain: Option<String>,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let state = &ctx.data().state;
    let mut changes = Vec::new();

    {
        let mut guard = state.db.write().await;
        let guild = guard.guilds.entry(guild_id.clone()).or_default();
        let s = &mut guild.settings;

        if let Some(target) = module {
            let flag = enabled.unwrap_or_else(|| match target {
                ToggleSetting::Leveling => !s.leveling_enabled,
                ToggleSetting::Music => !s.music_queue_enabled,
                ToggleSetting::Welcome => !s.welcome_enabled,
                ToggleSetting::Antiraid => !s.moderate_antiraid_enabled,
                ToggleSetting::Links => !s.moderate_links_enabled,
                ToggleSetting::Spam => !s.moderate_spam_enabled,
                ToggleSetting::Virustotal => !s.virustotal_enabled,
                ToggleSetting::Nukeguard => !s.nukeguard_enabled,
                ToggleSetting::Ai => !s.ai_assistant_enabled,
                ToggleSetting::Profiles => !s.public_profiles_enabled,
            });
            match target {
                ToggleSetting::Leveling => s.leveling_enabled = flag,
                ToggleSetting::Music => s.music_queue_enabled = flag,
                ToggleSetting::Welcome => s.welcome_enabled = flag,
                ToggleSetting::Antiraid => s.moderate_antiraid_enabled = flag,
                ToggleSetting::Links => s.moderate_links_enabled = flag,
                ToggleSetting::Spam => s.moderate_spam_enabled = flag,
                ToggleSetting::Virustotal => s.virustotal_enabled = flag,
                ToggleSetting::Nukeguard => s.nukeguard_enabled = flag,
                ToggleSetting::Ai => s.ai_assistant_enabled = flag,
                ToggleSetting::Profiles => s.public_profiles_enabled = flag,
            }
            changes.push(format!("{} = {flag}", target.label()));
        }

        if let Some(th) = antiraid_threshold {
            s.antiraid_join_threshold = th.clamp(2, 100);
            changes.push(format!("antiraid_join_threshold = {}", s.antiraid_join_threshold));
        }
        if let Some(days) = newcomer_days {
            s.moderate_newcomer_days = days.clamp(0, 3650);
            changes.push(format!("moderate_newcomer_days = {}d", s.moderate_newcomer_days));
        }
        if let Some(act) = newcomer_action {
            s.moderate_newcomer_action = act.as_str().to_string();
            changes.push(format!(
                "moderate_newcomer_action = {}",
                s.moderate_newcomer_action
            ));
        }
        if let Some(mins) = jail_minutes {
            s.jail_duration_minutes = mins.clamp(1, 43_200);
            changes.push(format!("jail_duration_minutes = {}", s.jail_duration_minutes));
        }
        if let Some(reward) = daily_reward {
            s.daily_reward_amount = reward.max(1);
            changes.push(format!("daily_reward_amount = {}", s.daily_reward_amount));
        }
        if let Some(name) = currency_name {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                s.currency_name = trimmed.to_string();
                changes.push(format!("currency_name = {}", s.currency_name));
            }
        }
        if let Some(dom) = block_domain {
            let clean = dom.trim().to_lowercase();
            if !clean.is_empty() && !s.blocked_domains.contains(&clean) {
                s.blocked_domains.push(clean.clone());
                changes.push(format!("blocked domain +{clean}"));
            }
        }
        if let Some(dom) = unblock_domain {
            let clean = dom.trim().to_lowercase();
            let before = s.blocked_domains.len();
            s.blocked_domains.retain(|d| d != &clean);
            if s.blocked_domains.len() != before {
                changes.push(format!("unblocked domain -{clean}"));
            }
        }
    }

    if !changes.is_empty() {
        let _ = state.persist().await;
        state
            .push_audit_log(
                &guild_id,
                "config_updated",
                &ctx.author().name,
                "Bot settings",
                &changes.join(", "),
            )
            .await;
    }

    let settings = state.get_or_init_guild_settings(&guild_id).await;
    let embed = CreateEmbed::new()
        .title(if changes.is_empty() {
            "Current Server Configuration"
        } else {
            "Configuration Updated"
        })
        .field(
            "Modules",
            format!(
                "Music: **{}** · Leveling: **{}** · Welcome: **{}** · AI: **{}**",
                if settings.music_queue_enabled { "On" } else { "Off" },
                if settings.leveling_enabled { "On" } else { "Off" },
                if settings.welcome_enabled { "On" } else { "Off" },
                if settings.ai_assistant_enabled { "On" } else { "Off" },
            ),
            false,
        )
        .field(
            "Guard, VirusTotal & Anti-Nuke",
            format!(
                "Anti-raid: **{}** ({}/15s) · Newcomer filter: **{}** ({}) · Links: **{}** · Spam: **{}** · VirusTotal: **{}** · Anti-Nuke: **{}** · Jail: **{}m**",
                if settings.moderate_antiraid_enabled { "On" } else { "Off" },
                settings.antiraid_join_threshold,
                if settings.moderate_newcomer_days > 0 {
                    format!("{}d", settings.moderate_newcomer_days)
                } else {
                    "Off".to_string()
                },
                settings.moderate_newcomer_action,
                if settings.moderate_links_enabled { "On" } else { "Off" },
                if settings.moderate_spam_enabled { "On" } else { "Off" },
                if settings.virustotal_enabled { "On" } else { "Off" },
                if settings.nukeguard_enabled { "On" } else { "Off" },
                settings.jail_duration_minutes,
            ),
            false,
        )
        .field(
            "Economy",
            format!(
                "Currency: **{}** · Daily: **{}** · XP cooldown: **{}s**",
                settings.currency_name,
                settings.daily_reward_amount,
                settings.xp_cooldown_seconds,
            ),
            false,
        )
        .field(
            "Blocked Domains",
            if settings.blocked_domains.is_empty() {
                "None".to_string()
            } else {
                settings.blocked_domains.join(", ")
            },
            false,
        )
        .color(EMBED_ACCENT);

    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

#[doc = "View recent guard, anti-raid, and moderation audit logs"]
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "MODERATE_MEMBERS"
)]
pub async fn logs(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let guard = ctx.data().state.db.read().await;
    let lines: Vec<String> = guard
        .guilds
        .get(&guild_id)
        .map(|g| {
            g.logs
                .iter()
                .take(10)
                .map(|e| {
                    format!(
                        "`{}` **{}** by {} — {}",
                        e.action, e.target_name, e.actor_name, e.reason
                    )
                })
                .collect()
        })
        .unwrap_or_default();

    let embed = CreateEmbed::new()
        .title("Recent Guard & Moderation Log")
        .description(if lines.is_empty() {
            "No moderation or guard events recorded yet.".to_string()
        } else {
            lines.join("\n")
        })
        .color(EMBED_ACCENT);
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

#[doc = "Show server overview and tracked Vivian statistics"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn serverinfo(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    let (guild_name, member_count) = ctx
        .guild()
        .map(|g| (g.name.clone(), g.member_count))
        .unwrap_or_else(|| (guild_id.to_string(), 0));

    let guard = ctx.data().state.db.read().await;
    let (messages, tracked, commands) = guard
        .guilds
        .get(&guild_id.to_string())
        .map(|g| (g.stats.messages, g.stats.tracked_members, g.stats.commands))
        .unwrap_or((0, 0, 0));

    let embed = CreateEmbed::new()
        .title(guild_name)
        .field("Members", member_count.to_string(), true)
        .field("Tracked Profiles", tracked.to_string(), true)
        .field("Messages Logged", messages.to_string(), true)
        .field("Commands Run", commands.to_string(), true)
        .color(EMBED_ACCENT);
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

#[doc = "Show all Vivian Discord commands by category"]
#[poise::command(slash_command, prefix_command)]
pub async fn help(ctx: Context<'_>) -> Result<(), Error> {
    let embed = CreateEmbed::new()
        .title("Vivian Bot Commands")
        .field(
            "Music & Voice (YouTube, Spotify, VK Music, Yandex, SoundCloud, TTS)",
            "`/play`, `/voice`, `/pause`, `/resume`, `/skip`, `/stop`, `/seek`, `/volume`, `/loop_mode`, `/shuffle`, `/remove`, `/clear`, `/stay_247`, `/nowplaying`, `/queue`",
            false,
        )
        .field(
            "Guard, VirusTotal & Anti-Nuke",
            "`/scan`, `/threatcheck`, `/warn`, `/warnings`, `/jail`, `/unjail`, `/mute`, `/unmute`, `/kick`, `/ban`, `/purge`, `/lockdown`, `/unlock`, `/logs`",
            false,
        )
        .field(
            "Casino (Daily Coins)",
            "`/poker`, `/blackjack`, `/slots`, `/roulette`, `/coinflip`",
            false,
        )
        .field(
            "Community, Economy & AI",
            "`/profile`, `/daily`, `/balance`, `/pay`, `/leaderboard`, `/set_profile`, `/wall_post`, `/friend`, `/marry`, `/divorce`, `/ask`, `/image`, `@Vivian`",
            false,
        )
        .field(
            "Private Voice Rooms & Self-Roles",
            "`/room setup|name|limit|lock|unlock|hide|show|permit|kick|claim`, `/roles panel|add|remove`",
            false,
        )
        .field(
            "Server Backups & Configuration",
            "`/backup save|list|restore|template|delete`, `/setup`, `/config`, `/serverinfo`",
            false,
        )
        .color(EMBED_ACCENT);
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

use crate::commands::{Context, Error};
use crate::models::{BackupChannel, BackupRole, BackupSnapshot, GuildSettings};
use poise::serenity_prelude::{
    ChannelId, ChannelType, Colour, CreateChannel, CreateEmbed, EditRole, GuildId, Permissions,
};
use std::collections::{HashMap, HashSet};

const EMBED_ACCENT: u32 = 0xBFB0D0;

#[derive(Debug, poise::ChoiceParameter)]
pub enum BackupTemplate {
    #[name = "community"]
    Community,
    #[name = "gaming"]
    Gaming,
    #[name = "anime_chill"]
    AnimeChill,
}

fn channel_type_to_str(kind: ChannelType) -> Option<&'static str> {
    match kind {
        ChannelType::Category => Some("category"),
        ChannelType::Text => Some("text"),
        ChannelType::Voice => Some("voice"),
        ChannelType::News => Some("news"),
        ChannelType::Stage => Some("stage"),
        ChannelType::Forum => Some("forum"),
        _ => None,
    }
}

fn str_to_channel_type(kind: &str) -> ChannelType {
    match kind {
        "category" => ChannelType::Category,
        "voice" => ChannelType::Voice,
        "news" => ChannelType::News,
        "stage" => ChannelType::Stage,
        "forum" => ChannelType::Forum,
        _ => ChannelType::Text,
    }
}

async fn apply_snapshot_to_guild(
    ctx: Context<'_>,
    guild_id: GuildId,
    snapshot: &BackupSnapshot,
    clear_existing: bool,
) -> Result<(usize, usize), Error> {
    let current_channel = ctx.channel_id();

    if clear_existing {
        if let Ok(existing_channels) = guild_id.channels(ctx.http()).await {
            for (ch_id, ch) in existing_channels {
                if ch_id == current_channel || ch.kind == ChannelType::Category {
                    continue;
                }
                let _ = ch_id.delete(ctx.http()).await;
            }
            if let Ok(remaining) = guild_id.channels(ctx.http()).await {
                for (ch_id, ch) in remaining {
                    if ch_id == current_channel {
                        continue;
                    }
                    if ch.kind == ChannelType::Category {
                        let _ = ch_id.delete(ctx.http()).await;
                    }
                }
            }
        }
        if let Ok(existing_roles) = guild_id.roles(ctx.http()).await {
            for (role_id, role) in existing_roles {
                if role_id.get() == guild_id.get() || role.managed {
                    continue;
                }
                let _ = guild_id.delete_role(ctx.http(), role_id).await;
            }
        }
    }

    let existing_role_names: HashSet<String> = guild_id
        .roles(ctx.http())
        .await
        .unwrap_or_default()
        .into_values()
        .map(|r| r.name.to_lowercase())
        .collect();

    let mut roles_created = 0usize;
    let mut sorted_roles = snapshot.roles.clone();
    sorted_roles.sort_by_key(|r| r.position);

    let mut created_role_ids: HashMap<String, String> = HashMap::new();
    for r in &sorted_roles {
        if existing_role_names.contains(&r.name.to_lowercase()) {
            continue;
        }
        let builder = EditRole::new()
            .name(&r.name)
            .colour(Colour(r.colour))
            .hoist(r.hoist)
            .mentionable(r.mentionable)
            .permissions(Permissions::from_bits_truncate(r.permissions));
        if let Ok(created) = guild_id.create_role(ctx.http(), builder).await {
            created_role_ids.insert(r.name.to_lowercase(), created.id.to_string());
            roles_created += 1;
        }
    }

    let mut existing_categories: HashMap<String, ChannelId> = HashMap::new();
    let mut existing_channel_keys: HashSet<String> = HashSet::new();
    if let Ok(chs) = guild_id.channels(ctx.http()).await {
        for ch in chs.values() {
            if ch.kind == ChannelType::Category {
                existing_categories.insert(ch.name.to_lowercase(), ch.id);
            } else {
                let kind_label = channel_type_to_str(ch.kind).unwrap_or("other");
                existing_channel_keys.insert(format!("{kind_label}:{}", ch.name.to_lowercase()));
            }
        }
    }

    let mut channels_created = 0usize;
    let mut sorted_cats = snapshot.categories.clone();
    sorted_cats.sort_by_key(|c| c.position);

    for cat in &sorted_cats {
        let key = cat.name.to_lowercase();
        if existing_categories.contains_key(&key) {
            continue;
        }
        let builder = CreateChannel::new(&cat.name)
            .kind(ChannelType::Category)
            .position(cat.position);
        if let Ok(created) = guild_id.create_channel(ctx.http(), builder).await {
            existing_categories.insert(key, created.id);
            channels_created += 1;
        }
    }

    let mut sorted_channels = snapshot.channels.clone();
    sorted_channels.sort_by_key(|c| c.position);
    let mut created_text_ids: HashMap<String, String> = HashMap::new();

    for ch in &sorted_channels {
        let kind = str_to_channel_type(&ch.kind);
        let dedup_key = format!("{}:{}", ch.kind, ch.name.to_lowercase());
        if existing_channel_keys.contains(&dedup_key) {
            continue;
        }

        let mut builder = CreateChannel::new(&ch.name)
            .kind(kind)
            .nsfw(ch.nsfw)
            .position(ch.position);
        if let Some(parent_name) = &ch.parent_name {
            if let Some(&cat_id) = existing_categories.get(&parent_name.to_lowercase()) {
                builder = builder.category(cat_id);
            }
        }
        if let Some(topic) = &ch.topic {
            if !topic.is_empty() && matches!(kind, ChannelType::Text | ChannelType::News | ChannelType::Forum) {
                builder = builder.topic(topic);
            }
        }
        if let Some(slowmode) = ch.rate_limit_per_user {
            if slowmode > 0 && matches!(kind, ChannelType::Text | ChannelType::Forum) {
                builder = builder.rate_limit_per_user(slowmode.min(21600));
            }
        }

        if let Ok(created) = guild_id.create_channel(ctx.http(), builder).await {
            created_text_ids.insert(ch.name.to_lowercase(), created.id.to_string());
            channels_created += 1;
        }
    }

    let state = &ctx.data().state;
    {
        let mut guard = state.db.write().await;
        let guild = guard.guilds.entry(guild_id.to_string()).or_default();
        let mut next_settings = snapshot.settings.clone();
        if let Some(id) = created_text_ids.get("welcome").or_else(|| created_text_ids.get("приветствие")) {
            next_settings.welcome_channel_id = Some(id.clone());
        }
        if let Some(id) = created_text_ids.get("mod-logs").or_else(|| created_text_ids.get("audit-logs")) {
            next_settings.log_channel_id = Some(id.clone());
        }
        if let Some(id) = created_text_ids.get("ask-vivian").or_else(|| created_text_ids.get("ai-chat")) {
            next_settings.ai_channel_id = Some(id.clone());
        }
        if let Some(rid) = created_role_ids.get("quarantine").or_else(|| created_role_ids.get("muted")) {
            next_settings.jail_role_id = Some(rid.clone());
        }
        guild.settings = next_settings;
    }
    let _ = state.persist().await;

    Ok((roles_created, channels_created))
}

fn build_preset_snapshot(template: &BackupTemplate, guild_name: &str) -> BackupSnapshot {
    let mod_perms = (Permissions::KICK_MEMBERS
        | Permissions::BAN_MEMBERS
        | Permissions::MANAGE_MESSAGES
        | Permissions::MODERATE_MEMBERS)
        .bits();
    let admin_perms = Permissions::ADMINISTRATOR.bits();
    let member_perms = (Permissions::VIEW_CHANNEL
        | Permissions::SEND_MESSAGES
        | Permissions::READ_MESSAGE_HISTORY
        | Permissions::CONNECT
        | Permissions::SPEAK)
        .bits();

    let (roles, categories, channels, currency_name, season_style) = match template {
        BackupTemplate::Community => (
            vec![
                BackupRole { name: "Admin".into(), colour: 0xBFB0D0, hoist: true, mentionable: false, permissions: admin_perms, position: 5 },
                BackupRole { name: "Moderator".into(), colour: 0x7ED0A7, hoist: true, mentionable: false, permissions: mod_perms, position: 4 },
                BackupRole { name: "VIP".into(), colour: 0xF0C975, hoist: true, mentionable: false, permissions: member_perms, position: 3 },
                BackupRole { name: "Member".into(), colour: 0xA89CB5, hoist: false, mentionable: false, permissions: member_perms, position: 2 },
                BackupRole { name: "Quarantine".into(), colour: 0xE05A6D, hoist: false, mentionable: false, permissions: 0, position: 1 },
            ],
            vec![
                BackupChannel { name: "INFORMATION".into(), kind: "category".into(), parent_name: None, topic: None, nsfw: false, rate_limit_per_user: None, position: 0 },
                BackupChannel { name: "COMMUNITY".into(), kind: "category".into(), parent_name: None, topic: None, nsfw: false, rate_limit_per_user: None, position: 1 },
                BackupChannel { name: "AI & GAMES".into(), kind: "category".into(), parent_name: None, topic: None, nsfw: false, rate_limit_per_user: None, position: 2 },
                BackupChannel { name: "VOICE ROOMS".into(), kind: "category".into(), parent_name: None, topic: None, nsfw: false, rate_limit_per_user: None, position: 3 },
                BackupChannel { name: "STAFF".into(), kind: "category".into(), parent_name: None, topic: None, nsfw: false, rate_limit_per_user: None, position: 4 },
            ],
            vec![
                BackupChannel { name: "welcome".into(), kind: "text".into(), parent_name: Some("INFORMATION".into()), topic: Some("Welcome cards & server rules".into()), nsfw: false, rate_limit_per_user: Some(0), position: 0 },
                BackupChannel { name: "announcements".into(), kind: "news".into(), parent_name: Some("INFORMATION".into()), topic: Some("Important updates".into()), nsfw: false, rate_limit_per_user: Some(0), position: 1 },
                BackupChannel { name: "general".into(), kind: "text".into(), parent_name: Some("COMMUNITY".into()), topic: Some("Main chat".into()), nsfw: false, rate_limit_per_user: Some(0), position: 2 },
                BackupChannel { name: "media".into(), kind: "text".into(), parent_name: Some("COMMUNITY".into()), topic: Some("Art, memes & clips".into()), nsfw: false, rate_limit_per_user: Some(5), position: 3 },
                BackupChannel { name: "ask-vivian".into(), kind: "text".into(), parent_name: Some("AI & GAMES".into()), topic: Some("Chat with Vivian AI & generate /image".into()), nsfw: false, rate_limit_per_user: Some(3), position: 4 },
                BackupChannel { name: "casino-arcade".into(), kind: "text".into(), parent_name: Some("AI & GAMES".into()), topic: Some("/poker /blackjack /slots /roulette".into()), nsfw: false, rate_limit_per_user: Some(0), position: 5 },
                BackupChannel { name: "music-commands".into(), kind: "text".into(), parent_name: Some("AI & GAMES".into()), topic: Some("/play & /voice requests".into()), nsfw: false, rate_limit_per_user: Some(0), position: 6 },
                BackupChannel { name: "Lounge".into(), kind: "voice".into(), parent_name: Some("VOICE ROOMS".into()), topic: None, nsfw: false, rate_limit_per_user: None, position: 7 },
                BackupChannel { name: "Music Stage".into(), kind: "voice".into(), parent_name: Some("VOICE ROOMS".into()), topic: None, nsfw: false, rate_limit_per_user: None, position: 8 },
                BackupChannel { name: "mod-logs".into(), kind: "text".into(), parent_name: Some("STAFF".into()), topic: Some("Vivian Guard, VirusTotal & Anti-Nuke alerts".into()), nsfw: false, rate_limit_per_user: Some(0), position: 9 },
            ],
            "Stardust".to_string(),
            "Warm Obsidian".to_string(),
        ),
        BackupTemplate::Gaming => (
            vec![
                BackupRole { name: "Squad Leader".into(), colour: 0xBFB0D0, hoist: true, mentionable: false, permissions: admin_perms, position: 4 },
                BackupRole { name: "Moderator".into(), colour: 0x7ED0A7, hoist: true, mentionable: false, permissions: mod_perms, position: 3 },
                BackupRole { name: "Player".into(), colour: 0x74B9FF, hoist: true, mentionable: false, permissions: member_perms, position: 2 },
                BackupRole { name: "Quarantine".into(), colour: 0xE05A6D, hoist: false, mentionable: false, permissions: 0, position: 1 },
            ],
            vec![
                BackupChannel { name: "LOBBY".into(), kind: "category".into(), parent_name: None, topic: None, nsfw: false, rate_limit_per_user: None, position: 0 },
                BackupChannel { name: "MATCHMAKING".into(), kind: "category".into(), parent_name: None, topic: None, nsfw: false, rate_limit_per_user: None, position: 1 },
                BackupChannel { name: "VOICE SQUADS".into(), kind: "category".into(), parent_name: None, topic: None, nsfw: false, rate_limit_per_user: None, position: 2 },
                BackupChannel { name: "STAFF".into(), kind: "category".into(), parent_name: None, topic: None, nsfw: false, rate_limit_per_user: None, position: 3 },
            ],
            vec![
                BackupChannel { name: "welcome".into(), kind: "text".into(), parent_name: Some("LOBBY".into()), topic: Some("Welcome to the squad".into()), nsfw: false, rate_limit_per_user: Some(0), position: 0 },
                BackupChannel { name: "general".into(), kind: "text".into(), parent_name: Some("LOBBY".into()), topic: Some("Gaming banter".into()), nsfw: false, rate_limit_per_user: Some(0), position: 1 },
                BackupChannel { name: "looking-for-group".into(), kind: "text".into(), parent_name: Some("MATCHMAKING".into()), topic: Some("Find teammates".into()), nsfw: false, rate_limit_per_user: Some(10), position: 2 },
                BackupChannel { name: "ask-vivian".into(), kind: "text".into(), parent_name: Some("MATCHMAKING".into()), topic: Some("AI assistant & /image".into()), nsfw: false, rate_limit_per_user: Some(3), position: 3 },
                BackupChannel { name: "Squad Alpha".into(), kind: "voice".into(), parent_name: Some("VOICE SQUADS".into()), topic: None, nsfw: false, rate_limit_per_user: None, position: 4 },
                BackupChannel { name: "Squad Bravo".into(), kind: "voice".into(), parent_name: Some("VOICE SQUADS".into()), topic: None, nsfw: false, rate_limit_per_user: None, position: 5 },
                BackupChannel { name: "AFK".into(), kind: "voice".into(), parent_name: Some("VOICE SQUADS".into()), topic: None, nsfw: false, rate_limit_per_user: None, position: 6 },
                BackupChannel { name: "mod-logs".into(), kind: "text".into(), parent_name: Some("STAFF".into()), topic: Some("Security & anti-raid logs".into()), nsfw: false, rate_limit_per_user: Some(0), position: 7 },
            ],
            "Credits".to_string(),
            "Nightfall Arcade".to_string(),
        ),
        BackupTemplate::AnimeChill => (
            vec![
                BackupRole { name: "Keeper".into(), colour: 0xD8B4E2, hoist: true, mentionable: false, permissions: admin_perms, position: 4 },
                BackupRole { name: "Guardian".into(), colour: 0xA8D8EA, hoist: true, mentionable: false, permissions: mod_perms, position: 3 },
                BackupRole { name: "Dreamer".into(), colour: 0xF3C6E8, hoist: true, mentionable: false, permissions: member_perms, position: 2 },
                BackupRole { name: "Quarantine".into(), colour: 0xE05A6D, hoist: false, mentionable: false, permissions: 0, position: 1 },
            ],
            vec![
                BackupChannel { name: "CAFE".into(), kind: "category".into(), parent_name: None, topic: None, nsfw: false, rate_limit_per_user: None, position: 0 },
                BackupChannel { name: "MEDIA & AI".into(), kind: "category".into(), parent_name: None, topic: None, nsfw: false, rate_limit_per_user: None, position: 1 },
                BackupChannel { name: "LO-FI VOICE".into(), kind: "category".into(), parent_name: None, topic: None, nsfw: false, rate_limit_per_user: None, position: 2 },
                BackupChannel { name: "MODERATION".into(), kind: "category".into(), parent_name: None, topic: None, nsfw: false, rate_limit_per_user: None, position: 3 },
            ],
            vec![
                BackupChannel { name: "welcome".into(), kind: "text".into(), parent_name: Some("CAFE".into()), topic: Some("Welcome cards".into()), nsfw: false, rate_limit_per_user: Some(0), position: 0 },
                BackupChannel { name: "lounge-chat".into(), kind: "text".into(), parent_name: Some("CAFE".into()), topic: Some("Cozy late-night chat".into()), nsfw: false, rate_limit_per_user: Some(0), position: 1 },
                BackupChannel { name: "anime-art".into(), kind: "text".into(), parent_name: Some("MEDIA & AI".into()), topic: Some("Share art & /image creations".into()), nsfw: false, rate_limit_per_user: Some(3), position: 2 },
                BackupChannel { name: "ask-vivian".into(), kind: "text".into(), parent_name: Some("MEDIA & AI".into()), topic: Some("Ask Vivian anything".into()), nsfw: false, rate_limit_per_user: Some(3), position: 3 },
                BackupChannel { name: "Lo-Fi Radio".into(), kind: "voice".into(), parent_name: Some("LO-FI VOICE".into()), topic: None, nsfw: false, rate_limit_per_user: None, position: 4 },
                BackupChannel { name: "Watch Party".into(), kind: "voice".into(), parent_name: Some("LO-FI VOICE".into()), topic: None, nsfw: false, rate_limit_per_user: None, position: 5 },
                BackupChannel { name: "mod-logs".into(), kind: "text".into(), parent_name: Some("MODERATION".into()), topic: Some("Server guard log".into()), nsfw: false, rate_limit_per_user: Some(0), position: 6 },
            ],
            "Sakura".to_string(),
            "Velvet Dusk".to_string(),
        ),
    };

    let mut settings = GuildSettings::default();
    settings.currency_name = currency_name;
    settings.season_style = season_style;

    BackupSnapshot {
        guild_name: guild_name.to_string(),
        roles,
        categories,
        channels,
        settings,
    }
}

#[doc = "Server backups and one-click server templates"]
#[poise::command(
    slash_command,
    guild_only,
    required_permissions = "ADMINISTRATOR",
    subcommands("save", "list", "restore", "template", "delete")
)]
pub async fn backup(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

#[doc = "Save a complete snapshot of roles, channels, categories, and settings"]
#[poise::command(slash_command, guild_only, required_permissions = "ADMINISTRATOR")]
pub async fn save(
    ctx: Context<'_>,
    #[description = "Backup name"] name: Option<String>,
) -> Result<(), Error> {
    ctx.defer().await?;
    let guild_id = ctx.guild_id().unwrap();
    let guild_id_str = guild_id.to_string();
    let guild_name = ctx
        .guild()
        .map(|g| g.name.clone())
        .unwrap_or_else(|| guild_id_str.clone());

    let raw_roles = guild_id.roles(ctx.http()).await?;
    let mut roles: Vec<BackupRole> = raw_roles
        .into_values()
        .filter(|r| r.id.get() != guild_id.get() && !r.managed)
        .map(|r| BackupRole {
            name: r.name,
            colour: r.colour.0,
            hoist: r.hoist,
            mentionable: r.mentionable,
            permissions: r.permissions.bits(),
            position: r.position,
        })
        .collect();
    roles.sort_by_key(|r| r.position);

    let raw_channels = guild_id.channels(ctx.http()).await?;
    let mut category_names: HashMap<ChannelId, String> = HashMap::new();
    let mut categories = Vec::new();
    for ch in raw_channels.values() {
        if ch.kind == ChannelType::Category {
            category_names.insert(ch.id, ch.name.clone());
            categories.push(BackupChannel {
                name: ch.name.clone(),
                kind: "category".to_string(),
                parent_name: None,
                topic: None,
                nsfw: false,
                rate_limit_per_user: None,
                position: ch.position,
            });
        }
    }
    categories.sort_by_key(|c| c.position);

    let mut channels = Vec::new();
    for ch in raw_channels.values() {
        if ch.kind == ChannelType::Category {
            continue;
        }
        let Some(kind_str) = channel_type_to_str(ch.kind) else {
            continue;
        };
        channels.push(BackupChannel {
            name: ch.name.clone(),
            kind: kind_str.to_string(),
            parent_name: ch.parent_id.and_then(|pid| category_names.get(&pid).cloned()),
            topic: ch.topic.clone(),
            nsfw: ch.nsfw,
            rate_limit_per_user: ch.rate_limit_per_user,
            position: ch.position,
        });
    }
    channels.sort_by_key(|c| c.position);

    let settings = ctx
        .data()
        .state
        .get_or_init_guild_settings(&guild_id_str)
        .await;

    let snapshot = BackupSnapshot {
        guild_name,
        roles,
        categories,
        channels,
        settings,
    };

    let backup_name = name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("Snapshot {}", chrono::Utc::now().format("%Y-%m-%d %H:%M")));

    let summary = ctx
        .data()
        .state
        .save_guild_backup(&guild_id_str, &backup_name, &ctx.author().name, &snapshot)
        .await?;

    ctx.data()
        .state
        .push_audit_log(
            &guild_id_str,
            "backup_saved",
            &ctx.author().name,
            &summary.name,
            &format!(
                "ID {} ({} roles, {} channels)",
                summary.backup_id, summary.role_count, summary.channel_count
            ),
        )
        .await;

    let embed = CreateEmbed::new()
        .title("Бэкап сервера сохранён")
        .description(format!(
            "ID: `{}`\nНазвание: **{}**\nРолей: **{}** · Каналов и категорий: **{}**\nВосстановить: `/backup restore backup_id:{}`",
            summary.backup_id,
            summary.name,
            summary.role_count,
            summary.channel_count,
            summary.backup_id
        ))
        .color(EMBED_ACCENT);
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

#[doc = "List saved server backups"]
#[poise::command(slash_command, guild_only, required_permissions = "ADMINISTRATOR")]
pub async fn list(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let backups = ctx.data().state.list_guild_backups(&guild_id).await;

    let body = if backups.is_empty() {
        "Сохранённых бэкапов пока нет. Создай первый через `/backup save`.".to_string()
    } else {
        backups
            .into_iter()
            .map(|b| {
                format!(
                    "`{}` **{}** · {} ролей, {} каналов · {} ({})",
                    b.backup_id,
                    b.name,
                    b.role_count,
                    b.channel_count,
                    b.creator_name,
                    b.created_at.chars().take(10).collect::<String>()
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };

    let embed = CreateEmbed::new()
        .title("Бэкапы сервера")
        .description(body)
        .color(EMBED_ACCENT);
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

#[doc = "Restore a saved server backup"]
#[poise::command(slash_command, guild_only, required_permissions = "ADMINISTRATOR")]
pub async fn restore(
    ctx: Context<'_>,
    #[description = "Backup ID from /backup list"] backup_id: String,
    #[description = "Delete existing channels and roles before restoring"] clear_existing: Option<bool>,
) -> Result<(), Error> {
    ctx.defer().await?;
    let guild_id = ctx.guild_id().unwrap();
    let guild_id_str = guild_id.to_string();
    let Some((summary, snapshot)) = ctx
        .data()
        .state
        .get_guild_backup(&guild_id_str, &backup_id)
        .await
    else {
        ctx.say(format!("Бэкап `{backup_id}` не найден для этого сервера."))
            .await?;
        return Ok(());
    };

    let clear = clear_existing.unwrap_or(false);
    let (roles_created, channels_created) =
        apply_snapshot_to_guild(ctx, guild_id, &snapshot, clear).await?;

    ctx.data()
        .state
        .push_audit_log(
            &guild_id_str,
            "backup_restored",
            &ctx.author().name,
            &summary.name,
            &format!(
                "ID {} (clear={clear}, +{} roles, +{} channels)",
                summary.backup_id, roles_created, channels_created
            ),
        )
        .await;

    let embed = CreateEmbed::new()
        .title("Бэкап восстановлен")
        .description(format!(
            "Снимок **{}** (`{}`)\nСоздано ролей: **{}**\nСоздано категорий и каналов: **{}**\nНастройки Vivian восстановлены.",
            summary.name, summary.backup_id, roles_created, channels_created
        ))
        .color(EMBED_ACCENT);
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

#[doc = "Apply a ready-to-use server template"]
#[poise::command(slash_command, guild_only, required_permissions = "ADMINISTRATOR")]
pub async fn template(
    ctx: Context<'_>,
    #[description = "Server template preset"] preset: BackupTemplate,
    #[description = "Delete existing channels and roles first"] clear_existing: Option<bool>,
) -> Result<(), Error> {
    ctx.defer().await?;
    let guild_id = ctx.guild_id().unwrap();
    let guild_id_str = guild_id.to_string();
    let guild_name = ctx
        .guild()
        .map(|g| g.name.clone())
        .unwrap_or_else(|| guild_id_str.clone());

    let preset_name = match preset {
        BackupTemplate::Community => "Community",
        BackupTemplate::Gaming => "Gaming",
        BackupTemplate::AnimeChill => "Anime & Chill",
    };

    let snapshot = build_preset_snapshot(&preset, &guild_name);
    let clear = clear_existing.unwrap_or(false);
    let (roles_created, channels_created) =
        apply_snapshot_to_guild(ctx, guild_id, &snapshot, clear).await?;

    ctx.data()
        .state
        .push_audit_log(
            &guild_id_str,
            "template_applied",
            &ctx.author().name,
            preset_name,
            &format!("+{} roles, +{} channels", roles_created, channels_created),
        )
        .await;

    let embed = CreateEmbed::new()
        .title(format!("Шаблон «{preset_name}» применён"))
        .description(format!(
            "Создано ролей: **{}**\nСоздано категорий и каналов: **{}**\nКаналы welcome, mod-logs и ask-vivian привязаны автоматически.",
            roles_created, channels_created
        ))
        .color(EMBED_ACCENT);
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

#[doc = "Delete a saved server backup"]
#[poise::command(slash_command, guild_only, required_permissions = "ADMINISTRATOR")]
pub async fn delete(
    ctx: Context<'_>,
    #[description = "Backup ID to delete"] backup_id: String,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let removed = ctx
        .data()
        .state
        .delete_guild_backup(&guild_id, &backup_id)
        .await;
    if removed {
        ctx.say(format!("Бэкап `{backup_id}` удалён.")).await?;
    } else {
        ctx.say(format!("Бэкап `{backup_id}` не найден.")).await?;
    }
    Ok(())
}

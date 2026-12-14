use crate::commands::{Context, Error};
use crate::models::{MemberRecord, ThreatRecord};
use crate::security;
use chrono::{Duration, Utc};
use poise::serenity_prelude::{
    Attachment, CreateEmbed, PermissionOverwrite, PermissionOverwriteType, Permissions, RoleId,
    Timestamp, User,
};

#[doc = "Warn a member and record it in the audit log"]
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "MODERATE_MEMBERS"
)]
pub async fn warn(
    ctx: Context<'_>,
    #[description = "Member to warn"] user: User,
    #[description = "Reason"] reason: String,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let state = &ctx.data().state;
    {
        let mut guard = state.db.write().await;
        let guild = guard.guilds.entry(guild_id.clone()).or_default();
        let member = guild
            .members
            .entry(user.id.to_string())
            .or_insert_with(|| MemberRecord {
                id: user.id.to_string(),
                display_name: user.name.clone(),
                ..Default::default()
            });
        member.warnings.push(reason.clone());
    }
    state
        .push_audit_log(&guild_id, "warn", &ctx.author().name, &user.name, &reason)
        .await;
    ctx.say(format!("Warned **{}**: {reason}", user.name))
        .await?;
    Ok(())
}

#[doc = "View recorded warnings for a member"]
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "MODERATE_MEMBERS"
)]
pub async fn warnings(
    ctx: Context<'_>,
    #[description = "Member to inspect"] user: User,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let guard = ctx.data().state.db.read().await;
    let list = guard
        .guilds
        .get(&guild_id)
        .and_then(|g| g.members.get(&user.id.to_string()))
        .map(|m| m.warnings.clone())
        .unwrap_or_default();

    if list.is_empty() {
        ctx.say(format!("**{}** has no warnings.", user.name))
            .await?;
    } else {
        let lines: Vec<String> = list
            .iter()
            .enumerate()
            .map(|(i, w)| format!("{}. {w}", i + 1))
            .collect();
        ctx.say(format!(
            "Warnings for **{}**:\n{}",
            user.name,
            lines.join("\n")
        ))
        .await?;
    }
    Ok(())
}

#[doc = "Quarantine a member with the configured jail role"]
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "MODERATE_MEMBERS"
)]
pub async fn jail(
    ctx: Context<'_>,
    #[description = "Member to quarantine"] user: User,
    #[description = "Duration in minutes"] minutes: Option<i64>,
    #[description = "Reason"] reason: Option<String>,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    let guild_str = guild_id.to_string();
    let state = &ctx.data().state;
    let settings = state.get_or_init_guild_settings(&guild_str).await;

    let Some(role_id) = settings
        .jail_role_id
        .as_deref()
        .and_then(|s| s.parse::<u64>().ok())
    else {
        ctx.say("Configure a jail role first with `/setup` or `/config`.")
            .await?;
        return Ok(());
    };

    let duration_mins = minutes.unwrap_or(settings.jail_duration_minutes).max(1);
    let until = Utc::now() + Duration::minutes(duration_mins);

    ctx.http()
        .add_member_role(guild_id, user.id, RoleId::new(role_id), Some("Vivian jail"))
        .await?;

    {
        let mut guard = state.db.write().await;
        let guild = guard.guilds.entry(guild_str.clone()).or_default();
        let member = guild
            .members
            .entry(user.id.to_string())
            .or_insert_with(|| MemberRecord {
                id: user.id.to_string(),
                display_name: user.name.clone(),
                ..Default::default()
            });
        member.jailed_until = Some(until);
    }

    let note = reason.unwrap_or_else(|| format!("{duration_mins}m quarantine"));
    state
        .push_audit_log(&guild_str, "jail", &ctx.author().name, &user.name, &note)
        .await;
    ctx.say(format!(
        "Placed **{}** in quarantine for **{duration_mins}m**.",
        user.name
    ))
    .await?;
    Ok(())
}

#[doc = "Release a member from quarantine early"]
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "MODERATE_MEMBERS"
)]
pub async fn unjail(
    ctx: Context<'_>,
    #[description = "Member to release"] user: User,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    let guild_str = guild_id.to_string();
    let state = &ctx.data().state;
    let settings = state.get_or_init_guild_settings(&guild_str).await;

    if let Some(role_id) = settings
        .jail_role_id
        .as_deref()
        .and_then(|s| s.parse::<u64>().ok())
    {
        ctx.http()
            .remove_member_role(guild_id, user.id, RoleId::new(role_id), Some("Vivian unjail"))
            .await?;
    }

    {
        let mut guard = state.db.write().await;
        if let Some(guild) = guard.guilds.get_mut(&guild_str) {
            if let Some(member) = guild.members.get_mut(&user.id.to_string()) {
                member.jailed_until = None;
            }
        }
    }

    state
        .push_audit_log(
            &guild_str,
            "unjail",
            &ctx.author().name,
            &user.name,
            "Released from quarantine",
        )
        .await;
    ctx.say(format!("Released **{}** from quarantine.", user.name))
        .await?;
    Ok(())
}

#[doc = "Timeout a member using native Discord communication restrictions"]
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "MODERATE_MEMBERS"
)]
pub async fn mute(
    ctx: Context<'_>,
    #[description = "Member to timeout"] user: User,
    #[description = "Duration in minutes"] minutes: i64,
    #[description = "Reason"] reason: Option<String>,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    let mins = minutes.clamp(1, 40_320);
    let until_ts = (Utc::now() + Duration::minutes(mins)).timestamp();
    let discord_ts = Timestamp::from_unix_timestamp(until_ts)?;
    let mut member = guild_id.member(ctx.http(), user.id).await?;
    member
        .disable_communication_until_datetime(ctx.http(), discord_ts)
        .await?;
    let note = reason.unwrap_or_else(|| format!("{mins}m timeout"));
    ctx.data()
        .state
        .push_audit_log(
            &guild_id.to_string(),
            "mute",
            &ctx.author().name,
            &user.name,
            &note,
        )
        .await;
    ctx.say(format!("Timed out **{}** for **{mins}m**.", user.name))
        .await?;
    Ok(())
}

#[doc = "Remove an active timeout from a member"]
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "MODERATE_MEMBERS"
)]
pub async fn unmute(
    ctx: Context<'_>,
    #[description = "Member to unmute"] user: User,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    let mut member = guild_id.member(ctx.http(), user.id).await?;
    member.enable_communication(ctx.http()).await?;
    ctx.data()
        .state
        .push_audit_log(
            &guild_id.to_string(),
            "unmute",
            &ctx.author().name,
            &user.name,
            "Timeout cleared",
        )
        .await;
    ctx.say(format!("Removed timeout from **{}**.", user.name))
        .await?;
    Ok(())
}

#[doc = "Kick a member from the server"]
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "KICK_MEMBERS"
)]
pub async fn kick(
    ctx: Context<'_>,
    #[description = "Member to kick"] user: User,
    #[description = "Reason"] reason: Option<String>,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    let note = reason.unwrap_or_else(|| "Kicked by moderator".to_string());
    guild_id
        .kick_with_reason(ctx.http(), user.id, &note)
        .await?;
    ctx.data()
        .state
        .push_audit_log(
            &guild_id.to_string(),
            "kick",
            &ctx.author().name,
            &user.name,
            &note,
        )
        .await;
    ctx.say(format!("Kicked **{}**.", user.name)).await?;
    Ok(())
}

#[doc = "Ban a member from the server"]
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "BAN_MEMBERS"
)]
pub async fn ban(
    ctx: Context<'_>,
    #[description = "Member to ban"] user: User,
    #[description = "Reason"] reason: Option<String>,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    let note = reason.unwrap_or_else(|| "Banned by moderator".to_string());
    guild_id
        .ban_with_reason(ctx.http(), user.id, 1, &note)
        .await?;
    ctx.data()
        .state
        .push_audit_log(
            &guild_id.to_string(),
            "ban",
            &ctx.author().name,
            &user.name,
            &note,
        )
        .await;
    ctx.say(format!("Banned **{}**.", user.name)).await?;
    Ok(())
}

#[doc = "Purge up to 100 recent messages in the current channel"]
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "MANAGE_MESSAGES"
)]
pub async fn purge(
    ctx: Context<'_>,
    #[description = "Number of messages (1-100)"] count: u8,
) -> Result<(), Error> {
    let amount = count.clamp(1, 100);
    let messages = ctx
        .channel_id()
        .messages(
            ctx.http(),
            poise::serenity_prelude::GetMessages::new().limit(amount),
        )
        .await?;
    let ids: Vec<_> = messages.into_iter().map(|m| m.id).collect();
    let deleted = ids.len();
    if ids.len() == 1 {
        ctx.channel_id().delete_message(ctx.http(), ids[0]).await?;
    } else if !ids.is_empty() {
        ctx.channel_id().delete_messages(ctx.http(), ids).await?;
    }
    if let Some(gid) = ctx.guild_id() {
        ctx.data()
            .state
            .push_audit_log(
                &gid.to_string(),
                "purge",
                &ctx.author().name,
                &format!("#{}", ctx.channel_id()),
                &format!("Deleted {deleted} messages"),
            )
            .await;
    }
    ctx.say(format!("Deleted **{deleted}** messages.")).await?;
    Ok(())
}

#[doc = "Lock the current channel so @everyone cannot send messages"]
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "MANAGE_CHANNELS"
)]
pub async fn lockdown(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    let everyone = RoleId::new(guild_id.get());
    let overwrite = PermissionOverwrite {
        allow: Permissions::empty(),
        deny: Permissions::SEND_MESSAGES,
        kind: PermissionOverwriteType::Role(everyone),
    };
    ctx.channel_id()
        .create_permission(ctx.http(), overwrite)
        .await?;
    ctx.data()
        .state
        .push_audit_log(
            &guild_id.to_string(),
            "lockdown",
            &ctx.author().name,
            &format!("#{}", ctx.channel_id()),
            "Channel locked by moderator",
        )
        .await;
    ctx.say("Channel locked down.").await?;
    Ok(())
}

#[doc = "Unlock the current channel for @everyone"]
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "MANAGE_CHANNELS"
)]
pub async fn unlock(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    let everyone = RoleId::new(guild_id.get());
    ctx.channel_id()
        .delete_permission(ctx.http(), PermissionOverwriteType::Role(everyone))
        .await?;
    ctx.data()
        .state
        .push_audit_log(
            &guild_id.to_string(),
            "unlock",
            &ctx.author().name,
            &format!("#{}", ctx.channel_id()),
            "Channel unlocked by moderator",
        )
        .await;
    ctx.say("Channel unlocked.").await?;
    Ok(())
}

#[doc = "Scan a URL or uploaded file with VirusTotal"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn scan(
    ctx: Context<'_>,
    #[description = "URL to scan"] url: Option<String>,
    #[description = "File attachment to scan"] file: Option<Attachment>,
) -> Result<(), Error> {
    ctx.defer().await?;
    let Some(api_key) = ctx.data().config.virustotal_api_key.as_deref() else {
        ctx.say("VIRUSTOTAL_API_KEY не настроен на хосте бота.")
            .await?;
        return Ok(());
    };

    if url.is_none() && file.is_none() {
        ctx.say("Укажи `url` или прикрепи `file` для проверки через VirusTotal.")
            .await?;
        return Ok(());
    }

    let http = &ctx.data().state.http_client;
    let report = if let Some(att) = file {
        if att.size > 24 * 1024 * 1024 {
            ctx.say("Файл больше 24 МБ, отправка в VirusTotal пропущена.")
                .await?;
            return Ok(());
        }
        let resp = http.get(&att.url).send().await?;
        let bytes = resp.bytes().await?;
        security::scan_bytes_virustotal(http, api_key, &att.filename, &bytes, true).await?
    } else {
        let raw_url = url.unwrap_or_default();
        if url::Url::parse(raw_url.trim()).is_err() {
            ctx.say("Некорректный формат ссылки. Укажи полный URL (`https://...`).")
                .await?;
            return Ok(());
        }
        security::scan_url_virustotal(http, api_key, raw_url.trim(), true).await?
    };

    let color = if report.malicious > 0 {
        0xE05A6D
    } else if report.suspicious > 0 {
        0xE5A93B
    } else {
        0x57C785
    };

    let status = if report.malicious > 0 {
        "ОПАСНО (Обнаружены угрозы)"
    } else if report.suspicious > 0 {
        "ПОДОЗРИТЕЛЬНО"
    } else if !report.found {
        "В базе пока нет сработок (поставлено в очередь)"
    } else {
        "ЧИСТО"
    };

    let mut desc = format!(
        "**Объект ({})**: `{}`\n**Статус:** **{status}**\n\n\
         Malicious: **{}** · Suspicious: **{}** · Harmless: **{}** · Undetected: **{}**\n\
         [Открыть отчёт VirusTotal]({})",
        report.kind,
        report.target_label,
        report.malicious,
        report.suspicious,
        report.harmless,
        report.undetected,
        report.permalink
    );
    if !report.flagged_engines.is_empty() {
        desc.push_str(&format!(
            "\n\n**Срабатывания:**\n{}",
            report.flagged_engines.join("\n")
        ));
    }

    let embed = CreateEmbed::new()
        .title("VirusTotal · Проверка")
        .description(desc)
        .color(color);
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

#[derive(Debug, poise::ChoiceParameter)]
pub enum ThreatAction {
    #[name = "check"]
    Check,
    #[name = "ban_everywhere"]
    BanEverywhere,
    #[name = "trust"]
    Trust,
    #[name = "list_banned"]
    ListBanned,
}

#[doc = "Check Reddit/GitHub/Web complaints for a raid or nuke bot and manage global bans"]
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "MODERATE_MEMBERS"
)]
pub async fn threatcheck(
    ctx: Context<'_>,
    #[description = "Bot or member to check"] target: Option<User>,
    #[description = "Bot name or ID to search on Reddit/Web"] query: Option<String>,
    #[description = "Optional action (check / ban_everywhere / trust / list_banned)"]
    action: Option<ThreatAction>,
) -> Result<(), Error> {
    ctx.defer().await?;
    let state = &ctx.data().state;
    let act = action.unwrap_or(ThreatAction::Check);

    if matches!(act, ThreatAction::ListBanned) {
        let rows = state.list_threat_intel("malicious", 15).await;
        let desc = if rows.is_empty() {
            "Глобальный список сносеров и рейд-ботов пока пуст.".to_string()
        } else {
            rows.into_iter()
                .map(|r| {
                    let id_part = r.bot_id.as_deref().unwrap_or("by-name");
                    format!("• **{}** (`{id_part}`) — риск {}% — {}", r.bot_name, r.risk_score, r.summary)
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        let embed = CreateEmbed::new()
            .title("Anti-Nuke · Глобальная база угроз")
            .description(desc)
            .color(0xBFB0D0);
        ctx.send(poise::CreateReply::default().embed(embed)).await?;
        return Ok(());
    }

    let (target_id_opt, target_name) = if let Some(u) = &target {
        (Some(u.id.to_string()), u.name.clone())
    } else if let Some(q) = &query {
        let trimmed = q.trim();
        if trimmed.is_empty() {
            ctx.say("Укажи `target` или `query` (имя/ID бота).").await?;
            return Ok(());
        }
        let maybe_id = if trimmed.chars().all(|c| c.is_ascii_digit()) && trimmed.len() >= 15 {
            Some(trimmed.to_string())
        } else {
            None
        };
        (maybe_id, trimmed.to_string())
    } else {
        ctx.say("Укажи `target` (бота/пользователя) или `query` (название, например `nekery`).")
            .await?;
        return Ok(());
    };

    if matches!(act, ThreatAction::Trust) {
        let has_ban_perm = ctx
            .author_member()
            .await
            .and_then(|m| ctx.guild().map(|g| g.member_permissions(&m).contains(Permissions::BAN_MEMBERS)))
            .unwrap_or(false);
        if !has_ban_perm {
            ctx.say("Для добавления в доверенный список нужно право `Ban Members`.")
                .await?;
            return Ok(());
        }
        let now_str = Utc::now().to_rfc3339();
        if let Some(id) = &target_id_opt {
            state
                .upsert_threat_intel(&ThreatRecord {
                    entity_key: format!("id:{id}"),
                    bot_id: Some(id.clone()),
                    bot_name: target_name.clone(),
                    verdict: "trusted".to_string(),
                    risk_score: 0,
                    summary: format!("Trusted by {}", ctx.author().name),
                    sources: Vec::new(),
                    updated_at: now_str.clone(),
                })
                .await;
        }
        let clean = target_name.split('#').next().unwrap_or(&target_name).trim().to_lowercase();
        if clean.chars().count() >= 3 {
            state
                .upsert_threat_intel(&ThreatRecord {
                    entity_key: format!("name:{clean}"),
                    bot_id: target_id_opt.clone(),
                    bot_name: target_name.clone(),
                    verdict: "trusted".to_string(),
                    risk_score: 0,
                    summary: format!("Trusted by {}", ctx.author().name),
                    sources: Vec::new(),
                    updated_at: now_str,
                })
                .await;
        }
        ctx.say(format!("**{target_name}** добавлен в доверенный список."))
            .await?;
        return Ok(());
    }

    if matches!(act, ThreatAction::BanEverywhere) {
        let has_ban_perm = ctx
            .author_member()
            .await
            .and_then(|m| ctx.guild().map(|g| g.member_permissions(&m).contains(Permissions::BAN_MEMBERS)))
            .unwrap_or(false);
        if !has_ban_perm {
            ctx.say("Для глобального бана нужно право `Ban Members`.").await?;
            return Ok(());
        }
        let reason = format!("Вручную отмечен как рейд/снос-бот модератором {}", ctx.author().name);
        security::record_global_malicious(
            state,
            target_id_opt.as_deref(),
            &target_name,
            100,
            &reason,
            &[],
        )
        .await;
        let mut banned_guilds = 0_usize;
        if let Some(uid) = target_id_opt.as_deref().and_then(|s| s.parse::<u64>().ok()) {
            banned_guilds = security::ban_threat_everywhere(
                ctx.serenity_context(),
                state,
                poise::serenity_prelude::UserId::new(uid),
                &target_name,
                &reason,
                &[],
            )
            .await;
        }
        ctx.say(format!(
            "**{target_name}** занесён в глобальную базу угроз (выдано банов на серверах: **{banned_guilds}**)."
        ))
        .await?;
        return Ok(());
    }

    let assessment = security::investigate_bot_threat(
        state,
        &ctx.data().config,
        target_id_opt.as_deref(),
        &target_name,
        true,
    )
    .await;

    let mut auto_banned = 0_usize;
    if assessment.is_malicious {
        if let Some(uid) = target_id_opt.as_deref().and_then(|s| s.parse::<u64>().ok()) {
            auto_banned = security::ban_threat_everywhere(
                ctx.serenity_context(),
                state,
                poise::serenity_prelude::UserId::new(uid),
                &assessment.bot_name,
                &assessment.summary,
                &assessment.sources,
            )
            .await;
        }
    }

    let color = if assessment.is_malicious {
        0xE05A6D
    } else if assessment.verdict == "suspicious" {
        0xE5A93B
    } else {
        0x57C785
    };

    let id_suffix = assessment
        .bot_id
        .as_deref()
        .map(|id| format!(" (`{id}`)"))
        .unwrap_or_default();
    let mut desc = format!(
        "**Цель:** {}{id_suffix}\n**Вердикт:** `{}` · **Риск:** **{}%**\n**Итог:** {}",
        assessment.bot_name, assessment.verdict, assessment.risk_score, assessment.summary
    );
    if auto_banned > 0 {
        desc.push_str(&format!("\n**Глобальный авто-бан применён на серверах:** **{auto_banned}**"));
    }
    if !assessment.sources.is_empty() {
        desc.push_str(&format!("\n\n**Найденные жалобы:**\n{}", assessment.sources.join("\n")));
    }

    let embed = CreateEmbed::new()
        .title("Anti-Nuke · Проверка по Reddit и веб-источникам")
        .description(desc)
        .color(color);
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

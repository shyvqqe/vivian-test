use crate::commands::{Context, Error};
use crate::models::MemberRecord;
use chrono::{Duration, Utc};
use poise::serenity_prelude::{
    PermissionOverwrite, PermissionOverwriteType, Permissions, RoleId, Timestamp, User,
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

use crate::commands::{Context, Error};
use crate::models::MemberRecord;
use chrono::{Duration, Utc};
use poise::serenity_prelude::{RoleId, User};

/// Warn a member and record it in the audit log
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
    ctx.say(format!("Warned **{}**: {reason}", user.name)).await?;
    Ok(())
}

/// Quarantine a member with the configured jail role
#[poise::command(
    slash_command,
    prefix_command,
    guild_only,
    required_permissions = "MODERATE_MEMBERS"
)]
pub async fn jail(
    ctx: Context<'_>,
    #[description = "Member to quarantine"] user: User,
    #[description = "Duration in minutes (optional)"] minutes: Option<i64>,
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
        ctx.say("Configure a `jail_role_id` in the Vivian dashboard first.").await?;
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
    ctx.say(format!("Placed **{}** in quarantine for **{duration_mins}m**.", user.name))
        .await?;
    Ok(())
}

/// Ban a member from the server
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
        .push_audit_log(&guild_id.to_string(), "ban", &ctx.author().name, &user.name, &note)
        .await;
    ctx.say(format!("Banned **{}**.", user.name)).await?;
    Ok(())
}

/// Purge up to 100 recent messages in the current channel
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
        .messages(ctx.http(), poise::serenity_prelude::GetMessages::new().limit(amount))
        .await?;
    let ids: Vec<_> = messages.into_iter().map(|m| m.id).collect();
    let deleted = ids.len();
    if !ids.is_empty() {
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

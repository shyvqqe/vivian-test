//! Server community modules driven by the dashboard settings: welcome messages,
//! auto-role, join-burst (anti-raid) protection, invite-link filter and mod-log.

use crate::Data;
use poise::serenity_prelude as serenity;
use serde_json::Value;
use std::time::Duration;
use tokio::time::Instant;
use tracing::warn;

/// Settings of one server (defaults merged with saved values).
pub async fn settings(data: &Data, guild: serenity::GuildId) -> Value {
    let defaults = crate::web::settings_defaults();
    data.store
        .guild_settings(guild.get(), &defaults)
        .await
        .unwrap_or(defaults)
}

fn id_setting(settings: &Value, key: &str) -> Option<u64> {
    match &settings[key] {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
    .filter(|id| *id > 0)
}

/// Post a line to the server's mod-log channel, when one is configured.
pub async fn modlog(ctx: &serenity::Context, data: &Data, guild: serenity::GuildId, text: &str) {
    let settings = settings(data, guild).await;
    let Some(channel) = id_setting(&settings, "modlog_channel_id") else {
        return;
    };
    let result = serenity::ChannelId::new(channel)
        .send_message(
            &ctx.http,
            serenity::CreateMessage::new()
                .content(text.chars().take(1900).collect::<String>())
                .allowed_mentions(serenity::CreateAllowedMentions::new()),
        )
        .await;
    if let Err(error) = result {
        warn!(%error, guild_id = guild.get(), "could not write to the mod-log channel");
    }
}

fn render_welcome(template: &str, member: &serenity::Member, server: &str, count: u64) -> String {
    let template = if template.trim().is_empty() {
        "Добро пожаловать, {user}! 🎉 Ты {count}-й участник сервера {server}."
    } else {
        template
    };
    template
        .replace("{user}", &format!("<@{}>", member.user.id.get()))
        .replace("{server}", server)
        .replace("{count}", &count.to_string())
}

/// Called for every new member (needs the privileged `GUILD_MEMBERS` intent).
pub async fn on_member_add(ctx: &serenity::Context, data: &Data, member: &serenity::Member) {
    if member.user.bot {
        return;
    }
    let guild_id = member.guild_id;
    let settings = settings(data, guild_id).await;

    // --- anti-raid: too many joins in a short window -> timeout the newcomers ---
    if settings["moderate_raid_auto"] == true {
        let limit = settings["moderate_raid_join_count"].as_u64().unwrap_or(6) as usize;
        let window = Duration::from_secs(
            settings["moderate_raid_window_seconds"]
                .as_u64()
                .unwrap_or(15),
        );
        let now = Instant::now();
        let (burst, first_alert) = {
            let mut joins = data.raid_tracker.entry(guild_id.get()).or_default();
            while joins
                .front()
                .is_some_and(|(at, _)| now.duration_since(*at) > window)
            {
                joins.pop_front();
            }
            joins.push_back((now, member.user.id.get()));
            let burst = joins.len() >= limit;
            let first = burst && joins.len() == limit;
            (
                burst.then(|| joins.iter().map(|(_, id)| *id).collect::<Vec<_>>()),
                first,
            )
        };
        if let Some(recent) = burst {
            let until = serenity::Timestamp::from_unix_timestamp(
                chrono::Utc::now().timestamp() + 600,
            );
            if let Ok(until) = until {
                for id in recent {
                    // Earlier joiners of the same burst are timed out as well.
                    let _ = guild_id
                        .edit_member(
                            &ctx.http,
                            serenity::UserId::new(id),
                            serenity::EditMember::new()
                                .disable_communication_until_datetime(until)
                                .audit_log_reason("Vivian anti-raid: join burst"),
                        )
                        .await;
                }
            }
            if first_alert {
                modlog(
                    ctx,
                    data,
                    guild_id,
                    &format!(
                        "🚨 **Anti-raid:** {limit}+ участников зашли за {} сек. Новые участники получили тайм-аут на 10 минут. Проверь список участников и при необходимости включи верификацию сервера.",
                        window.as_secs()
                    ),
                )
                .await;
            }
            // Raiders do not get a welcome message or a role.
            return;
        }
    }

    // --- auto-role ---
    if settings["autorole_enabled"] == true {
        if let Some(role) = id_setting(&settings, "autorole_id") {
            if let Err(error) = member
                .add_role(&ctx.http, serenity::RoleId::new(role))
                .await
            {
                warn!(%error, guild_id = guild_id.get(), "auto-role could not be assigned (check Manage Roles and role order)");
            }
        }
    }

    // --- welcome message ---
    if settings["welcome_enabled"] == true {
        if let Some(channel) = id_setting(&settings, "welcome_channel_id") {
            let (server, count) = ctx
                .cache
                .guild(guild_id)
                .map(|g| (g.name.clone(), g.member_count))
                .unwrap_or_else(|| ("сервера".to_owned(), 0));
            let text = render_welcome(
                settings["welcome_message"].as_str().unwrap_or(""),
                member,
                &server,
                count,
            );
            let result = serenity::ChannelId::new(channel)
                .send_message(
                    &ctx.http,
                    serenity::CreateMessage::new()
                        .content(text.chars().take(1900).collect::<String>())
                        .allowed_mentions(
                            serenity::CreateAllowedMentions::new().users([member.user.id]),
                        ),
                )
                .await;
            if let Err(error) = result {
                warn!(%error, guild_id = guild_id.get(), "welcome message could not be sent");
            }
        }
    }
}

fn contains_invite(content: &str) -> bool {
    let lower = content.to_lowercase();
    ["discord.gg/", "discord.com/invite/", "discordapp.com/invite/", "dsc.gg/"]
        .iter()
        .any(|pattern| lower.contains(pattern))
}

/// Delete Discord invite links from ordinary members when the filter is on.
/// Returns `true` when the message was removed.
pub async fn invite_filter(
    ctx: &serenity::Context,
    data: &Data,
    message: &serenity::Message,
) -> bool {
    let Some(guild_id) = message.guild_id else {
        return false;
    };
    if !contains_invite(&message.content) {
        return false;
    }
    let settings = settings(data, guild_id).await;
    if settings["moderate_link_filter"] != true {
        return false;
    }
    if message.delete(&ctx.http).await.is_err() {
        return false;
    }
    let _ = data
        .store
        .log_moderation_action(
            guild_id.get(),
            data.bot_user_id,
            "invite_filter",
            Some(message.author.id.get()),
            Some(message.channel_id.get()),
            "Discord invite link",
        )
        .await;
    let _ = crate::ui::channel_message(
        ctx,
        message.channel_id,
        "Ссылки-приглашения на другие серверы здесь запрещены, сообщение удалено.",
    )
    .await;
    modlog(
        ctx,
        data,
        guild_id,
        &format!(
            "🔗 Удалена ссылка-приглашение от <@{}> в <#{}>.",
            message.author.id.get(),
            message.channel_id.get()
        ),
    )
    .await;
    true
}

#[cfg(test)]
mod tests {
    use super::contains_invite;

    #[test]
    fn invites_are_detected() {
        assert!(contains_invite("join https://discord.gg/abc123"));
        assert!(contains_invite("DISCORD.COM/INVITE/xyz"));
        assert!(!contains_invite("discord is great"));
    }
}

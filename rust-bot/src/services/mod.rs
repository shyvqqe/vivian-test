use crate::store::BotState;
use chrono::{Timelike, Utc};
use poise::serenity_prelude::{
    self as serenity, CreateEmbed, GuildId, Member, Message, RoleId, UserId,
};
use std::collections::VecDeque;

const EMBED_ACCENT: u32 = 0xBFB0D0;

fn in_quiet_hours(start: u8, end: u8, current_hour: u8) -> bool {
    if start == end {
        return false;
    }
    if start < end {
        current_hour >= start && current_hour < end
    } else {
        current_hour >= start || current_hour < end
    }
}

pub async fn handle_member_join(ctx: &serenity::Context, state: &BotState, member: &Member) {
    let guild_id_str = member.guild_id.to_string();
    let settings = state.get_or_init_guild_settings(&guild_id_str).await;
    let now_ts = Utc::now().timestamp();

    for role_str in &settings.auto_role_ids {
        if let Ok(role_id) = role_str.parse::<u64>() {
            let _ = member.add_role(&ctx.http, RoleId::new(role_id)).await;
        }
    }

    if settings.moderate_antiraid_enabled {
        let burst_count = {
            let mut windows = state.join_windows.write().await;
            let deque = windows
                .entry(guild_id_str.clone())
                .or_insert_with(VecDeque::new);
            deque.push_back(now_ts);
            while let Some(&front) = deque.front() {
                if now_ts - front > 15 {
                    deque.pop_front();
                } else {
                    break;
                }
            }
            deque.len() as i64
        };

        if burst_count >= settings.antiraid_join_threshold.max(3) {
            if let Some(jail_role) = settings
                .jail_role_id
                .as_deref()
                .and_then(|s| s.parse::<u64>().ok())
            {
                let _ = member.add_role(&ctx.http, RoleId::new(jail_role)).await;
            }
            state
                .push_audit_log(
                    &guild_id_str,
                    "antiraid_quarantine",
                    "Vivian Guard",
                    &member.user.name,
                    &format!("Join burst ({burst_count} joins in 15s)"),
                )
                .await;
        }
    }

    if settings.welcome_enabled {
        if let Some(ch_id) = settings
            .welcome_channel_id
            .as_deref()
            .and_then(|s| s.parse::<u64>().ok())
        {
            let embed = CreateEmbed::new()
                .title("Welcome to the community")
                .description(format!(
                    "Glad you're here, <@{}>. Set up your profile with `/profile`.",
                    member.user.id
                ))
                .color(EMBED_ACCENT);
            let _ = serenity::ChannelId::new(ch_id)
                .send_message(&ctx.http, serenity::CreateMessage::new().embed(embed))
                .await;
        }
    }
}

pub async fn handle_message(ctx: &serenity::Context, state: &BotState, msg: &Message) {
    if msg.author.bot {
        return;
    }
    let Some(guild_id) = msg.guild_id else {
        return;
    };
    let guild_id_str = guild_id.to_string();
    let settings = state.get_or_init_guild_settings(&guild_id_str).await;

    let is_staff = msg
        .member
        .as_ref()
        .map(|m| {
            m.roles
                .iter()
                .any(|r| settings.staff_role_ids.contains(&r.to_string()))
        })
        .unwrap_or(false);

    let lower = msg.content.to_lowercase();
    if settings.moderate_links_enabled && !is_staff {
        let hit_blocked = settings
            .blocked_domains
            .iter()
            .any(|domain| !domain.is_empty() && lower.contains(&domain.to_lowercase()));
        if hit_blocked {
            let _ = msg.delete(&ctx.http).await;
            state
                .push_audit_log(
                    &guild_id_str,
                    "blocked_link_removed",
                    "Vivian Automod",
                    &msg.author.name,
                    "Matched blocked domain list",
                )
                .await;
            return;
        }
    }

    if settings.moderate_spam_enabled && !is_staff && !msg.content.trim().is_empty() {
        let now_ts = Utc::now().timestamp();
        let key = format!("{guild_id_str}:{}", msg.author.id);
        let is_spam = {
            let mut dedup = state.msg_dedup.write().await;
            let deque = dedup.entry(key).or_insert_with(VecDeque::new);
            deque.push_back((now_ts, lower.clone()));
            while let Some((ts, _)) = deque.front() {
                if now_ts - *ts > 8 {
                    deque.pop_front();
                } else {
                    break;
                }
            }
            let same_count = deque.iter().filter(|(_, txt)| *txt == lower).count();
            deque.len() >= 6 || same_count >= 4
        };

        if is_spam {
            let _ = msg.delete(&ctx.http).await;
            state
                .push_audit_log(
                    &guild_id_str,
                    "spam_purged",
                    "Vivian Automod",
                    &msg.author.name,
                    "Rapid duplicate or flood messages",
                )
                .await;
            return;
        }
    }

    if settings.quiet_hours.enabled
        && !is_staff
        && in_quiet_hours(
            settings.quiet_hours.start_hour,
            settings.quiet_hours.end_hour,
            Utc::now().hour() as u8,
        )
        && msg.content.len() > 700
    {
        let _ = msg.delete(&ctx.http).await;
        return;
    }

    if let Some(new_level) = state
        .award_message_xp(
            &guild_id_str,
            &msg.author.id.to_string(),
            &msg.author.name,
            msg.author.avatar_url(),
        )
        .await
    {
        let target_channel = settings
            .level_up_channel_id
            .as_deref()
            .and_then(|s| s.parse::<u64>().ok())
            .map(serenity::ChannelId::new)
            .unwrap_or(msg.channel_id);
        let embed = CreateEmbed::new()
            .title("Level up")
            .description(format!(
                "<@{}> reached **Level {new_level}**.",
                msg.author.id
            ))
            .color(EMBED_ACCENT);
        let _ = target_channel
            .send_message(&ctx.http, serenity::CreateMessage::new().embed(embed))
            .await;
    }
}

pub fn spawn_background_tasks(ctx: serenity::Context, state: BotState) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(30));
        loop {
            interval.tick().await;
            let now = Utc::now();
            let mut expired: Vec<(GuildId, UserId, RoleId)> = Vec::new();

            {
                let mut guard = state.db.write().await;
                for (guild_id_str, guild) in guard.guilds.iter_mut() {
                    let Ok(gid) = guild_id_str.parse::<u64>() else {
                        continue;
                    };
                    let Some(jail_role_id) = guild
                        .settings
                        .jail_role_id
                        .as_deref()
                        .and_then(|s| s.parse::<u64>().ok())
                    else {
                        continue;
                    };

                    for (uid_str, member) in guild.members.iter_mut() {
                        if let Some(until) = member.jailed_until {
                            if until <= now {
                                member.jailed_until = None;
                                if let Ok(uid) = uid_str.parse::<u64>() {
                                    expired.push((
                                        GuildId::new(gid),
                                        UserId::new(uid),
                                        RoleId::new(jail_role_id),
                                    ));
                                }
                            }
                        }
                    }
                }
            }

            for (gid, uid, role_id) in expired {
                let _ = ctx
                    .http
                    .remove_member_role(gid, uid, role_id, Some("Jail duration expired"))
                    .await;
                let _ = state.persist().await;
            }
        }
    });
}

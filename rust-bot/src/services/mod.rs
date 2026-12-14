use crate::cards;
use crate::config::AppConfig;
use crate::store::BotState;
use anyhow::{anyhow, Result};
use chrono::{Timelike, Utc};
use poise::serenity_prelude::{
    self as serenity, CreateAttachment, CreateEmbed, CreateMessage, GuildId, Member, Message,
    RoleId, UserId,
};
use serde_json::{json, Value};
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

pub async fn ask_vivian_ai(
    state: &BotState,
    api_key: &str,
    guild_id: &str,
    scope_key: &str,
    user_id: &str,
    user_name: &str,
    guild_name: &str,
    prompt: &str,
) -> Result<String> {
    let trimmed = prompt.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("Пустой вопрос."));
    }

    let (currency, level, balance) = {
        let guard = state.db.read().await;
        let guild = guard.guilds.get(guild_id);
        let currency = guild
            .map(|g| g.settings.currency_name.clone())
            .unwrap_or_else(|| "Stardust".to_string());
        let (lvl, bal) = guild
            .and_then(|g| g.members.get(user_id))
            .map(|m| (m.level, m.balance))
            .unwrap_or((1, 0));
        (currency, lvl, bal)
    };

    let history_turns: Vec<(String, String)> = {
        let guard = state.ai_history.read().await;
        guard.get(scope_key).cloned().unwrap_or_default()
    };

    let system_text = format!(
        "Ты Vivian — умный, дружелюбный и лаконичный ИИ-помощник Discord-сервера \"{guild_name}\". \
         Отвечай на языке пользователя (обычно русский или английский), по делу и не длиннее 1700 символов. \
         Собеседник: {user_name} (уровень {level}, баланс {balance} {currency}). \
         Команды бота: /play (музыка YouTube/SoundCloud/Spotify/Яндекс), /voice (озвучка текста в войсе), \
         /profile (графическая карточка профиля), /daily, /leaderboard, /wall_post, /ask, /help."
    );

    let mut contents: Vec<Value> = history_turns
        .into_iter()
        .map(|(role, text)| {
            json!({
                "role": role,
                "parts": [{ "text": text }]
            })
        })
        .collect();
    contents.push(json!({
        "role": "user",
        "parts": [{ "text": trimmed }]
    }));

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent?key={api_key}"
    );
    let body = json!({
        "systemInstruction": {
            "parts": [{ "text": system_text }]
        },
        "contents": contents
    });

    let resp = state.http_client.post(url).json(&body).send().await?;
    if !resp.status().is_success() {
        return Err(anyhow!("AI service status {}", resp.status()));
    }

    let payload: Value = resp.json().await?;
    let answer = payload["candidates"][0]["content"]["parts"][0]["text"]
        .as_str()
        .unwrap_or("")
        .trim()
        .chars()
        .take(1900)
        .collect::<String>();

    if answer.is_empty() {
        return Err(anyhow!("Пустой ответ ИИ."));
    }

    {
        let mut guard = state.ai_history.write().await;
        if guard.len() > 200 && !guard.contains_key(scope_key) {
            if let Some(first_key) = guard.keys().next().cloned() {
                guard.remove(&first_key);
            }
        }
        let turns = guard.entry(scope_key.to_string()).or_default();
        turns.push(("user".to_string(), trimmed.to_string()));
        turns.push(("model".to_string(), answer.clone()));
        if turns.len() > 16 {
            let drain_count = turns.len() - 16;
            turns.drain(0..drain_count);
        }
    }

    state
        .record_qa_entry(guild_id, trimmed, &answer, user_name)
        .await;

    Ok(answer)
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
            let (guild_name, member_count) = {
                if let Some(cached) = ctx.cache.guild(member.guild_id) {
                    (cached.name.clone(), cached.member_count.max(1))
                } else {
                    ("Discord Server".to_string(), 1)
                }
            };

            let card_bytes = cards::render_welcome_card(
                &state.http_client,
                &member.user.name,
                &guild_name,
                member_count,
                member.user.avatar_url().as_deref(),
            )
            .await;

            let mut embed = CreateEmbed::new()
                .title("Welcome to the community")
                .description(format!(
                    "Glad you're here, <@{}>. Set up your profile with `/profile`.",
                    member.user.id
                ))
                .color(EMBED_ACCENT);

            let mut msg_builder = CreateMessage::new();
            if let Some(bytes) = card_bytes {
                embed = embed.image("attachment://welcome.png");
                msg_builder = msg_builder.add_file(CreateAttachment::bytes(bytes, "welcome.png"));
            }
            msg_builder = msg_builder.embed(embed);

            let _ = serenity::ChannelId::new(ch_id)
                .send_message(&ctx.http, msg_builder)
                .await;
        }
    }
}

pub async fn handle_message(
    ctx: &serenity::Context,
    state: &BotState,
    config: &AppConfig,
    msg: &Message,
) {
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

    if settings.ai_assistant_enabled && !msg.content.trim().starts_with('!') {
        if let Some(api_key) = config.gemini_api_key.as_deref() {
            let bot_id = ctx.cache.current_user().id;
            let in_ai_channel = settings.ai_channel_id.as_deref()
                == Some(msg.channel_id.to_string().as_str());
            let is_mentioned = msg.mentions.iter().any(|u| u.id == bot_id);
            let is_reply_to_bot = msg
                .referenced_message
                .as_ref()
                .map(|r| r.author.id == bot_id)
                .unwrap_or(false);

            if in_ai_channel || is_mentioned || is_reply_to_bot {
                let mention_a = format!("<@{bot_id}>");
                let mention_b = format!("<@!{bot_id}>");
                let cleaned = msg
                    .content
                    .replace(&mention_a, "")
                    .replace(&mention_b, "")
                    .trim()
                    .to_string();

                if !cleaned.is_empty() {
                    let guild_name = ctx
                        .cache
                        .guild(guild_id)
                        .map(|g| g.name.clone())
                        .unwrap_or_else(|| "Discord Server".to_string());
                    let _ = msg.channel_id.broadcast_typing(&ctx.http).await;
                    let scope = format!("{guild_id_str}:{}", msg.channel_id);
                    if let Ok(answer) = ask_vivian_ai(
                        state,
                        api_key,
                        &guild_id_str,
                        &scope,
                        &msg.author.id.to_string(),
                        &msg.author.name,
                        &guild_name,
                        &cleaned,
                    )
                    .await
                    {
                        let _ = msg.reply(&ctx.http, answer).await;
                    }
                }
            }
        }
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

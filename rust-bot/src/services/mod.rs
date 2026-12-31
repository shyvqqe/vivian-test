use crate::cards;
use crate::config::AppConfig;
use crate::models::MemberRecord;
use crate::security;
use crate::store::BotState;
use anyhow::{anyhow, Result};
use chrono::{Duration, Timelike, Utc};
use poise::serenity_prelude::{
    self as serenity, AuditLogEntry, CreateAttachment, CreateEmbed, CreateMessage, GuildId,
    Member, Message, RoleId, UserId,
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
         Команды бота: /play (музыка), /voice (озвучка текста в войсе через Fish Audio), /image (генерация картинок), \
         /profile (графическая карточка), /poker, /blackjack, /slots, /roulette, /coinflip, /scan (VirusTotal), /threatcheck (Anti-Nuke), /ask, /help."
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

    let url = "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent";
    let body = json!({
        "systemInstruction": {
            "parts": [{ "text": system_text }]
        },
        "contents": contents
    });

    let resp = state
        .http_client
        .post(url)
        .header("x-goog-api-key", api_key)
        .json(&body)
        .send()
        .await?;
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

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(((input.len() + 2) / 3) * 4);
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i];
        let has_b1 = i + 1 < input.len();
        let has_b2 = i + 2 < input.len();
        let b1 = if has_b1 { input[i + 1] } else { 0 };
        let b2 = if has_b2 { input[i + 2] } else { 0 };

        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        out.push(if has_b1 {
            TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if has_b2 {
            TABLE[(b2 & 0x3f) as usize] as char
        } else {
            '='
        });
        i += 3;
    }
    out
}

fn decode_base64(input: &str) -> Result<Vec<u8>> {
    fn val(c: u8) -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' | b'-' => Some(62),
            b'/' | b'_' => Some(63),
            _ => None,
        }
    }

    let cleaned: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    let mut out = Vec::with_capacity((cleaned.len() / 4) * 3);
    let mut buf = [0u8; 4];
    let mut count = 0usize;

    for b in cleaned {
        if b == b'=' {
            break;
        }
        let Some(v) = val(b) else {
            return Err(anyhow!("Invalid base64 character"));
        };
        buf[count] = v;
        count += 1;
        if count == 4 {
            out.push((buf[0] << 2) | (buf[1] >> 4));
            out.push((buf[1] << 4) | (buf[2] >> 2));
            out.push((buf[2] << 6) | buf[3]);
            count = 0;
        }
    }

    if count == 2 {
        out.push((buf[0] << 2) | (buf[1] >> 4));
    } else if count == 3 {
        out.push((buf[0] << 2) | (buf[1] >> 4));
        out.push((buf[1] << 4) | (buf[2] >> 2));
    }

    Ok(out)
}

pub async fn generate_vivian_image(
    http: &reqwest::Client,
    api_key: &str,
    prompt: &str,
    aspect_ratio: &str,
    reference: Option<(&[u8], &str)>,
) -> Result<(Vec<u8>, String, Option<String>)> {
    let trimmed = prompt.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("Укажи описание картинки."));
    }

    let mut parts = Vec::new();
    if let Some((img_bytes, mime)) = reference {
        parts.push(json!({
            "inlineData": {
                "mimeType": mime,
                "data": encode_base64(img_bytes),
            }
        }));
    }
    parts.push(json!({ "text": trimmed }));

    let body = json!({
        "contents": { "parts": parts },
        "generationConfig": {
            "imageConfig": {
                "aspectRatio": aspect_ratio
            }
        }
    });

    let models = ["gemini-3.1-flash-lite-image", "gemini-2.5-flash-image"];
    let mut last_err = String::new();

    for model in models {
        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
        );
        let resp = http
            .post(url)
            .header("x-goog-api-key", api_key)
            .json(&body)
            .timeout(std::time::Duration::from_secs(60))
            .send()
            .await?;

        let status = resp.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            last_err = format!("Model {model} returned 404");
            continue;
        }
        if !status.is_success() {
            let err_body = resp.text().await.unwrap_or_default();
            if status.as_u16() == 403 || status.as_u16() == 429 {
                return Err(anyhow!(
                    "Генерация изображений требует платный тариф/квоту у GEMINI_API_KEY (HTTP {status})."
                ));
            }
            return Err(anyhow!("Gemini image API HTTP {status}: {}", err_body.chars().take(180).collect::<String>()));
        }

        let payload: Value = resp.json().await?;
        let mut caption: Option<String> = None;
        if let Some(res_parts) = payload["candidates"][0]["content"]["parts"].as_array() {
            for p in res_parts {
                if p["thought"].as_bool() == Some(true) {
                    continue;
                }
                if let Some(txt) = p["text"].as_str() {
                    let t = txt.trim();
                    if !t.is_empty() {
                        caption = Some(t.chars().take(300).collect());
                    }
                }
                if let Some(b64) = p["inlineData"]["data"].as_str() {
                    let mime = p["inlineData"]["mimeType"]
                        .as_str()
                        .unwrap_or("image/png")
                        .to_string();
                    let bytes = decode_base64(b64)?;
                    return Ok((bytes, mime, caption));
                }
            }
        }
        last_err = "Модель не вернула изображение в ответе.".to_string();
    }

    Err(anyhow!("{last_err}"))
}

pub async fn handle_member_join(
    ctx: &serenity::Context,
    state: &BotState,
    config: &AppConfig,
    member: &Member,
) {
    let guild_id_str = member.guild_id.to_string();
    let settings = state.get_or_init_guild_settings(&guild_id_str).await;
    let now_ts = Utc::now().timestamp();

    if member.user.bot && settings.nukeguard_enabled {
        let assessment = security::investigate_bot_threat(
            state,
            config,
            Some(&member.user.id.to_string()),
            &member.user.name,
            false,
        )
        .await;
        if assessment.is_malicious {
            let _ = security::ban_threat_everywhere(
                ctx,
                state,
                member.user.id,
                &member.user.name,
                &assessment.summary,
                &assessment.sources,
            )
            .await;
            return;
        }
    }

    let mut skip_auto_roles = false;
    if !member.user.bot && settings.moderate_newcomer_days > 0 {
        let created_ts = member.user.created_at().unix_timestamp();
        let age_days = ((now_ts - created_ts).max(0)) / 86_400;
        if age_days < settings.moderate_newcomer_days {
            let action = settings.moderate_newcomer_action.to_lowercase();
            let reason = format!(
                "Аккаунту {} дн. (минимум для сервера: {} дн.)",
                age_days, settings.moderate_newcomer_days
            );
            let mut log_title = "Фильтр новорегов · Предупреждение";
            let mut log_action = "newcomer_flagged";

            if action == "kick" {
                let _ = member
                    .guild_id
                    .kick_with_reason(&ctx.http, member.user.id, &reason)
                    .await;
                log_title = "Фильтр новорегов · Кик";
                log_action = "newcomer_kick";
            } else if action == "ban" {
                let _ = member
                    .guild_id
                    .ban_with_reason(&ctx.http, member.user.id, 0, &reason)
                    .await;
                log_title = "Фильтр новорегов · Бан";
                log_action = "newcomer_ban";
            } else if action == "jail" {
                if let Some(jail_role) = settings
                    .jail_role_id
                    .as_deref()
                    .and_then(|s| s.parse::<u64>().ok())
                {
                    let _ = member.add_role(&ctx.http, RoleId::new(jail_role)).await;
                }
                let mins = settings.jail_duration_minutes.max(1);
                {
                    let mut guard = state.db.write().await;
                    let guild = guard.guilds.entry(guild_id_str.clone()).or_default();
                    let rec = guild
                        .members
                        .entry(member.user.id.to_string())
                        .or_insert_with(|| MemberRecord {
                            id: member.user.id.to_string(),
                            display_name: member.user.name.clone(),
                            public_profile: true,
                            level: 1,
                            xp_required: 150,
                            ..Default::default()
                        });
                    rec.jailed_until = Some(Utc::now() + Duration::minutes(mins));
                }
                skip_auto_roles = true;
                log_title = "Фильтр новорегов · Карантин";
                log_action = "newcomer_quarantine";
            }

            state
                .push_audit_log(
                    &guild_id_str,
                    log_action,
                    "Vivian Newcomer Guard",
                    &member.user.name,
                    &reason,
                )
                .await;

            if let Some(ch_id) = settings
                .log_channel_id
                .as_deref()
                .and_then(|s| s.parse::<u64>().ok())
            {
                let embed = CreateEmbed::new()
                    .title(log_title)
                    .description(format!(
                        "<@{}> (`{}`) · {reason}",
                        member.user.id, member.user.id
                    ))
                    .color(0xE05A6D);
                let _ = serenity::ChannelId::new(ch_id)
                    .send_message(&ctx.http, CreateMessage::new().embed(embed))
                    .await;
            }

            if action == "kick" || action == "ban" {
                return;
            }
        }
    }

    if !skip_auto_roles {
        for role_str in &settings.auto_role_ids {
            if let Ok(role_id) = role_str.parse::<u64>() {
                let _ = member.add_role(&ctx.http, RoleId::new(role_id)).await;
            }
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

    if settings.virustotal_enabled && !is_staff {
        if let Some(vt_key) = config.virustotal_api_key.as_deref() {
            if let Some(report) = security::auto_check_message_virustotal(state, vt_key, msg).await {
                let _ = msg.delete(&ctx.http).await;
                let warn_desc = format!(
                    "Сообщение <@{}> удалено: VirusTotal обнаружил угрозу (`{}`).\n\
                     Malicious: **{}** · Suspicious: **{}**\n[Отчёт VirusTotal]({})",
                    msg.author.id,
                    report.target_label,
                    report.malicious,
                    report.suspicious,
                    report.permalink
                );
                let embed = CreateEmbed::new()
                    .title("VirusTotal · Опасный файл или ссылка")
                    .description(&warn_desc)
                    .color(0xE05A6D);
                let _ = msg
                    .channel_id
                    .send_message(&ctx.http, CreateMessage::new().embed(embed.clone()))
                    .await;
                if let Some(ch_id) = settings
                    .log_channel_id
                    .as_deref()
                    .and_then(|s| s.parse::<u64>().ok())
                {
                    let _ = serenity::ChannelId::new(ch_id)
                        .send_message(&ctx.http, CreateMessage::new().embed(embed))
                        .await;
                }
                state
                    .push_audit_log(
                        &guild_id_str,
                        "virustotal_threat_blocked",
                        "Vivian Security",
                        &msg.author.name,
                        &format!("VT malicious={} ({})", report.malicious, report.target_label),
                    )
                    .await;
                return;
            }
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

pub async fn handle_audit_log_entry(
    ctx: &serenity::Context,
    state: &BotState,
    config: &AppConfig,
    entry: &AuditLogEntry,
    guild_id: GuildId,
) {
    let guild_id_str = guild_id.to_string();
    let settings = state.get_or_init_guild_settings(&guild_id_str).await;
    if !settings.nukeguard_enabled {
        return;
    }

    let action_code = serde_json::to_value(&entry.action)
        .ok()
        .and_then(|v| v.as_u64());

    if action_code == Some(28) {
        if let Some(target_generic) = entry.target_id {
            let target_uid = UserId::new(target_generic.get());
            if target_uid != ctx.cache.current_user().id {
                if let Ok(user) = target_uid.to_user(&ctx.http).await {
                    if user.bot {
                        let assessment = security::investigate_bot_threat(
                            state,
                            config,
                            Some(&user.id.to_string()),
                            &user.name,
                            false,
                        )
                        .await;
                        if assessment.is_malicious {
                            let _ = security::ban_threat_everywhere(
                                ctx,
                                state,
                                user.id,
                                &user.name,
                                &assessment.summary,
                                &assessment.sources,
                            )
                            .await;
                        }
                    }
                }
            }
        }
        return;
    }

    if !matches!(action_code, Some(12 | 20 | 22 | 32 | 50)) {
        return;
    }

    let bot_self_id = ctx.cache.current_user().id;
    let owner_id = ctx.cache.guild(guild_id).map(|g| g.owner_id);
    if entry.user_id == bot_self_id || Some(entry.user_id) == owner_id {
        return;
    }

    let now_ts = Utc::now().timestamp();
    let key = format!("{guild_id_str}:{}", entry.user_id);
    let burst = {
        let mut windows = state.nuke_windows.write().await;
        let deque = windows.entry(key.clone()).or_insert_with(VecDeque::new);
        deque.push_back(now_ts);
        while let Some(&front) = deque.front() {
            if now_ts - front > 15 {
                deque.pop_front();
            } else {
                break;
            }
        }
        let len = deque.len();
        if len >= 3 {
            deque.clear();
        }
        len
    };

    if burst >= 3 {
        let actor_user = entry.user_id.to_user(&ctx.http).await.ok();
        let actor_name = actor_user
            .as_ref()
            .map(|u| u.name.clone())
            .unwrap_or_else(|| entry.user_id.to_string());
        let is_bot = actor_user.as_ref().map(|u| u.bot).unwrap_or(false);
        let reason = format!(
            "Vivian Anti-Nuke: массовое удаление каналов/ролей или баны ({burst} действий за 15с)"
        );

        let _ = guild_id
            .ban_with_reason(&ctx.http, entry.user_id, 0, &reason)
            .await;

        state
            .push_audit_log(
                &guild_id_str,
                "nukeguard_mass_action_ban",
                "Vivian Anti-Nuke",
                &actor_name,
                &reason,
            )
            .await;

        if is_bot {
            security::record_global_malicious(
                state,
                Some(&entry.user_id.to_string()),
                &actor_name,
                100,
                &reason,
                &[],
            )
            .await;
            let _ = security::ban_threat_everywhere(
                ctx,
                state,
                entry.user_id,
                &actor_name,
                &reason,
                &[],
            )
            .await;
        } else if let Some(ch_id) = settings
            .log_channel_id
            .as_deref()
            .and_then(|s| s.parse::<u64>().ok())
        {
            let embed = CreateEmbed::new()
                .title("Anti-Nuke · Попытка сноса остановлена")
                .description(format!(
                    "**{actor_name}** (`{}`) забанен за массовые деструктивные действия за 15 секунд.",
                    entry.user_id
                ))
                .color(0xE05A6D);
            let _ = serenity::ChannelId::new(ch_id)
                .send_message(&ctx.http, CreateMessage::new().embed(embed))
                .await;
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

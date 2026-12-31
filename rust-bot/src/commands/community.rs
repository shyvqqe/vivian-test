use crate::cards;
use crate::commands::{Context, Error};
use crate::models::{MemberRecord, MemberStub, WallPost};
use crate::services;
use chrono::{Datelike, Utc};
use poise::serenity_prelude::{Attachment, CreateAttachment, CreateEmbed, User, UserId};

const EMBED_ACCENT: u32 = 0xBFB0D0;

#[doc = "View level, XP, and currency balance with graphical profile card"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn profile(
    ctx: Context<'_>,
    #[description = "Target member"] user: Option<User>,
) -> Result<(), Error> {
    ctx.defer().await?;
    let target = user.as_ref().unwrap_or_else(|| ctx.author());
    let guild_id = ctx.guild_id().unwrap().to_string();
    let guild_name_cache = ctx.guild().map(|g| g.name.clone());
    let state = &ctx.data().state;
    let (currency, record, rank_pos, guild_name) = {
        let guard = state.db.read().await;
        let guild = guard.guilds.get(&guild_id);
        let currency = guild
            .map(|g| g.settings.currency_name.clone())
            .unwrap_or_else(|| "Stardust".to_string());
        let gname = guild_name_cache
            .or_else(|| guild.and_then(|g| g.name.clone()))
            .unwrap_or_else(|| "Discord Server".to_string());
        let target_id = target.id.to_string();
        let record = guild
            .and_then(|g| g.members.get(&target_id))
            .cloned()
            .unwrap_or_else(|| MemberRecord {
                id: target_id.clone(),
                display_name: target.name.clone(),
                level: 1,
                xp_required: 150,
                ..Default::default()
            });
        let rank_pos = guild.and_then(|g| {
            let mut ordered: Vec<(&String, u64)> = g
                .members
                .iter()
                .map(|(id, m)| (id, m.total_xp))
                .collect();
            ordered.sort_by(|a, b| b.1.cmp(&a.1));
            ordered
                .iter()
                .position(|(id, _)| *id == &target_id)
                .map(|idx| idx + 1)
        });
        (currency, record, rank_pos, gname)
    };

    let status_line = [
        record.mood.as_deref().unwrap_or("").trim(),
        record.status_text.as_deref().unwrap_or("").trim(),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" · ");

    let mut desc = format!(
        "Level **{}** · **{} / {} XP** · **{} {}**\nMessages: **{}** · Friends: **{}**",
        record.level,
        record.xp_into,
        record.xp_required.max(1),
        record.balance,
        currency,
        record.messages,
        record.friends.len()
    );
    if !status_line.is_empty() {
        desc = format!("{status_line}\n\n{desc}");
    }
    if let Some(partner) = &record.relationship {
        desc.push_str(&format!("\nPartner: **{}**", partner.display_name));
    }
    if !record.badges.is_empty() {
        desc.push_str(&format!("\nBadges: {}", record.badges.join(" · ")));
    }
    if ctx.data().config.enable_web {
        let profile_url = format!(
            "{}/profile/{}/{}",
            ctx.data().config.public_site_url.trim_end_matches('/'),
            guild_id,
            target.id
        );
        desc.push_str(&format!("\nProfile: {profile_url}"));
    }

    let card_bytes = cards::render_profile_card(
        &state.http_client,
        &record,
        &guild_name,
        &currency,
        rank_pos,
        target.avatar_url().as_deref(),
    )
    .await;

    let mut embed = CreateEmbed::new()
        .title(format!("{} · Profile", record.display_name))
        .description(desc)
        .color(EMBED_ACCENT);

    let mut reply = poise::CreateReply::default();
    if let Some(bytes) = card_bytes {
        embed = embed.image("attachment://profile.png");
        reply = reply.attachment(CreateAttachment::bytes(bytes, "profile.png"));
    }
    ctx.send(reply.embed(embed)).await?;
    Ok(())
}

#[doc = "Render an adaptive frosted glass card synced to your avatar"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn card(
    ctx: Context<'_>,
    #[description = "Target member"] user: Option<User>,
) -> Result<(), Error> {
    ctx.defer().await?;
    let target = user.as_ref().unwrap_or_else(|| ctx.author());
    let guild_id = ctx.guild_id().unwrap().to_string();
    let guild_name_cache = ctx.guild().map(|g| g.name.clone());
    let state = &ctx.data().state;
    let (currency, record, rank_pos, guild_name) = {
        let guard = state.db.read().await;
        let guild = guard.guilds.get(&guild_id);
        let currency = guild
            .map(|g| g.settings.currency_name.clone())
            .unwrap_or_else(|| "Stardust".to_string());
        let gname = guild_name_cache
            .or_else(|| guild.and_then(|g| g.name.clone()))
            .unwrap_or_else(|| "Discord Server".to_string());
        let target_id = target.id.to_string();
        let record = guild
            .and_then(|g| g.members.get(&target_id))
            .cloned()
            .unwrap_or_else(|| MemberRecord {
                id: target_id.clone(),
                display_name: target.name.clone(),
                handle: Some(target.name.clone()),
                level: 1,
                xp_required: 150,
                ..Default::default()
            });
        let rank_pos = guild.and_then(|g| {
            let mut ordered: Vec<(&String, u64)> = g
                .members
                .iter()
                .map(|(id, m)| (id, m.total_xp))
                .collect();
            ordered.sort_by(|a, b| b.1.cmp(&a.1));
            ordered
                .iter()
                .position(|(id, _)| *id == &target_id)
                .map(|idx| idx + 1)
        });
        (currency, record, rank_pos, gname)
    };

    let card_bytes = cards::render_profile_card(
        &state.http_client,
        &record,
        &guild_name,
        &currency,
        rank_pos,
        target.avatar_url().as_deref(),
    )
    .await;

    let mut reply = poise::CreateReply::default();
    if let Some(bytes) = card_bytes {
        reply = reply.attachment(CreateAttachment::bytes(bytes, "card.png"));
    } else {
        reply = reply.content("Не удалось отрисовать карточку.");
    }
    ctx.send(reply).await?;
    Ok(())
}

fn format_approx_reg_ru(dt: chrono::DateTime<Utc>) -> String {
    let month = match dt.month() {
        1 => "Январь",
        2 => "Февраль",
        3 => "Март",
        4 => "Апрель",
        5 => "Май",
        6 => "Июнь",
        7 => "Июль",
        8 => "Август",
        9 => "Сентябрь",
        10 => "Октябрь",
        11 => "Ноябрь",
        12 => "Декабрь",
        _ => "Январь",
    };
    format!("Приблизительно {month} {}", dt.year())
}

#[derive(Default)]
struct SensorLookup {
    synced: bool,
    challenge: bool,
    name: Option<String>,
    bio: Option<String>,
    groups_total: u64,
    total_messages: u64,
    group_messages: u64,
    name_changes: u32,
    handle_changes: u32,
    public_groups: Vec<String>,
}

fn is_valid_snowflake(id: &str) -> bool {
    let trimmed = id.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 20
        && !trimmed.starts_with('0')
        && trimmed.chars().all(|c| c.is_ascii_digit())
}

fn clean_sensor_text(raw: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(raw.len().min(max_chars));
    let mut in_tag = false;
    let mut last_space = true;
    for ch in raw.chars() {
        if ch == '<' {
            in_tag = true;
            continue;
        }
        if ch == '>' {
            in_tag = false;
            continue;
        }
        if in_tag || ch.is_control() {
            continue;
        }
        if ch.is_whitespace() {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(ch);
            last_space = false;
        }
        if out.chars().count() >= max_chars {
            break;
        }
    }
    out.trim().to_string()
}

fn parse_sensor_value(val: &serde_json::Value) -> SensorLookup {
    let root = val
        .pointer("/props/pageProps/user")
        .or_else(|| val.pointer("/props/pageProps/profile"))
        .or_else(|| val.pointer("/props/pageProps"))
        .unwrap_or(val);

    let mut out = SensorLookup {
        synced: true,
        ..Default::default()
    };
    out.name = root
        .get("display_name")
        .or_else(|| root.get("name"))
        .or_else(|| root.get("global_name"))
        .and_then(|v| v.as_str())
        .map(|s| clean_sensor_text(s, 64))
        .filter(|s| !s.is_empty());
    out.bio = root
        .get("bio")
        .or_else(|| root.get("about"))
        .or_else(|| root.get("status"))
        .and_then(|v| v.as_str())
        .map(|s| clean_sensor_text(s, 200))
        .filter(|s| !s.is_empty());
    out.groups_total = root
        .get("groups_total")
        .or_else(|| root.get("guilds_count"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    out.total_messages = root
        .get("total_messages")
        .or_else(|| root.get("messages"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    out.group_messages = root
        .get("group_messages")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    out.name_changes = root
        .get("name_changes")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    out.handle_changes = root
        .get("handle_changes")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;

    if let Some(arr) = root
        .get("public_groups")
        .or_else(|| root.get("groups"))
        .or_else(|| root.get("guilds"))
        .or_else(|| root.get("servers"))
        .and_then(|v| v.as_array())
    {
        for item in arr.iter().take(25) {
            let name_opt = item.as_str().or_else(|| {
                item.get("guild_name")
                    .or_else(|| item.get("name"))
                    .or_else(|| item.get("title"))
                    .and_then(|v| v.as_str())
            });
            if let Some(raw_name) = name_opt {
                let cleaned = clean_sensor_text(raw_name, 80);
                if !cleaned.is_empty() && !out.public_groups.contains(&cleaned) {
                    out.public_groups.push(cleaned);
                }
            }
        }
    }
    out
}

async fn query_discord_sensor(id: &str) -> SensorLookup {
    if !is_valid_snowflake(id) {
        return SensorLookup::default();
    }
    let Ok(client) = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_millis(3500))
        .build()
    else {
        return SensorLookup::default();
    };

    let endpoints = [
        format!("https://discord-sensor.com/users/{id}"),
        format!("https://discord-sensor.com/user/{id}"),
        format!("https://discord-sensor.com/api/users/{id}"),
    ];
    let mut saw_challenge = false;

    for url in endpoints {
        let req = client
            .get(&url)
            .header(
                "User-Agent",
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
            )
            .header("Accept", "application/json, text/html;q=0.9")
            .header("Accept-Language", "ru-RU,ru;q=0.9,en;q=0.8")
            .header("Referer", "https://discord-sensor.com/");
        let Ok(resp) = req.send().await else {
            continue;
        };
        if resp.status().as_u16() == 403 {
            saw_challenge = true;
            continue;
        }
        if !resp.status().is_success() {
            continue;
        }
        let Ok(bytes) = resp.bytes().await else {
            continue;
        };
        let slice = &bytes[..bytes.len().min(256 * 1024)];
        let text = String::from_utf8_lossy(slice);
        if text.contains("cf_chl_opt") || text.contains("Just a moment") {
            saw_challenge = true;
            continue;
        }
        if let Ok(json_val) = serde_json::from_str::<serde_json::Value>(text.trim()) {
            return parse_sensor_value(&json_val);
        }
        if let Some(start) = text.find("id=\"__NEXT_DATA__\"") {
            if let Some(gt) = text[start..].find('>') {
                let rest = &text[start + gt + 1..];
                if let Some(end) = rest.find("</script>") {
                    if let Ok(json_val) = serde_json::from_str::<serde_json::Value>(rest[..end].trim()) {
                        return parse_sensor_value(&json_val);
                    }
                }
            }
        }
    }

    SensorLookup {
        challenge: saw_challenge,
        ..Default::default()
    }
}

fn snowflake_created_dt(id: &str) -> chrono::DateTime<Utc> {
    if let Ok(raw) = id.parse::<u64>() {
        let ms = (raw >> 22).saturating_add(1_420_070_400_000);
        let secs = (ms / 1000) as i64;
        if let Some(dt) = chrono::DateTime::from_timestamp(secs, 0) {
            return dt;
        }
    }
    Utc::now()
}

#[doc = "Analyze a member via /info @user or numeric ID and sync groups from discord-sensor.com"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn info(
    ctx: Context<'_>,
    #[description = "Target member (@user)"] user: Option<User>,
    #[description = "Or numeric Discord ID for discord-sensor.com lookup"] user_id: Option<String>,
) -> Result<(), Error> {
    ctx.defer().await?;
    let explicit_id = user_id
        .as_deref()
        .map(|s| {
            s.trim()
                .trim_start_matches("<@!")
                .trim_start_matches("<@")
                .trim_end_matches('>')
                .to_string()
        })
        .filter(|s| is_valid_snowflake(s));

    let (target_id, fallback_name, avatar_url, created_dt) = if let Some(ref id_str) = explicit_id {
        let fetched_user = if let Ok(raw_num) = id_str.parse::<u64>() {
            ctx.http().get_user(UserId::new(raw_num)).await.ok()
        } else {
            None
        };
        let (fname, av) = if let Some(u) = fetched_user {
            (
                u.global_name.clone().unwrap_or_else(|| u.name.clone()),
                u.avatar_url(),
            )
        } else {
            (
                format!("User {}", &id_str[id_str.len().saturating_sub(4)..]),
                None,
            )
        };
        (id_str.clone(), fname, av, snowflake_created_dt(id_str))
    } else {
        let target = user.as_ref().unwrap_or_else(|| ctx.author());
        let dt = chrono::DateTime::from_timestamp(target.id.created_at().unix_timestamp(), 0)
            .unwrap_or_else(Utc::now);
        (
            target.id.to_string(),
            target
                .global_name
                .clone()
                .unwrap_or_else(|| target.name.clone()),
            target.avatar_url(),
            dt,
        )
    };

    let reg_label = format_approx_reg_ru(created_dt);
    let sensor = query_discord_sensor(&target_id).await;

    let (
        display_name,
        bio_text,
        groups_total,
        total_messages,
        group_messages,
        name_changes,
        handle_changes,
        public_groups,
    ) = {
        let guard = ctx.data().state.db.read().await;
        let mut groups_total: u64 = 0;
        let mut total_messages: u64 = 0;
        let mut name_changes: u32 = 0;
        let mut handle_changes: u32 = 0;
        let mut best_name: Option<String> = None;
        let mut best_bio: Option<String> = None;
        let mut public_groups: Vec<String> = sensor.public_groups.clone();

        for (gid, guild) in &guard.guilds {
            if let Some(m) = guild.members.get(&target_id) {
                groups_total += 1;
                total_messages = total_messages.saturating_add(m.messages);
                name_changes = name_changes.saturating_add(m.name_changes);
                handle_changes = handle_changes.saturating_add(m.handle_changes);
                if best_name.is_none() && !m.display_name.trim().is_empty() {
                    best_name = Some(m.display_name.clone());
                }
                if best_bio.is_none() {
                    let candidate = m
                        .status_text
                        .as_deref()
                        .or(m.mood.as_deref())
                        .unwrap_or("")
                        .trim();
                    if !candidate.is_empty() {
                        best_bio = Some(candidate.to_string());
                    }
                }
                if guild.settings.public_profiles_enabled && m.public_profile {
                    let gname = guild
                        .name
                        .clone()
                        .unwrap_or_else(|| format!("Server {gid}"));
                    if !public_groups.iter().any(|existing| existing.eq_ignore_ascii_case(&gname)) {
                        public_groups.push(gname);
                    }
                }
            }
        }

        let resolved_name = best_name.or(sensor.name).unwrap_or(fallback_name);
        let resolved_bio = best_bio
            .or(sensor.bio)
            .unwrap_or_else(|| "Не указано".to_string());
        let merged_groups_total = groups_total
            .max(public_groups.len() as u64)
            .max(sensor.groups_total)
            .max(if explicit_id.is_some() { 0 } else { 1 });
        let merged_msgs = total_messages.max(sensor.total_messages);
        let merged_group_msgs = total_messages.max(sensor.group_messages);
        (
            resolved_name,
            resolved_bio,
            merged_groups_total,
            merged_msgs,
            merged_group_msgs,
            name_changes.max(sensor.name_changes),
            handle_changes.max(sensor.handle_changes),
            public_groups,
        )
    };

    let groups_section = if public_groups.is_empty() {
        "Публичных групп не найдено".to_string()
    } else {
        public_groups
            .iter()
            .map(|g| format!("· {g}"))
            .collect::<Vec<_>>()
            .join("\n")
    };

    let sensor_url = format!("https://discord-sensor.com/users/{target_id}");
    let sensor_state_label = if sensor.synced {
        "Синхронизировано"
    } else if sensor.challenge {
        "ID передан (Cloudflare-проверка на сайте)"
    } else {
        "ID передан (локальный кэш Vivian)"
    };

    let body = format!(
        "🔍 **Анализ собеседника**\n\n\
         👤  **Имя:**  {display_name}\n\
         🆔  **ID:**  `{target_id}`\n\
         💬  **Био:**  {bio_text}\n\
         📅  **Регистрация:**  {reg_label}\n\
         🌐  **Discord Sensor:**  [{sensor_state_label}]({sensor_url})\n\n\
         📊  **Доп. данные:**\n\
           · Всего групп: **{groups_total}**\n\
           · Сообщений всего: **{total_messages}**\n\
           · Сообщений в группах: **{group_messages}**\n\
           · Смен имени/ника: **{name_changes}/{handle_changes}**\n\n\
         💬 **Чаты и группы цели:**\n\
         {groups_section}"
    );

    let mut embed = CreateEmbed::new()
        .description(body)
        .color(EMBED_ACCENT);
    if let Some(av) = avatar_url {
        embed = embed.thumbnail(av);
    }

    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

#[doc = "Claim your daily currency reward"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn daily(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let user_id = ctx.author().id.to_string();
    let state = &ctx.data().state;
    let now = Utc::now();

    let result: Result<(i64, u32, String), i64> = {
        let mut guard = state.db.write().await;
        let guild = guard.guilds.entry(guild_id).or_default();
        let reward = guild.settings.daily_reward_amount.max(1);
        let currency = guild.settings.currency_name.clone();
        let member = guild
            .members
            .entry(user_id)
            .or_insert_with(|| MemberRecord {
                id: ctx.author().id.to_string(),
                display_name: ctx.author().name.clone(),
                public_profile: true,
                level: 1,
                xp_required: 150,
                ..Default::default()
            });

        if let Some(last) = member.last_daily_at {
            let elapsed = (now - last).num_seconds();
            if elapsed < 86_400 {
                Err(86_400 - elapsed)
            } else {
                member.daily_streak = if elapsed < 172_800 {
                    member.daily_streak + 1
                } else {
                    1
                };
                member.last_daily_at = Some(now);
                member.balance += reward;
                Ok((reward, member.daily_streak, currency))
            }
        } else {
            member.daily_streak = 1;
            member.last_daily_at = Some(now);
            member.balance += reward;
            Ok((reward, member.daily_streak, currency))
        }
    };

    match result {
        Ok((reward, streak, currency)) => {
            let _ = state.persist().await;
            ctx.say(format!(
                "Claimed **{reward} {currency}**! Streak: **{streak}d**."
            ))
            .await?;
        }
        Err(wait_secs) => {
            let hrs = wait_secs / 3600;
            let mins = (wait_secs % 3600) / 60;
            ctx.say(format!(
                "Daily already claimed. Try again in **{hrs}h {mins}m**."
            ))
            .await?;
        }
    }
    Ok(())
}

#[doc = "Check your currency balance or another member's balance"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn balance(
    ctx: Context<'_>,
    #[description = "Target member"] user: Option<User>,
) -> Result<(), Error> {
    let target = user.as_ref().unwrap_or_else(|| ctx.author());
    let guild_id = ctx.guild_id().unwrap().to_string();
    let guard = ctx.data().state.db.read().await;
    let guild = guard.guilds.get(&guild_id);
    let currency = guild
        .map(|g| g.settings.currency_name.clone())
        .unwrap_or_else(|| "Stardust".to_string());
    let bal = guild
        .and_then(|g| g.members.get(&target.id.to_string()))
        .map(|m| m.balance)
        .unwrap_or(0);
    ctx.say(format!("**{}** has **{bal} {currency}**.", target.name))
        .await?;
    Ok(())
}

#[doc = "Send currency to another member"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn pay(
    ctx: Context<'_>,
    #[description = "Recipient"] user: User,
    #[description = "Amount"] amount: i64,
) -> Result<(), Error> {
    if amount <= 0 || user.id == ctx.author().id || user.bot {
        ctx.say("Enter a positive amount and pick another member.")
            .await?;
        return Ok(());
    }
    let guild_id = ctx.guild_id().unwrap().to_string();
    let sender_id = ctx.author().id.to_string();
    let receiver_id = user.id.to_string();
    let state = &ctx.data().state;

    let res: Result<String, &'static str> = {
        let mut guard = state.db.write().await;
        let guild = guard.guilds.entry(guild_id).or_default();
        let currency = guild.settings.currency_name.clone();
        let sender_bal = guild
            .members
            .get(&sender_id)
            .map(|m| m.balance)
            .unwrap_or(0);
        if sender_bal < amount {
            Err("Insufficient balance.")
        } else {
            let sender = guild
                .members
                .entry(sender_id)
                .or_insert_with(|| MemberRecord {
                    id: ctx.author().id.to_string(),
                    display_name: ctx.author().name.clone(),
                    level: 1,
                    xp_required: 150,
                    ..Default::default()
                });
            sender.balance -= amount;

            let receiver = guild
                .members
                .entry(receiver_id)
                .or_insert_with(|| MemberRecord {
                    id: user.id.to_string(),
                    display_name: user.name.clone(),
                    level: 1,
                    xp_required: 150,
                    ..Default::default()
                });
            receiver.balance += amount;
            Ok(currency)
        }
    };

    match res {
        Ok(currency) => {
            let _ = state.persist().await;
            ctx.say(format!(
                "Sent **{amount} {currency}** to **{}**.",
                user.name
            ))
            .await?;
        }
        Err(msg) => {
            ctx.say(msg).await?;
        }
    }
    Ok(())
}

#[doc = "Show top server members by XP and level"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn leaderboard(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let guard = ctx.data().state.db.read().await;
    let Some(guild) = guard.guilds.get(&guild_id) else {
        ctx.say("No tracked members yet.").await?;
        return Ok(());
    };
    let mut members: Vec<&MemberRecord> = guild.members.values().collect();
    members.sort_by(|a, b| b.total_xp.cmp(&a.total_xp));
    let lines: Vec<String> = members
        .into_iter()
        .take(10)
        .enumerate()
        .map(|(i, m)| {
            format!(
                "{}. **{}** — Lv. {} ({} XP)",
                i + 1,
                m.display_name,
                m.level,
                m.total_xp
            )
        })
        .collect();
    let embed = CreateEmbed::new()
        .title("Community Leaderboard")
        .description(if lines.is_empty() {
            "No activity recorded yet.".to_string()
        } else {
            lines.join("\n")
        })
        .color(EMBED_ACCENT);
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

#[doc = "Publish or hide your public web profile and update your handle, mood, track, or bio"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn set_profile(
    ctx: Context<'_>,
    #[description = "Make profile visible on web"] public: bool,
    #[description = "Short mood word"] mood: Option<String>,
    #[description = "Profile bio/status"] status: Option<String>,
    #[description = "Custom @handle"] handle: Option<String>,
    #[description = "Pinned track (artist — title)"] track: Option<String>,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let user_id = ctx.author().id.to_string();
    let state = &ctx.data().state;
    {
        let mut guard = state.db.write().await;
        let guild = guard.guilds.entry(guild_id).or_default();
        let member = guild
            .members
            .entry(user_id)
            .or_insert_with(|| MemberRecord {
                id: ctx.author().id.to_string(),
                display_name: ctx.author().name.clone(),
                level: 1,
                xp_required: 150,
                ..Default::default()
            });
        member.public_profile = public;
        if let Some(h) = handle {
            let normalized_handle: String = h
                .trim()
                .trim_start_matches('@')
                .chars()
                .take(32)
                .collect();
            let next_opt = if normalized_handle.is_empty() {
                None
            } else {
                Some(normalized_handle)
            };
            if member.handle != next_opt {
                member.handle_changes = member.handle_changes.saturating_add(1);
            }
            member.handle = next_opt;
        }
        if let Some(m) = mood {
            let trimmed: String = m.trim().chars().take(60).collect();
            member.mood = if trimmed.is_empty() { None } else { Some(trimmed) };
        }
        if let Some(s) = status {
            let trimmed: String = s.trim().chars().take(200).collect();
            member.status_text = if trimmed.is_empty() { None } else { Some(trimmed) };
        }
        if let Some(t) = track {
            let trimmed: String = t.trim().chars().take(120).collect();
            member.pinned_track = if trimmed.is_empty() { None } else { Some(trimmed) };
        }
    }
    let _ = state.persist().await;
    ctx.say(if public {
        "Your public web profile is now published."
    } else {
        "Your public web profile is now hidden."
    })
    .await?;
    Ok(())
}

#[doc = "Post a message on another member's profile wall"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn wall_post(
    ctx: Context<'_>,
    #[description = "Target member"] target: User,
    #[description = "Message"] text: String,
) -> Result<(), Error> {
    let clean_text: String = text.trim().chars().take(500).collect();
    if clean_text.is_empty() {
        ctx.say("Wall message cannot be empty.").await?;
        return Ok(());
    }
    let guild_id = ctx.guild_id().unwrap().to_string();
    let state = &ctx.data().state;
    {
        let mut guard = state.db.write().await;
        let guild = guard.guilds.entry(guild_id).or_default();
        let member = guild
            .members
            .entry(target.id.to_string())
            .or_insert_with(|| MemberRecord {
                id: target.id.to_string(),
                display_name: target.name.clone(),
                public_profile: true,
                level: 1,
                xp_required: 150,
                ..Default::default()
            });
        member.wall.insert(
            0,
            WallPost {
                id: uuid::Uuid::new_v4().to_string(),
                author: MemberStub {
                    id: ctx.author().id.to_string(),
                    display_name: ctx.author().name.clone(),
                },
                text: clean_text,
                likes: 0,
                liked_by: Vec::new(),
                created_at: Utc::now(),
                comments: Vec::new(),
            },
        );
        member.wall.truncate(30);
    }
    let _ = state.persist().await;
    ctx.say(format!("Posted to **{}**'s wall.", target.name))
        .await?;
    Ok(())
}

#[doc = "Add or remove a friend on your Vivian profile"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn friend(
    ctx: Context<'_>,
    #[description = "Member to add or remove"] target: User,
) -> Result<(), Error> {
    if target.id == ctx.author().id || target.bot {
        ctx.say("Choose another server member.").await?;
        return Ok(());
    }
    let guild_id = ctx.guild_id().unwrap().to_string();
    let me_id = ctx.author().id.to_string();
    let target_id = target.id.to_string();
    let state = &ctx.data().state;

    let added = {
        let mut guard = state.db.write().await;
        let guild = guard.guilds.entry(guild_id).or_default();
        let me = guild
            .members
            .entry(me_id)
            .or_insert_with(|| MemberRecord {
                id: ctx.author().id.to_string(),
                display_name: ctx.author().name.clone(),
                public_profile: true,
                level: 1,
                xp_required: 150,
                ..Default::default()
            });
        if let Some(pos) = me.friends.iter().position(|f| f.id == target_id) {
            me.friends.remove(pos);
            false
        } else {
            me.friends.push(MemberStub {
                id: target_id,
                display_name: target.name.clone(),
            });
            true
        }
    };

    let _ = state.persist().await;
    ctx.say(if added {
        format!("Added **{}** to your friends.", target.name)
    } else {
        format!("Removed **{}** from your friends.", target.name)
    })
    .await?;
    Ok(())
}

#[doc = "Set your relationship partner on your Vivian profile"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn marry(
    ctx: Context<'_>,
    #[description = "Partner"] partner: User,
) -> Result<(), Error> {
    if partner.id == ctx.author().id || partner.bot {
        ctx.say("Choose another server member.").await?;
        return Ok(());
    }
    let guild_id = ctx.guild_id().unwrap().to_string();
    let me_id = ctx.author().id.to_string();
    let partner_id = partner.id.to_string();
    let state = &ctx.data().state;

    {
        let mut guard = state.db.write().await;
        let guild = guard.guilds.entry(guild_id).or_default();
        {
            let me = guild
                .members
                .entry(me_id.clone())
                .or_insert_with(|| MemberRecord {
                    id: me_id.clone(),
                    display_name: ctx.author().name.clone(),
                    public_profile: true,
                    level: 1,
                    xp_required: 150,
                    ..Default::default()
                });
            me.relationship = Some(MemberStub {
                id: partner_id.clone(),
                display_name: partner.name.clone(),
            });
        }
        {
            let other = guild
                .members
                .entry(partner_id.clone())
                .or_insert_with(|| MemberRecord {
                    id: partner_id,
                    display_name: partner.name.clone(),
                    public_profile: true,
                    level: 1,
                    xp_required: 150,
                    ..Default::default()
                });
            other.relationship = Some(MemberStub {
                id: me_id,
                display_name: ctx.author().name.clone(),
            });
        }
    }

    let _ = state.persist().await;
    ctx.say(format!(
        "**{}** and **{}** are now linked on Vivian.",
        ctx.author().name,
        partner.name
    ))
    .await?;
    Ok(())
}

#[doc = "Clear your relationship status on your Vivian profile"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn divorce(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap().to_string();
    let me_id = ctx.author().id.to_string();
    let state = &ctx.data().state;

    {
        let mut guard = state.db.write().await;
        if let Some(guild) = guard.guilds.get_mut(&guild_id) {
            let partner_id = guild
                .members
                .get(&me_id)
                .and_then(|m| m.relationship.as_ref().map(|r| r.id.clone()));
            if let Some(me) = guild.members.get_mut(&me_id) {
                me.relationship = None;
            }
            if let Some(pid) = partner_id {
                if let Some(other) = guild.members.get_mut(&pid) {
                    other.relationship = None;
                }
            }
        }
    }

    let _ = state.persist().await;
    ctx.say("Relationship status cleared.").await?;
    Ok(())
}

#[doc = "Ask Vivian AI a question (requires GEMINI_API_KEY and server toggle)"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn ask(
    ctx: Context<'_>,
    #[description = "Question or prompt"] prompt: String,
) -> Result<(), Error> {
    ctx.defer().await?;
    let guild_id = ctx.guild_id().unwrap().to_string();
    let settings = ctx
        .data()
        .state
        .get_or_init_guild_settings(&guild_id)
        .await;
    if !settings.ai_assistant_enabled {
        ctx.say("AI assistant is disabled on this server.").await?;
        return Ok(());
    }
    let Some(api_key) = ctx.data().config.gemini_api_key.as_deref() else {
        ctx.say("GEMINI_API_KEY is not configured on the bot host.")
            .await?;
        return Ok(());
    };

    let guild_name = ctx
        .guild()
        .map(|g| g.name.clone())
        .unwrap_or_else(|| "Discord Server".to_string());
    let scope = format!("{guild_id}:ask:{}", ctx.author().id);
    match services::ask_vivian_ai(
        &ctx.data().state,
        api_key,
        &guild_id,
        &scope,
        &ctx.author().id.to_string(),
        &ctx.author().name,
        &guild_name,
        &prompt,
    )
    .await
    {
        Ok(answer) => {
            ctx.say(answer).await?;
        }
        Err(_) => {
            ctx.say("Unable to reach AI service right now.").await?;
        }
    }
    Ok(())
}

#[derive(Debug, poise::ChoiceParameter)]
pub enum ImageRatio {
    #[name = "1:1"]
    Square,
    #[name = "16:9"]
    Wide,
    #[name = "9:16"]
    Portrait,
    #[name = "4:3"]
    Classic,
    #[name = "3:4"]
    Vertical,
}

impl ImageRatio {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Square => "1:1",
            Self::Wide => "16:9",
            Self::Portrait => "9:16",
            Self::Classic => "4:3",
            Self::Vertical => "3:4",
        }
    }
}

#[doc = "Generate or edit an image with AI"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn image(
    ctx: Context<'_>,
    #[description = "Prompt describing the image to create or edit"] prompt: String,
    #[description = "Aspect ratio (1:1, 16:9, 9:16, 4:3, 3:4)"] ratio: Option<ImageRatio>,
    #[description = "Optional reference image to edit"] reference: Option<Attachment>,
) -> Result<(), Error> {
    ctx.defer().await?;
    let guild_id = ctx.guild_id().unwrap().to_string();
    let settings = ctx
        .data()
        .state
        .get_or_init_guild_settings(&guild_id)
        .await;
    if !settings.ai_assistant_enabled {
        ctx.say("AI-функции отключены на этом сервере (`/config module:ai`).")
            .await?;
        return Ok(());
    }
    let Some(api_key) = ctx.data().config.gemini_api_key.as_deref() else {
        ctx.say("GEMINI_API_KEY не настроен на хосте бота.")
            .await?;
        return Ok(());
    };

    let ref_data: Option<(Vec<u8>, String)> = if let Some(att) = reference {
        if att.size > 12 * 1024 * 1024 {
            ctx.say("Референсное изображение должно быть меньше 12 МБ.")
                .await?;
            return Ok(());
        }
        let mime = att
            .content_type
            .clone()
            .filter(|m| m.starts_with("image/"))
            .unwrap_or_else(|| "image/png".to_string());
        let bytes = ctx
            .data()
            .state
            .http_client
            .get(&att.url)
            .send()
            .await?
            .bytes()
            .await?
            .to_vec();
        Some((bytes, mime))
    } else {
        None
    };

    let ref_slice = ref_data
        .as_ref()
        .map(|(b, m)| (b.as_slice(), m.as_str()));
    let aspect = ratio.as_ref().map(|r| r.as_str()).unwrap_or("1:1");

    match services::generate_vivian_image(
        &ctx.data().state.http_client,
        api_key,
        &prompt,
        aspect,
        ref_slice,
    )
    .await
    {
        Ok((bytes, mime, caption)) => {
            let ext = if mime.contains("jpeg") || mime.contains("jpg") {
                "jpg"
            } else if mime.contains("webp") {
                "webp"
            } else {
                "png"
            };
            let filename = format!("vivian_image.{ext}");
            let mut desc = format!("**Промпт:** {prompt}\n**Формат:** `{aspect}`");
            if let Some(cap) = caption {
                desc.push_str(&format!("\n{cap}"));
            }
            let embed = CreateEmbed::new()
                .title(format!("Vivian Image · {}", ctx.author().name))
                .description(desc)
                .image(format!("attachment://{filename}"))
                .color(EMBED_ACCENT);
            let reply = poise::CreateReply::default()
                .attachment(CreateAttachment::bytes(bytes, filename))
                .embed(embed);
            ctx.send(reply).await?;
        }
        Err(err) => {
            ctx.say(format!("Не удалось создать изображение: {err}"))
                .await?;
        }
    }

    Ok(())
}

use crate::commands::{Context, Error};
use crate::models::{MemberRecord, WallPost};
use chrono::Utc;
use poise::serenity_prelude::{CreateEmbed, User};

const EMBED_ACCENT: u32 = 0xBFB0D0;

/// View level, XP, and currency balance
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn profile(
    ctx: Context<'_>,
    #[description = "Target member (optional)"] user: Option<User>,
) -> Result<(), Error> {
    let target = user.as_ref().unwrap_or_else(|| ctx.author());
    let guild_id = ctx.guild_id().unwrap().to_string();
    let state = &ctx.data().state;
    let guard = state.db.read().await;
    let guild = guard.guilds.get(&guild_id);
    let currency = guild
        .map(|g| g.settings.currency_name.clone())
        .unwrap_or_else(|| "Stardust".to_string());
    let record = guild
        .and_then(|g| g.members.get(&target.id.to_string()))
        .cloned()
        .unwrap_or_else(|| MemberRecord {
            id: target.id.to_string(),
            display_name: target.name.clone(),
            level: 1,
            xp_required: 150,
            ..Default::default()
        });

    let embed = CreateEmbed::new()
        .title(format!("{} · Profile", record.display_name))
        .description(format!(
            "Level **{}** · **{} / {} XP** · **{} {}**",
            record.level, record.xp_into, record.xp_required.max(1), record.balance, currency
        ))
        .color(EMBED_ACCENT);
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

/// Claim your daily currency reward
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
                member.daily_streak = if elapsed < 172_800 { member.daily_streak + 1 } else { 1 };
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
            ctx.say(format!("Claimed **{reward} {currency}**! Streak: **{streak}d**."))
                .await?;
        }
        Err(wait_secs) => {
            let hrs = wait_secs / 3600;
            let mins = (wait_secs % 3600) / 60;
            ctx.say(format!("Daily already claimed. Try again in **{hrs}h {mins}m**."))
                .await?;
        }
    }
    Ok(())
}

/// Publish or hide your public web profile and update your mood/status
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn set_profile(
    ctx: Context<'_>,
    #[description = "Make profile visible on web"] public: bool,
    #[description = "Short mood word"] mood: Option<String>,
    #[description = "Profile bio/status"] status: Option<String>,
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
        if let Some(m) = mood {
            member.mood = Some(m);
        }
        if let Some(s) = status {
            member.status_text = Some(s);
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

/// Post a message on another member's profile wall
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn wall_post(
    ctx: Context<'_>,
    #[description = "Target member"] target: User,
    #[description = "Message"] text: String,
) -> Result<(), Error> {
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
                level: 1,
                xp_required: 150,
                ..Default::default()
            });
        member.wall.insert(
            0,
            WallPost {
                id: uuid::Uuid::new_v4().to_string(),
                author: crate::models::MemberStub {
                    id: ctx.author().id.to_string(),
                    display_name: ctx.author().name.clone(),
                },
                text,
                likes: 0,
                created_at: Utc::now(),
                comments: Vec::new(),
            },
        );
        member.wall.truncate(30);
    }
    let _ = state.persist().await;
    ctx.say(format!("Posted to **{}**'s wall.", target.name)).await?;
    Ok(())
}

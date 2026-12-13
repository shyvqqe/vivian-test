use super::Context;
use anyhow::{anyhow, Result};
use chrono::{Duration, Utc};
use poise::serenity_prelude as serenity;

async fn require_permission(ctx: Context<'_>, required: serenity::Permissions) -> Result<bool> {
    if ctx.guild_id().is_none() {
        crate::ui::say(ctx, "Эта команда доступна только на сервере.").await?;
        return Ok(false);
    }
    let Some(member) = ctx.author_member().await else {
        crate::ui::say(ctx, "Не удалось проверить права участника.").await?;
        return Ok(false);
    };
    let Some(channel) = ctx.guild_channel().await else {
        crate::ui::say(ctx, "Не удалось проверить права канала.").await?;
        return Ok(false);
    };
    let Some(permissions) = ctx
        .guild()
        .map(|guild_cache| guild_cache.user_permissions_in(&channel, &member))
    else {
        crate::ui::say(ctx, "Не удалось проверить права сервера.").await?;
        return Ok(false);
    };
    if !permissions.contains(required) {
        crate::ui::say(
            ctx,
            format!(
                "Для запуска `/{}` тебе нужно право **{}** на сервере. Это право проверяется у тебя, а права Vivian настраиваются отдельно.",
                ctx.command().name,
                crate::permissions::describe(required).trim_end()
            ),
        )
        .await?;
        return Ok(false);
    }
    Ok(true)
}

async fn require_bot_permission(ctx: Context<'_>, required: serenity::Permissions) -> Result<bool> {
    let Some(channel) = ctx.guild_channel().await else {
        crate::ui::say(ctx, "Не удалось проверить права Vivian в этом канале.").await?;
        return Ok(false);
    };
    let bot_id = serenity::UserId::new(ctx.data().bot_user_id);
    let bot_missing_permission = ctx.guild().and_then(|guild| {
        guild.members.get(&bot_id).map(|bot_member| {
            !guild
                .user_permissions_in(&channel, bot_member)
                .contains(required)
        })
    });
    // If the bot member is not cached, let Discord perform the operation; the
    // centralized REST error handler will explain a rejected permission.
    if bot_missing_permission == Some(true) {
        crate::ui::say(
            ctx,
            format!(
                "Роли Vivian не хватает права **{}** для команды `/{}`. Выдай это конкретное право роли Vivian и проверь переопределения прав канала. `Administrator` не требуется.",
                crate::permissions::describe(required).trim_end(),
                ctx.command().name
            ),
        )
        .await?;
        return Ok(false);
    }
    Ok(true)
}

/// Mirror a moderation action into the configured mod-log channel (best effort).
async fn modlog_post(ctx: Context<'_>, text: String) {
    if let Some(guild) = ctx.guild_id() {
        crate::modules::community::modlog(ctx.serenity_context(), ctx.data(), guild, &text).await;
    }
}

fn clip_reason(reason: &str) -> String {
    // Discord rejects audit-log reasons longer than 512 characters.
    reason.trim().chars().take(400).collect()
}

async fn author_has(ctx: Context<'_>, required: serenity::Permissions) -> bool {
    let Some(member) = ctx.author_member().await else {
        return false;
    };
    let Some(channel) = ctx.guild_channel().await else {
        return false;
    };
    ctx.guild()
        .map(|guild_cache| {
            guild_cache
                .user_permissions_in(&channel, &member)
                .contains(required)
        })
        .unwrap_or(false)
}

/// Refuse actions on yourself, on Vivian, on the server owner and on anyone whose
/// highest role is not below the moderator's highest role.
async fn check_target(ctx: Context<'_>, target: &serenity::User) -> Result<bool> {
    let guild_id = guild(ctx)?;
    if target.id == ctx.author().id {
        crate::ui::say(ctx, "Нельзя применить это действие к самому себе.").await?;
        return Ok(false);
    }
    if target.id.get() == ctx.data().bot_user_id {
        crate::ui::say(ctx, "Это действие нельзя применить к Vivian.").await?;
        return Ok(false);
    }
    let target_member = guild_id.member(ctx.serenity_context(), target.id).await.ok();
    let Some(author_member) = ctx.author_member().await else {
        crate::ui::say(ctx, "Не удалось проверить роли участника.").await?;
        return Ok(false);
    };
    let verdict = {
        let Some(guild_cache) = ctx.guild() else {
            return Ok(true);
        };
        if guild_cache.owner_id == target.id {
            Some("Нельзя применить это действие к владельцу сервера.")
        } else if guild_cache.owner_id == ctx.author().id {
            None
        } else {
            let top = |member: &serenity::Member| {
                member
                    .roles
                    .iter()
                    .filter_map(|id| guild_cache.roles.get(id))
                    .map(|role| role.position)
                    .max()
                    .unwrap_or(0)
            };
            target_member.as_ref().and_then(|target| {
                (top(target) >= top(&author_member)).then_some(
                    "Высшая роль этого участника не ниже твоей, поэтому действие недоступно.",
                )
            })
        }
    };
    if let Some(message) = verdict {
        crate::ui::say(ctx, message).await?;
        return Ok(false);
    }
    Ok(true)
}

fn guild(ctx: Context<'_>) -> Result<serenity::GuildId> {
    ctx.guild_id()
        .ok_or_else(|| anyhow!("Эта команда доступна только на сервере."))
}

#[poise::command(slash_command, prefix_command, guild_only, default_member_permissions = "MODERATE_MEMBERS")]
pub async fn warn(
    ctx: Context<'_>,
    #[description = "Участник"] user: serenity::User,
    #[description = "Причина предупреждения"]
    #[rest]
    reason: String,
) -> Result<()> {
    if !require_permission(ctx, serenity::Permissions::MODERATE_MEMBERS).await? {
        return Ok(());
    }
    let guild = guild(ctx)?;
    if !check_target(ctx, &user).await? {
        return Ok(());
    }
    let reason = clip_reason(&reason);
    let reason = reason.as_str();
    if reason.is_empty() {
        anyhow::bail!("Укажи причину предупреждения.");
    }
    ctx.data()
        .store
        .add_warning(guild.get(), user.id.get(), ctx.author().id.get(), reason)
        .await?;
    ctx.data()
        .store
        .log_moderation_action(
            guild.get(),
            ctx.author().id.get(),
            "warn",
            Some(user.id.get()),
            None,
            reason,
        )
        .await?;
    let count = ctx
        .data()
        .store
        .warning_count(guild.get(), user.id.get())
        .await?;
    let settings = super::settings(ctx).await;
    let step = settings["moderate_warning_ladder"]
        .as_array()
        .and_then(|steps| {
            steps
                .iter()
                .filter(|step| step["count"].as_i64().is_some_and(|n| n <= count))
                .next_back()
                .cloned()
        });
    let escalation = match step {
        None => String::new(),
        Some(step) if step["action"] == "ban" => {
            if !author_has(ctx, serenity::Permissions::BAN_MEMBERS).await {
                format!(" · достигнут порог бана ({count} предупреждений); бан выполнит модератор с правом **Ban Members**")
            } else {
                match guild
                    .ban_with_reason(
                        ctx.serenity_context(),
                        user.id,
                        0,
                        "Vivian warning ladder: ban threshold reached",
                    )
                    .await
                {
                    Ok(()) => {
                        ctx.data()
                            .store
                            .log_moderation_action(
                                guild.get(),
                                ctx.author().id.get(),
                                "warning_ladder_ban",
                                Some(user.id.get()),
                                None,
                                &format!("{count} warnings"),
                            )
                            .await?;
                        format!(" · сработал порог: бан за {count} предупреждений")
                    }
                    Err(error) => {
                        tracing::warn!(%error,user_id=user.id.get(),"warning ladder ban failed");
                        " · порог бана достигнут, но Vivian не смогла его выполнить: роли бота нужно право **Ban Members**. Проверьте также иерархию ролей и переопределения прав".to_owned()
                    }
                }
            }
        }
        Some(step) => {
            let seconds = step["seconds"].as_i64().unwrap_or(3600).clamp(60, 2_419_200);
            let until = serenity::Timestamp::from_unix_timestamp(
                chrono::Utc::now().timestamp() + seconds,
            )?;
            match guild
                .edit_member(
                    ctx.serenity_context(),
                    user.id,
                    serenity::EditMember::new()
                        .disable_communication_until_datetime(until)
                        .audit_log_reason("Vivian warning ladder"),
                )
                .await
            {
                Ok(_) => {
                    ctx.data()
                        .store
                        .add_timeout(guild.get(), user.id.get(), ctx.author().id.get())
                        .await?;
                    let minutes = seconds / 60;
                    ctx.data()
                        .store
                        .log_moderation_action(
                            guild.get(),
                            ctx.author().id.get(),
                            "warning_ladder_timeout",
                            Some(user.id.get()),
                            None,
                            &format!("{count} warnings; {minutes} min"),
                        )
                        .await?;
                    format!(" · авто-тайм-аут {minutes} мин. за {count} предупреждений")
                }
                Err(error) => {
                    tracing::warn!(%error,user_id=user.id.get(),"warning ladder timeout failed");
                    " · порог тайм-аута достигнут, но Vivian не смогла его выполнить: роли бота нужно право **Moderate Members**. Проверьте также, что роль Vivian выше роли участника и права канала не запрещают действие".to_owned()
                }
            }
        }
    };
    modlog_post(ctx, format!("⚠️ <@{}> предупреждён модератором <@{}> (#{count}): {}", user.id.get(), ctx.author().id.get(), reason)).await;
    crate::ui::say(
        ctx,
        format!(
            "<@{}> получил предупреждение #{count}. Причина: {}{escalation}",
            user.id.get(),
            reason
        ),
    )
    .await?;
    Ok(())
}

#[poise::command(slash_command, prefix_command, guild_only, default_member_permissions = "MODERATE_MEMBERS")]
pub async fn unwarn(
    ctx: Context<'_>,
    #[description = "Участник"] user: serenity::User,
    #[description = "ID предупреждения"] warning_id: i64,
) -> Result<()> {
    if !require_permission(ctx, serenity::Permissions::MODERATE_MEMBERS).await? {
        return Ok(());
    }
    let guild = guild(ctx)?;
    anyhow::ensure!(
        ctx.data()
            .store
            .remove_warning(guild.get(), user.id.get(), warning_id)
            .await?,
        "Предупреждение с таким ID не найдено."
    );
    ctx.data()
        .store
        .log_moderation_action(
            guild.get(),
            ctx.author().id.get(),
            "unwarn",
            Some(user.id.get()),
            None,
            &format!("warning #{warning_id}"),
        )
        .await?;
    crate::ui::say(
        ctx,
        format!(
            "Предупреждение `#{warning_id}` для <@{}> снято.",
            user.id.get()
        ),
    )
    .await?;
    Ok(())
}

#[poise::command(slash_command, prefix_command, guild_only, default_member_permissions = "MODERATE_MEMBERS")]
pub async fn modlog(
    ctx: Context<'_>,
    #[description = "Количество записей (до 50)"] limit: Option<i64>,
) -> Result<()> {
    // This command reads Vivian's SQLite moderation log, not Discord's Audit Log.
    if !require_permission(ctx, serenity::Permissions::MODERATE_MEMBERS).await? {
        return Ok(());
    }
    let rows = ctx
        .data()
        .store
        .moderation_log(guild(ctx)?.get(), limit.unwrap_or(20))
        .await?;
    if rows.is_empty() {
        crate::ui::say(ctx, "Журнал действий пока пуст.").await?;
        return Ok(());
    }
    let lines = rows
        .into_iter()
        .map(|(id, action, target, reason, at)| {
            format!(
                "`#{id}` · <t:{at}:R> · **{action}** · {} · {}",
                target
                    .map(|v| format!("<@{v}>"))
                    .unwrap_or_else(|| "без участника".into()),
                if reason.is_empty() {
                    "без причины".into()
                } else {
                    reason
                }
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    crate::ui::say(ctx, format!("**Последние действия модерации**\n{lines}")).await?;
    Ok(())
}

#[poise::command(slash_command, prefix_command, aliases("warns"), guild_only, default_member_permissions = "MODERATE_MEMBERS")]
pub async fn warnings(
    ctx: Context<'_>,
    #[description = "Участник"] user: serenity::User,
) -> Result<()> {
    if !require_permission(ctx, serenity::Permissions::MODERATE_MEMBERS).await? {
        return Ok(());
    }
    let rows = ctx
        .data()
        .store
        .warnings(guild(ctx)?.get(), user.id.get())
        .await?;
    if rows.is_empty() {
        crate::ui::say(ctx, format!("У <@{}> нет предупреждений.", user.id.get())).await?;
        return Ok(());
    }
    let content = rows
        .into_iter()
        .map(|(id, reason, at)| format!("`#{id}` · <t:{at}:R> · {reason}"))
        .collect::<Vec<_>>()
        .join("\n");
    crate::ui::say(
        ctx,
        format!("**Предупреждения <@{}>**\n{content}", user.id.get()),
    )
    .await?;
    Ok(())
}

#[poise::command(slash_command, prefix_command, aliases("mute"), guild_only, default_member_permissions = "MODERATE_MEMBERS")]
pub async fn timeout(
    ctx: Context<'_>,
    #[description = "Участник"] user: serenity::User,
    #[description = "Минуты, от 1 до 40320"] minutes: u64,
    #[description = "Причина"]
    #[rest]
    reason: String,
) -> Result<()> {
    if !require_permission(ctx, serenity::Permissions::MODERATE_MEMBERS).await? {
        return Ok(());
    }
    if !require_bot_permission(ctx, serenity::Permissions::MODERATE_MEMBERS).await? {
        return Ok(());
    }
    if !(1..=40_320).contains(&minutes) {
        anyhow::bail!("Срок должен быть от 1 минуты до 28 дней.");
    }
    let guild = guild(ctx)?;
    if !check_target(ctx, &user).await? {
        return Ok(());
    }
    let reason = clip_reason(&reason);
    let reason = reason.as_str();
    let until = serenity::Timestamp::from_unix_timestamp(
        (Utc::now() + Duration::minutes(minutes as i64)).timestamp(),
    )?;
    guild
        .edit_member(
            ctx.serenity_context(),
            user.id,
            serenity::EditMember::new()
                .disable_communication_until_datetime(until)
                .audit_log_reason(reason),
        )
        .await?;
    ctx.data()
        .store
        .add_timeout(guild.get(), user.id.get(), ctx.author().id.get())
        .await?;
    ctx.data()
        .store
        .log_moderation_action(
            guild.get(),
            ctx.author().id.get(),
            "timeout",
            Some(user.id.get()),
            None,
            reason,
        )
        .await?;
    crate::ui::say(
        ctx,
        format!(
            "<@{}> получил тайм-аут на **{minutes} мин.** Причина: {}",
            user.id.get(),
            reason
        ),
    )
    .await?;
    Ok(())
}

#[poise::command(slash_command, prefix_command, aliases("unmute"), guild_only, default_member_permissions = "MODERATE_MEMBERS")]
pub async fn untimeout(
    ctx: Context<'_>,
    #[description = "Участник"] user: serenity::User,
) -> Result<()> {
    if !require_permission(ctx, serenity::Permissions::MODERATE_MEMBERS).await? {
        return Ok(());
    }
    if !require_bot_permission(ctx, serenity::Permissions::MODERATE_MEMBERS).await? {
        return Ok(());
    }
    let guild = guild(ctx)?;
    guild
        .edit_member(
            ctx.serenity_context(),
            user.id,
            serenity::EditMember::new().enable_communication(),
        )
        .await?;
    ctx.data()
        .store
        .clear_timeout(guild.get(), user.id.get())
        .await?;
    ctx.data()
        .store
        .log_moderation_action(
            guild.get(),
            ctx.author().id.get(),
            "untimeout",
            Some(user.id.get()),
            None,
            "",
        )
        .await?;
    crate::ui::say(
        ctx,
        format!("Тайм-аут Vivian для <@{}> снят.", user.id.get()),
    )
    .await?;
    Ok(())
}

#[poise::command(slash_command, prefix_command, guild_only, default_member_permissions = "KICK_MEMBERS")]
pub async fn kick(
    ctx: Context<'_>,
    #[description = "Участник"] user: serenity::User,
    #[description = "Причина"]
    #[rest]
    reason: String,
) -> Result<()> {
    if !require_permission(ctx, serenity::Permissions::KICK_MEMBERS).await? {
        return Ok(());
    }
    if !require_bot_permission(ctx, serenity::Permissions::KICK_MEMBERS).await? {
        return Ok(());
    }
    let guild = guild(ctx)?;
    if !check_target(ctx, &user).await? {
        return Ok(());
    }
    let reason = clip_reason(&reason);
    guild
        .kick_with_reason(ctx.serenity_context(), user.id, &reason)
        .await?;
    ctx.data()
        .store
        .log_moderation_action(
            guild.get(),
            ctx.author().id.get(),
            "kick",
            Some(user.id.get()),
            None,
            &reason,
        )
        .await?;
    modlog_post(ctx, format!("👢 <@{}> кикнут модератором <@{}>: {}", user.id.get(), ctx.author().id.get(), reason)).await;
    crate::ui::say(ctx, format!("<@{}> удалён с сервера.", user.id.get())).await?;
    Ok(())
}

#[poise::command(slash_command, prefix_command, guild_only, default_member_permissions = "BAN_MEMBERS")]
pub async fn ban(
    ctx: Context<'_>,
    #[description = "Участник"] user: serenity::User,
    #[description = "Причина"]
    #[rest]
    reason: String,
) -> Result<()> {
    if !require_permission(ctx, serenity::Permissions::BAN_MEMBERS).await? {
        return Ok(());
    }
    if !require_bot_permission(ctx, serenity::Permissions::BAN_MEMBERS).await? {
        return Ok(());
    }
    let guild = guild(ctx)?;
    if !check_target(ctx, &user).await? {
        return Ok(());
    }
    let reason = clip_reason(&reason);
    guild
        .ban_with_reason(ctx.serenity_context(), user.id, 0, &reason)
        .await?;
    ctx.data()
        .store
        .log_moderation_action(
            guild.get(),
            ctx.author().id.get(),
            "ban",
            Some(user.id.get()),
            None,
            &reason,
        )
        .await?;
    modlog_post(ctx, format!("🔨 <@{}> заблокирован модератором <@{}>: {}", user.id.get(), ctx.author().id.get(), reason)).await;
    crate::ui::say(
        ctx,
        format!("<@{}> заблокирован на сервере.", user.id.get()),
    )
    .await?;
    Ok(())
}

#[poise::command(slash_command, prefix_command, guild_only, default_member_permissions = "BAN_MEMBERS")]
pub async fn unban(
    ctx: Context<'_>,
    #[description = "ID пользователя"] user_id: String,
    #[description = "Причина"]
    #[rest]
    reason: Option<String>,
) -> Result<()> {
    if !require_permission(ctx, serenity::Permissions::BAN_MEMBERS).await? {
        return Ok(());
    }
    if !require_bot_permission(ctx, serenity::Permissions::BAN_MEMBERS).await? {
        return Ok(());
    }
    let guild = guild(ctx)?;
    let user_id = user_id
        .trim()
        .trim_start_matches("<@")
        .trim_end_matches('>')
        .parse::<u64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or_else(|| anyhow!("Укажи числовой ID пользователя (его можно скопировать в Discord)."))?;
    let reason = clip_reason(&reason.unwrap_or_else(|| "Снятие блокировки модератором".into()));
    guild
        .unban(ctx.serenity_context(), serenity::UserId::new(user_id))
        .await?;
    ctx.data()
        .store
        .log_moderation_action(
            guild.get(),
            ctx.author().id.get(),
            "unban",
            Some(user_id),
            None,
            &reason,
        )
        .await?;
    crate::ui::say(ctx, format!("Блокировка пользователя `{user_id}` снята.")).await?;
    Ok(())
}

#[poise::command(slash_command, prefix_command, guild_only, default_member_permissions = "MANAGE_MESSAGES")]
pub async fn clear(
    ctx: Context<'_>,
    #[description = "Число последних сообщений от 1 до 100"] amount: u8,
) -> Result<()> {
    if !require_permission(ctx, serenity::Permissions::MANAGE_MESSAGES).await? {
        return Ok(());
    }
    if !require_bot_permission(ctx, serenity::Permissions::MANAGE_MESSAGES).await? {
        return Ok(());
    }
    anyhow::ensure!(
        (1..=100).contains(&amount),
        "Количество должно быть от 1 до 100."
    );
    let _typing = ctx.defer_or_broadcast().await?;
    let channel = ctx.channel_id();
    let messages = channel
        .messages(
            ctx.serenity_context(),
            serenity::GetMessages::new().limit(amount),
        )
        .await?;
    let cutoff = Utc::now().timestamp() - 13 * 24 * 3600;
    let (recent, old): (Vec<_>, Vec<_>) = messages
        .into_iter()
        .filter(|message| !message.pinned)
        .partition(|message| message.timestamp.unix_timestamp() > cutoff);
    let mut count = 0usize;
    let recent_ids = recent.iter().map(|m| m.id).collect::<Vec<_>>();
    if recent_ids.len() >= 2 {
        channel
            .delete_messages(ctx.serenity_context(), &recent_ids)
            .await?;
        count += recent_ids.len();
    } else {
        for message in &recent {
            if message.delete(ctx.serenity_context()).await.is_ok() {
                count += 1;
            }
        }
    }
    // Messages older than ~14 days cannot be bulk deleted; remove a few one by one.
    for message in old.iter().take(10) {
        if message.delete(ctx.serenity_context()).await.is_ok() {
            count += 1;
        }
    }
    let guild = guild(ctx)?;
    ctx.data()
        .store
        .log_moderation_action(
            guild.get(),
            ctx.author().id.get(),
            "clear",
            None,
            Some(channel.get()),
            &format!("deleted {count} messages"),
        )
        .await?;
    crate::ui::say(ctx, format!("Удалено сообщений: **{count}**.")).await?;
    Ok(())
}

#[poise::command(slash_command, prefix_command, guild_only, default_member_permissions = "MANAGE_CHANNELS")]
pub async fn slowmode(
    ctx: Context<'_>,
    #[description = "Интервал в секундах, 0 отключает (до 21600)"] seconds: u16,
) -> Result<()> {
    if !require_permission(ctx, serenity::Permissions::MANAGE_CHANNELS).await? {
        return Ok(());
    }
    if !require_bot_permission(ctx, serenity::Permissions::MANAGE_CHANNELS).await? {
        return Ok(());
    }
    anyhow::ensure!(seconds <= 21600, "Максимум 21600 секунд.");
    let channel = ctx.channel_id();
    channel
        .edit(
            ctx.serenity_context(),
            serenity::EditChannel::new().rate_limit_per_user(seconds),
        )
        .await?;
    let guild = guild(ctx)?;
    ctx.data()
        .store
        .log_moderation_action(
            guild.get(),
            ctx.author().id.get(),
            "slowmode",
            None,
            Some(channel.get()),
            &format!("{seconds}s"),
        )
        .await?;
    crate::ui::say(
        ctx,
        if seconds == 0 {
            "Медленный режим отключён.".to_owned()
        } else {
            format!("Медленный режим: {seconds} сек.")
        },
    )
    .await?;
    Ok(())
}

async fn set_channel_lock(ctx: Context<'_>, lock: bool) -> Result<()> {
    if !require_permission(ctx, serenity::Permissions::MANAGE_ROLES).await? {
        return Ok(());
    }
    if !require_bot_permission(ctx, serenity::Permissions::MANAGE_ROLES).await? {
        return Ok(());
    }
    let guild = guild(ctx)?;
    let channel = ctx.channel_id();
    let role = guild.everyone_role();
    let kind = serenity::PermissionOverwriteType::Role(role);
    let blocked = serenity::Permissions::SEND_MESSAGES
        | serenity::Permissions::SEND_MESSAGES_IN_THREADS;
    // Keep every other bit of the existing @everyone overwrite (for example the
    // VIEW_CHANNEL deny of a staff channel) and only toggle sending messages.
    let (mut allow, mut deny) = ctx
        .guild_channel()
        .await
        .and_then(|c| {
            c.permission_overwrites
                .iter()
                .find(|o| o.kind == kind)
                .map(|o| (o.allow, o.deny))
        })
        .unwrap_or((
            serenity::Permissions::empty(),
            serenity::Permissions::empty(),
        ));
    if lock {
        deny |= blocked;
        allow &= !blocked;
    } else {
        deny &= !blocked;
    }
    if allow.is_empty() && deny.is_empty() {
        channel
            .delete_permission(ctx.serenity_context(), kind)
            .await?;
    } else {
        channel
            .create_permission(
                ctx.serenity_context(),
                serenity::PermissionOverwrite { allow, deny, kind },
            )
            .await?;
    }
    let action = if lock { "lock" } else { "unlock" };
    ctx.data()
        .store
        .log_moderation_action(
            guild.get(),
            ctx.author().id.get(),
            action,
            None,
            Some(channel.get()),
            "",
        )
        .await?;
    crate::ui::say(
        ctx,
        if lock {
            "Канал закрыт для @everyone."
        } else {
            "Канал снова открыт для отправки сообщений."
        },
    )
    .await?;
    Ok(())
}

#[poise::command(slash_command, prefix_command, guild_only, default_member_permissions = "MANAGE_ROLES")]
pub async fn lock(ctx: Context<'_>) -> Result<()> {
    set_channel_lock(ctx, true).await
}

#[poise::command(slash_command, prefix_command, guild_only, default_member_permissions = "MANAGE_ROLES")]
pub async fn unlock(ctx: Context<'_>) -> Result<()> {
    set_channel_lock(ctx, false).await
}

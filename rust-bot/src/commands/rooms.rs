use crate::commands::{Context, Error};
use crate::store::BotState;
use poise::serenity_prelude::{
    self as serenity, ButtonStyle, ChannelId, ChannelType, ComponentInteraction,
    CreateActionRow, CreateButton, CreateChannel, CreateEmbed, CreateInteractionResponse,
    CreateInteractionResponseMessage, CreateMessage, EditChannel, EditMember, GuildChannel,
    GuildId, PermissionOverwrite, PermissionOverwriteType, Permissions, RoleId, User, UserId,
    VoiceState,
};

const EMBED_ACCENT: u32 = 0xBFB0D0;

fn build_room_panel_components() -> Vec<CreateActionRow> {
    vec![
        CreateActionRow::Buttons(vec![
            CreateButton::new("vroom:lock")
                .label("Закрыть")
                .style(ButtonStyle::Danger),
            CreateButton::new("vroom:unlock")
                .label("Открыть")
                .style(ButtonStyle::Success),
            CreateButton::new("vroom:hide")
                .label("Скрыть")
                .style(ButtonStyle::Secondary),
            CreateButton::new("vroom:show")
                .label("Показать")
                .style(ButtonStyle::Secondary),
        ]),
        CreateActionRow::Buttons(vec![
            CreateButton::new("vroom:plus")
                .label("+1 слот")
                .style(ButtonStyle::Primary),
            CreateButton::new("vroom:minus")
                .label("-1 слот")
                .style(ButtonStyle::Primary),
            CreateButton::new("vroom:claim")
                .label("Забрать права")
                .style(ButtonStyle::Secondary),
        ]),
    ]
}

async fn apply_everyone_overwrite(
    http: &serenity::Http,
    guild_id: GuildId,
    channel_id: ChannelId,
    allow: Permissions,
    deny: Permissions,
) -> Result<(), Error> {
    channel_id
        .create_permission(
            http,
            PermissionOverwrite {
                allow,
                deny,
                kind: PermissionOverwriteType::Role(RoleId::new(guild_id.get())),
            },
        )
        .await?;
    Ok(())
}

async fn get_owned_temp_room(
    ctx: Context<'_>,
) -> Result<Option<(GuildId, ChannelId)>, Error> {
    let guild_id = ctx.guild_id().unwrap();
    let user_id = ctx.author().id;
    let voice_ch = {
        ctx.guild()
            .and_then(|g| g.voice_states.get(&user_id).and_then(|vs| vs.channel_id))
    };
    let Some(ch_id) = voice_ch else {
        ctx.say("Зайди в свою приватную голосовую комнату.").await?;
        return Ok(None);
    };
    let Some((_room_gid, owner_id)) = ctx
        .data()
        .state
        .get_temp_voice_room(&ch_id.to_string())
        .await
    else {
        ctx.say("Ты находишься не в приватной комнате.").await?;
        return Ok(None);
    };
    if owner_id != user_id.to_string() {
        ctx.say(format!(
            "Этой комнатой управляет <@{owner_id}>. Если владелец вышел — используй `/room claim`."
        ))
        .await?;
        return Ok(None);
    }
    Ok(Some((guild_id, ch_id)))
}

pub async fn handle_voice_state_update(
    ctx: &serenity::Context,
    state: &BotState,
    old: &Option<VoiceState>,
    new: &VoiceState,
) {
    let Some(guild_id) = new.guild_id.or_else(|| old.as_ref().and_then(|o| o.guild_id)) else {
        return;
    };

    let old_ch_opt = old.as_ref().and_then(|o| o.channel_id);
    if let Some(old_ch) = old_ch_opt {
        if Some(old_ch) != new.channel_id {
            if state
                .get_temp_voice_room(&old_ch.to_string())
                .await
                .is_some()
            {
                let remaining = ctx
                    .cache
                    .guild(guild_id)
                    .map(|g| {
                        g.voice_states
                            .values()
                            .filter(|vs| {
                                vs.channel_id == Some(old_ch) && vs.user_id != new.user_id
                            })
                            .count()
                    })
                    .unwrap_or(0);
                if remaining == 0 {
                    let _ = old_ch.delete(&ctx.http).await;
                    state.remove_temp_voice_room(&old_ch.to_string()).await;
                }
            }
        }
    }

    let Some(new_ch) = new.channel_id else {
        return;
    };
    if old_ch_opt == Some(new_ch) {
        return;
    }

    let is_bot = new
        .member
        .as_ref()
        .map(|m| m.user.bot)
        .unwrap_or(false);
    if is_bot {
        return;
    }

    let guild_id_str = guild_id.to_string();
    let settings = state.get_or_init_guild_settings(&guild_id_str).await;
    if settings.voice_lobby_channel_id.as_deref() != Some(new_ch.to_string().as_str()) {
        return;
    }

    let (display_name, fallback_parent) = {
        let name = new
            .member
            .as_ref()
            .map(|m| m.display_name().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Room".to_string());
        let parent = ctx
            .cache
            .guild(guild_id)
            .and_then(|g| g.channels.get(&new_ch).and_then(|c| c.parent_id));
        (name, parent)
    };

    let category_id = settings
        .voice_category_id
        .as_deref()
        .and_then(|s| s.parse::<u64>().ok())
        .map(ChannelId::new)
        .or(fallback_parent);

    let room_name = format!("✦ {display_name}");
    let overwrites = vec![PermissionOverwrite {
        allow: Permissions::VIEW_CHANNEL
            | Permissions::CONNECT
            | Permissions::SPEAK
            | Permissions::MANAGE_CHANNELS
            | Permissions::MOVE_MEMBERS
            | Permissions::MUTE_MEMBERS
            | Permissions::DEAFEN_MEMBERS,
        deny: Permissions::empty(),
        kind: PermissionOverwriteType::Member(new.user_id),
    }];

    let mut builder = CreateChannel::new(&room_name)
        .kind(ChannelType::Voice)
        .permissions(overwrites);
    if let Some(cat_id) = category_id {
        builder = builder.category(cat_id);
    }
    if settings.voice_room_limit > 0 {
        builder = builder.user_limit(settings.voice_room_limit.clamp(1, 99) as u32);
    }

    let Ok(created) = guild_id.create_channel(&ctx.http, builder).await else {
        return;
    };

    if guild_id
        .move_member(&ctx.http, new.user_id, created.id)
        .await
        .is_err()
    {
        let _ = created.id.delete(&ctx.http).await;
        return;
    }

    state
        .register_temp_voice_room(
            &created.id.to_string(),
            &guild_id_str,
            &new.user_id.to_string(),
        )
        .await;

    let embed = CreateEmbed::new()
        .title("Приватная комната создана")
        .description(format!(
            "Владелец: <@{}>\nУправляй комнатой кнопками ниже или командами `/room name`, `/room limit`, `/room permit`, `/room kick`.",
            new.user_id
        ))
        .color(EMBED_ACCENT);

    let _ = created
        .id
        .send_message(
            &ctx.http,
            CreateMessage::new()
                .embed(embed)
                .components(build_room_panel_components()),
        )
        .await;
}

pub async fn handle_room_button_interaction(
    ctx: &serenity::Context,
    state: &BotState,
    component: &ComponentInteraction,
) {
    let custom_id = component.data.custom_id.as_str();
    let Some(action) = custom_id.strip_prefix("vroom:") else {
        return;
    };

    let Some(guild_id) = component.guild_id else {
        return;
    };
    let user_id = component.user.id;
    let channel_id = component.channel_id;

    let Some((_room_gid, owner_id)) = state.get_temp_voice_room(&channel_id.to_string()).await else {
        let _ = component
            .create_response(
                &ctx.http,
                CreateInteractionResponse::Message(
                    CreateInteractionResponseMessage::new()
                        .content("Эта комната больше не является активной приваткой.")
                        .ephemeral(true),
                ),
            )
            .await;
        return;
    };

    if action == "claim" {
        let owner_uid = owner_id.parse::<u64>().ok().map(UserId::new);
        let (owner_present, caller_present) = {
            ctx.cache
                .guild(guild_id)
                .map(|g| {
                    let op = owner_uid
                        .and_then(|oid| g.voice_states.get(&oid))
                        .and_then(|vs| vs.channel_id)
                        == Some(channel_id);
                    let cp = g
                        .voice_states
                        .get(&user_id)
                        .and_then(|vs| vs.channel_id)
                        == Some(channel_id);
                    (op, cp)
                })
                .unwrap_or((false, false))
        };

        let reply_msg = if !caller_present {
            "Зайди в эту голосовую комнату, чтобы забрать права.".to_string()
        } else if owner_present {
            format!("Текущий владелец <@{owner_id}> всё ещё в комнате.")
        } else {
            state
                .register_temp_voice_room(
                    &channel_id.to_string(),
                    &guild_id.to_string(),
                    &user_id.to_string(),
                )
                .await;
            let _ = channel_id
                .create_permission(
                    &ctx.http,
                    PermissionOverwrite {
                        allow: Permissions::VIEW_CHANNEL
                            | Permissions::CONNECT
                            | Permissions::MANAGE_CHANNELS
                            | Permissions::MOVE_MEMBERS,
                        deny: Permissions::empty(),
                        kind: PermissionOverwriteType::Member(user_id),
                    },
                )
                .await;
            format!("Теперь владелец комнаты — <@{user_id}>.")
        };

        let _ = component
            .create_response(
                &ctx.http,
                CreateInteractionResponse::Message(
                    CreateInteractionResponseMessage::new()
                        .content(reply_msg)
                        .ephemeral(true),
                ),
            )
            .await;
        return;
    }

    if owner_id != user_id.to_string() {
        let _ = component
            .create_response(
                &ctx.http,
                CreateInteractionResponse::Message(
                    CreateInteractionResponseMessage::new()
                        .content(format!("Кнопки доступны только владельцу комнаты (<@{owner_id}>)."))
                        .ephemeral(true),
                ),
            )
            .await;
        return;
    }

    let reply_text = match action {
        "lock" => {
            let _ = apply_everyone_overwrite(
                &ctx.http,
                guild_id,
                channel_id,
                Permissions::empty(),
                Permissions::CONNECT,
            )
            .await;
            "Комната закрыта для входа."
        }
        "unlock" => {
            let _ = apply_everyone_overwrite(
                &ctx.http,
                guild_id,
                channel_id,
                Permissions::CONNECT,
                Permissions::empty(),
            )
            .await;
            "Комната снова открыта."
        }
        "hide" => {
            let _ = apply_everyone_overwrite(
                &ctx.http,
                guild_id,
                channel_id,
                Permissions::empty(),
                Permissions::VIEW_CHANNEL,
            )
            .await;
            "Комната скрыта из списка каналов."
        }
        "show" => {
            let _ = apply_everyone_overwrite(
                &ctx.http,
                guild_id,
                channel_id,
                Permissions::VIEW_CHANNEL,
                Permissions::empty(),
            )
            .await;
            "Комната снова видна участникам."
        }
        "plus" | "minus" => {
            let current_limit = {
                ctx.cache
                    .guild(guild_id)
                    .and_then(|g| g.channels.get(&channel_id).and_then(|c| c.user_limit))
                    .unwrap_or(0)
            };
            let next_limit = if action == "plus" {
                (current_limit + 1).min(99)
            } else {
                current_limit.saturating_sub(1)
            };
            let _ = channel_id
                .edit(&ctx.http, EditChannel::new().user_limit(next_limit))
                .await;
            if next_limit == 0 {
                "Лимит участников снят (без ограничений)."
            } else {
                let _ = component
                    .create_response(
                        &ctx.http,
                        CreateInteractionResponse::Message(
                            CreateInteractionResponseMessage::new()
                                .content(format!("Новый лимит комнаты: **{next_limit}** мест."))
                                .ephemeral(true),
                        ),
                    )
                    .await;
                return;
            }
        }
        _ => "Неизвестное действие.",
    };

    let _ = component
        .create_response(
            &ctx.http,
            CreateInteractionResponse::Message(
                CreateInteractionResponseMessage::new()
                    .content(reply_text)
                    .ephemeral(true),
            ),
        )
        .await;
}

#[doc = "Temporary private voice rooms (Join-to-Create)"]
#[poise::command(
    slash_command,
    guild_only,
    subcommands(
        "setup",
        "name",
        "limit",
        "lock",
        "unlock",
        "hide",
        "show",
        "permit",
        "kick",
        "claim"
    )
)]
pub async fn room(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

#[doc = "Configure or auto-create a Join-to-Create private voice lobby"]
#[poise::command(slash_command, guild_only, required_permissions = "MANAGE_GUILD")]
pub async fn setup(
    ctx: Context<'_>,
    #[description = "Existing voice channel to use as lobby (auto-created if omitted)"] lobby: Option<GuildChannel>,
    #[description = "Category where private rooms will be created"] category: Option<GuildChannel>,
    #[description = "Default user limit for new rooms (0 = unlimited)"] default_limit: Option<i64>,
) -> Result<(), Error> {
    ctx.defer().await?;
    let guild_id = ctx.guild_id().unwrap();
    let guild_id_str = guild_id.to_string();

    let category_id = match category {
        Some(cat) if cat.kind == ChannelType::Category => Some(cat.id),
        Some(_) => {
            ctx.say("Укажи именно категорию для параметра `category`.").await?;
            return Ok(());
        }
        None => None,
    };

    let lobby_id = match lobby {
        Some(ch) if ch.kind == ChannelType::Voice => ch.id,
        Some(_) => {
            ctx.say("Лобби должно быть голосовым каналом.").await?;
            return Ok(());
        }
        None => {
            let target_cat = match category_id {
                Some(cid) => cid,
                None => {
                    guild_id
                        .create_channel(
                            ctx.http(),
                            CreateChannel::new("Приватные комнаты").kind(ChannelType::Category),
                        )
                        .await?
                        .id
                }
            };
            guild_id
                .create_channel(
                    ctx.http(),
                    CreateChannel::new("➕ Создать комнату")
                        .kind(ChannelType::Voice)
                        .category(target_cat),
                )
                .await?
                .id
        }
    };

    let final_cat = category_id.or_else(|| {
        ctx.guild()
            .and_then(|g| g.channels.get(&lobby_id).and_then(|c| c.parent_id))
    });

    {
        let mut guard = ctx.data().state.db.write().await;
        let guild = guard.guilds.entry(guild_id_str.clone()).or_default();
        guild.settings.voice_lobby_channel_id = Some(lobby_id.to_string());
        guild.settings.voice_category_id = final_cat.map(|c| c.to_string());
        if let Some(lim) = default_limit {
            guild.settings.voice_room_limit = lim.clamp(0, 99);
        }
    }
    let _ = ctx.data().state.persist().await;

    ctx.data()
        .state
        .push_audit_log(
            &guild_id_str,
            "voice_lobby_configured",
            &ctx.author().name,
            &lobby_id.to_string(),
            "Configured Join-to-Create private voice rooms",
        )
        .await;

    let embed = CreateEmbed::new()
        .title("Приватки настроены")
        .description(format!(
            "Лобби: <#{lobby_id}>\nКатегория: {}\nПросто зайди в <#{lobby_id}> — Vivian создаст личную комнату и перекинет туда.",
            final_cat
                .map(|c| format!("<#{c}>"))
                .unwrap_or_else(|| "Авто".to_string())
        ))
        .color(EMBED_ACCENT);
    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

#[doc = "Rename your current private voice room"]
#[poise::command(slash_command, guild_only)]
pub async fn name(
    ctx: Context<'_>,
    #[description = "New room name"] title: String,
) -> Result<(), Error> {
    let Some((_, ch_id)) = get_owned_temp_room(ctx).await? else {
        return Ok(());
    };
    let clean: String = title.trim().chars().take(64).collect();
    if clean.is_empty() {
        ctx.say("Укажи непустое название комнаты.").await?;
        return Ok(());
    }
    ch_id.edit(ctx.http(), EditChannel::new().name(&clean)).await?;
    ctx.say(format!("Комната переименована в **{clean}**.")).await?;
    Ok(())
}

#[doc = "Set max user slots for your current private voice room (0 = unlimited)"]
#[poise::command(slash_command, guild_only)]
pub async fn limit(
    ctx: Context<'_>,
    #[description = "User limit (0-99)"] slots: u32,
) -> Result<(), Error> {
    let Some((_, ch_id)) = get_owned_temp_room(ctx).await? else {
        return Ok(());
    };
    let clamped = slots.min(99);
    ch_id
        .edit(ctx.http(), EditChannel::new().user_limit(clamped))
        .await?;
    ctx.say(if clamped == 0 {
        "Лимит мест снят.".to_string()
    } else {
        format!("Установлен лимит: **{clamped}** мест.")
    })
    .await?;
    Ok(())
}

#[doc = "Lock your current private voice room"]
#[poise::command(slash_command, guild_only)]
pub async fn lock(ctx: Context<'_>) -> Result<(), Error> {
    let Some((guild_id, ch_id)) = get_owned_temp_room(ctx).await? else {
        return Ok(());
    };
    apply_everyone_overwrite(
        ctx.http(),
        guild_id,
        ch_id,
        Permissions::empty(),
        Permissions::CONNECT,
    )
    .await?;
    ctx.say("Комната закрыта для входа.").await?;
    Ok(())
}

#[doc = "Unlock your current private voice room"]
#[poise::command(slash_command, guild_only)]
pub async fn unlock(ctx: Context<'_>) -> Result<(), Error> {
    let Some((guild_id, ch_id)) = get_owned_temp_room(ctx).await? else {
        return Ok(());
    };
    apply_everyone_overwrite(
        ctx.http(),
        guild_id,
        ch_id,
        Permissions::CONNECT,
        Permissions::empty(),
    )
    .await?;
    ctx.say("Комната открыта.").await?;
    Ok(())
}

#[doc = "Hide your current private voice room from @everyone"]
#[poise::command(slash_command, guild_only)]
pub async fn hide(ctx: Context<'_>) -> Result<(), Error> {
    let Some((guild_id, ch_id)) = get_owned_temp_room(ctx).await? else {
        return Ok(());
    };
    apply_everyone_overwrite(
        ctx.http(),
        guild_id,
        ch_id,
        Permissions::empty(),
        Permissions::VIEW_CHANNEL,
    )
    .await?;
    ctx.say("Комната скрыта.").await?;
    Ok(())
}

#[doc = "Reveal your current private voice room to @everyone"]
#[poise::command(slash_command, guild_only)]
pub async fn show(ctx: Context<'_>) -> Result<(), Error> {
    let Some((guild_id, ch_id)) = get_owned_temp_room(ctx).await? else {
        return Ok(());
    };
    apply_everyone_overwrite(
        ctx.http(),
        guild_id,
        ch_id,
        Permissions::VIEW_CHANNEL,
        Permissions::empty(),
    )
    .await?;
    ctx.say("Комната снова видна.").await?;
    Ok(())
}

#[doc = "Grant a user access to your locked or hidden private room"]
#[poise::command(slash_command, guild_only)]
pub async fn permit(
    ctx: Context<'_>,
    #[description = "Member to allow"] user: User,
) -> Result<(), Error> {
    let Some((_, ch_id)) = get_owned_temp_room(ctx).await? else {
        return Ok(());
    };
    ch_id
        .create_permission(
            ctx.http(),
            PermissionOverwrite {
                allow: Permissions::VIEW_CHANNEL | Permissions::CONNECT | Permissions::SPEAK,
                deny: Permissions::empty(),
                kind: PermissionOverwriteType::Member(user.id),
            },
        )
        .await?;
    ctx.say(format!("Пользователю <@{}> выдан доступ в комнату.", user.id))
        .await?;
    Ok(())
}

#[doc = "Kick a user from your private room and revoke access"]
#[poise::command(slash_command, guild_only)]
pub async fn kick(
    ctx: Context<'_>,
    #[description = "Member to kick from your room"] user: User,
) -> Result<(), Error> {
    let Some((guild_id, ch_id)) = get_owned_temp_room(ctx).await? else {
        return Ok(());
    };
    ch_id
        .create_permission(
            ctx.http(),
            PermissionOverwrite {
                allow: Permissions::empty(),
                deny: Permissions::CONNECT,
                kind: PermissionOverwriteType::Member(user.id),
            },
        )
        .await?;
    let in_room = {
        ctx.guild()
            .and_then(|g| g.voice_states.get(&user.id).and_then(|vs| vs.channel_id))
            == Some(ch_id)
    };
    if in_room {
        let _ = guild_id
            .edit_member(
                ctx.http(),
                user.id,
                EditMember::new().disconnect_member(),
            )
            .await;
    }
    ctx.say(format!("Пользователь <@{}> кикнут из приватной комнаты.", user.id))
        .await?;
    Ok(())
}

#[doc = "Claim ownership of your current private room if the owner left"]
#[poise::command(slash_command, guild_only)]
pub async fn claim(ctx: Context<'_>) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    let user_id = ctx.author().id;
    let voice_ch = {
        ctx.guild()
            .and_then(|g| g.voice_states.get(&user_id).and_then(|vs| vs.channel_id))
    };
    let Some(ch_id) = voice_ch else {
        ctx.say("Зайди в приватную комнату.").await?;
        return Ok(());
    };
    let Some((_, owner_id)) = ctx
        .data()
        .state
        .get_temp_voice_room(&ch_id.to_string())
        .await
    else {
        ctx.say("Ты не в приватной комнате.").await?;
        return Ok(());
    };
    if owner_id == user_id.to_string() {
        ctx.say("Ты уже владеешь этой комнатой.").await?;
        return Ok(());
    }
    let owner_present = {
        let owner_uid = owner_id.parse::<u64>().ok().map(UserId::new);
        ctx.guild()
            .and_then(|g| {
                if let Some(oid) = owner_uid {
                    g.voice_states.get(&oid).and_then(|vs| vs.channel_id)
                } else {
                    None
                }
            })
            == Some(ch_id)
    };
    if owner_present {
        ctx.say(format!("Владелец <@{owner_id}> всё ещё в комнате."))
            .await?;
        return Ok(());
    }

    ctx.data()
        .state
        .register_temp_voice_room(
            &ch_id.to_string(),
            &guild_id.to_string(),
            &user_id.to_string(),
        )
        .await;
    let _ = ch_id
        .create_permission(
            ctx.http(),
            PermissionOverwrite {
                allow: Permissions::VIEW_CHANNEL
                    | Permissions::CONNECT
                    | Permissions::MANAGE_CHANNELS
                    | Permissions::MOVE_MEMBERS,
                deny: Permissions::empty(),
                kind: PermissionOverwriteType::Member(user_id),
            },
        )
        .await;
    ctx.say(format!("Права на комнату переданы <@{user_id}>."))
        .await?;
    Ok(())
}

use crate::commands::{Context, Error};
use poise::serenity_prelude::{
    self as serenity, ActionRowComponent, ButtonKind, ButtonStyle, ChannelType,
    ComponentInteraction, CreateActionRow, CreateButton, CreateEmbed, CreateInteractionResponse,
    CreateInteractionResponseMessage, CreateMessage, EditMessage, GuildChannel, MessageId, Role,
    RoleId,
};

const EMBED_ACCENT: u32 = 0xBFB0D0;
const ROLE_PREFIX: &str = "vivian_role:";

#[derive(Debug, Clone, Copy, poise::ChoiceParameter)]
pub enum RolePanelMode {
    #[name = "multi"]
    Multi,
    #[name = "single"]
    Single,
}

impl RolePanelMode {
    fn code(self) -> &'static str {
        match self {
            Self::Multi => "m",
            Self::Single => "s",
        }
    }

    fn label_ru(self) -> &'static str {
        match self {
            Self::Multi => "Можно выбрать несколько ролей.",
            Self::Single => "Можно выбрать только одну роль из панели (при выборе новой старая снимется).",
        }
    }
}

#[derive(Debug, Clone, Copy, poise::ChoiceParameter)]
pub enum RoleButtonStyle {
    #[name = "blurple"]
    Blurple,
    #[name = "gray"]
    Gray,
    #[name = "green"]
    Green,
    #[name = "red"]
    Red,
}

impl RoleButtonStyle {
    fn to_serenity(self) -> ButtonStyle {
        match self {
            Self::Blurple => ButtonStyle::Primary,
            Self::Gray => ButtonStyle::Secondary,
            Self::Green => ButtonStyle::Success,
            Self::Red => ButtonStyle::Danger,
        }
    }
}

struct RoleButtonSpec {
    custom_id: String,
    label: String,
    style: ButtonStyle,
    role_id: u64,
    mode: String,
}

fn build_button_rows(buttons: &[RoleButtonSpec]) -> Vec<CreateActionRow> {
    let mut rows = Vec::new();
    for chunk in buttons.chunks(5) {
        let btns: Vec<CreateButton> = chunk
            .iter()
            .map(|b| {
                CreateButton::new(&b.custom_id)
                    .label(&b.label)
                    .style(b.style)
            })
            .collect();
        rows.push(CreateActionRow::Buttons(btns));
    }
    rows
}

fn parse_role_custom_id(custom_id: &str) -> Option<(String, u64)> {
    let rest = custom_id.strip_prefix(ROLE_PREFIX)?;
    let mut parts = rest.splitn(2, ':');
    let mode = parts.next()?.to_string();
    let rid = parts.next()?.parse::<u64>().ok()?;
    if mode != "m" && mode != "s" {
        return None;
    }
    Some((mode, rid))
}

fn extract_existing_buttons(msg: &serenity::Message) -> Vec<RoleButtonSpec> {
    let mut out = Vec::new();
    for row in &msg.components {
        for comp in &row.components {
            if let ActionRowComponent::Button(btn) = comp {
                if let ButtonKind::NonLink { custom_id, style } = &btn.data {
                    if let Some((mode, role_id)) = parse_role_custom_id(custom_id) {
                        let label = btn
                            .label
                            .clone()
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| format!("Role {role_id}"));
                        out.push(RoleButtonSpec {
                            custom_id: custom_id.clone(),
                            label,
                            style: *style,
                            role_id,
                            mode,
                        });
                    }
                }
            }
        }
    }
    out
}

fn clean_button_label(custom_label: Option<String>, role: &Role) -> String {
    let raw = custom_label.unwrap_or_else(|| role.name.clone());
    let trimmed: String = raw.trim().chars().take(80).collect();
    if trimmed.is_empty() {
        "Role".to_string()
    } else {
        trimmed
    }
}

fn validate_role(role: &Role, guild_id: u64) -> Result<(), &'static str> {
    if role.id.get() == guild_id {
        return Err("Нельзя добавить роль `@everyone`.");
    }
    if role.managed {
        return Err("Нельзя выдавать системную интеграционную роль (бота/буста).");
    }
    Ok(())
}

pub async fn handle_role_button_interaction(
    ctx: &serenity::Context,
    component: &ComponentInteraction,
) {
    let Some((mode, raw_role_id)) = parse_role_custom_id(&component.data.custom_id) else {
        return;
    };
    let Some(guild_id) = component.guild_id else {
        return;
    };

    let target_role = RoleId::new(raw_role_id);
    let user_id = component.user.id;

    let member = match guild_id.member(&ctx.http, user_id).await {
        Ok(m) => m,
        Err(_) => {
            let _ = component
                .create_response(
                    &ctx.http,
                    CreateInteractionResponse::Message(
                        CreateInteractionResponseMessage::new()
                            .content("Не удалось проверить твои текущие роли.")
                            .ephemeral(true),
                    ),
                )
                .await;
            return;
        }
    };

    let has_role = member.roles.contains(&target_role);
    let reply_text = if has_role {
        match ctx
            .http
            .remove_member_role(
                guild_id,
                user_id,
                target_role,
                Some("Vivian button self-role toggle"),
            )
            .await
        {
            Ok(()) => format!("Роль <@&{raw_role_id}> снята."),
            Err(_) => "Не удалось снять роль. Проверь, что роль бота Vivian стоит выше этой роли и у бота есть право **Manage Roles**.".to_string(),
        }
    } else {
        let mut swapped_out = Vec::new();
        if mode == "s" {
            for row in &component.message.components {
                for comp in &row.components {
                    if let ActionRowComponent::Button(btn) = comp {
                        if let ButtonKind::NonLink { custom_id, .. } = &btn.data {
                            if let Some((other_mode, other_rid)) = parse_role_custom_id(custom_id) {
                                if other_mode == "s" && other_rid != raw_role_id {
                                    let other_role = RoleId::new(other_rid);
                                    if member.roles.contains(&other_role)
                                        && ctx
                                            .http
                                            .remove_member_role(
                                                guild_id,
                                                user_id,
                                                other_role,
                                                Some("Vivian single-select self-role"),
                                            )
                                            .await
                                            .is_ok()
                                    {
                                        swapped_out.push(format!("<@&{other_rid}>"));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        match ctx
            .http
            .add_member_role(
                guild_id,
                user_id,
                target_role,
                Some("Vivian button self-role toggle"),
            )
            .await
        {
            Ok(()) => {
                if swapped_out.is_empty() {
                    format!("Роль <@&{raw_role_id}> выдана.")
                } else {
                    format!(
                        "Роль <@&{raw_role_id}> выдана (снято: {}).",
                        swapped_out.join(", ")
                    )
                }
            }
            Err(_) => "Не удалось выдать роль. Проверь, что роль бота Vivian стоит выше этой роли и у бота есть право **Manage Roles**.".to_string(),
        }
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

#[doc = "Interactive button self-role panels"]
#[poise::command(
    slash_command,
    guild_only,
    required_permissions = "MANAGE_ROLES",
    subcommands("panel", "add", "remove")
)]
pub async fn roles(_ctx: Context<'_>) -> Result<(), Error> {
    Ok(())
}

#[doc = "Create an interactive button role panel message"]
#[poise::command(slash_command, guild_only, required_permissions = "MANAGE_ROLES")]
#[allow(clippy::too_many_arguments)]
pub async fn panel(
    ctx: Context<'_>,
    #[description = "Panel title"] title: String,
    #[description = "Role 1 (required)"] role1: Role,
    #[description = "Panel description"] description: Option<String>,
    #[description = "Selection mode: multi (default) or single"] mode: Option<RolePanelMode>,
    #[description = "Button color style"] style: Option<RoleButtonStyle>,
    #[description = "Target text channel (defaults to current channel)"] channel: Option<GuildChannel>,
    #[description = "Custom label for role 1"] label1: Option<String>,
    #[description = "Role 2"] role2: Option<Role>,
    #[description = "Custom label for role 2"] label2: Option<String>,
    #[description = "Role 3"] role3: Option<Role>,
    #[description = "Custom label for role 3"] label3: Option<String>,
    #[description = "Role 4"] role4: Option<Role>,
    #[description = "Custom label for role 4"] label4: Option<String>,
    #[description = "Role 5"] role5: Option<Role>,
    #[description = "Custom label for role 5"] label5: Option<String>,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    let target_channel = match channel {
        Some(ch) => {
            if !matches!(ch.kind, ChannelType::Text | ChannelType::News) {
                ctx.send(
                    poise::CreateReply::default()
                        .content("Канал панели должен быть текстовым.")
                        .ephemeral(true),
                )
                .await?;
                return Ok(());
            }
            ch.id
        }
        None => ctx.channel_id(),
    };

    let selected_mode = mode.unwrap_or(RolePanelMode::Multi);
    let selected_style = style.unwrap_or(RoleButtonStyle::Blurple).to_serenity();
    let mode_code = selected_mode.code();

    let candidates = [
        (Some(role1), label1),
        (role2, label2),
        (role3, label3),
        (role4, label4),
        (role5, label5),
    ];

    let mut specs: Vec<RoleButtonSpec> = Vec::new();
    for (role_opt, label_opt) in candidates {
        let Some(role) = role_opt else {
            continue;
        };
        if let Err(reason) = validate_role(&role, guild_id.get()) {
            ctx.send(
                poise::CreateReply::default()
                    .content(reason)
                    .ephemeral(true),
            )
            .await?;
            return Ok(());
        }
        if specs.iter().any(|s| s.role_id == role.id.get()) {
            continue;
        }
        specs.push(RoleButtonSpec {
            custom_id: format!("{ROLE_PREFIX}{mode_code}:{}", role.id.get()),
            label: clean_button_label(label_opt, &role),
            style: selected_style,
            role_id: role.id.get(),
            mode: mode_code.to_string(),
        });
    }

    let role_list: String = specs
        .iter()
        .map(|s| format!("• **{}** — <@&{}>", s.label, s.role_id))
        .collect::<Vec<_>>()
        .join("\n");

    let clean_title: String = title.trim().chars().take(200).collect();
    let desc_body = description
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("{s}\n\n{role_list}\n\n_{}_", selected_mode.label_ru()))
        .unwrap_or_else(|| format!("{role_list}\n\n_{}_", selected_mode.label_ru()));

    let embed = CreateEmbed::new()
        .title(if clean_title.is_empty() {
            "Выбор ролей".to_string()
        } else {
            clean_title
        })
        .description(desc_body)
        .color(EMBED_ACCENT);

    let sent = target_channel
        .send_message(
            ctx.http(),
            CreateMessage::new()
                .embed(embed)
                .components(build_button_rows(&specs)),
        )
        .await?;

    ctx.data()
        .state
        .push_audit_log(
            &guild_id.to_string(),
            "role_panel_created",
            &ctx.author().name,
            &sent.id.to_string(),
            &format!("Created button role panel with {} roles", specs.len()),
        )
        .await;

    ctx.send(
        poise::CreateReply::default()
            .content(format!(
                "Панель ролей опубликована в <#{target_channel}>.\nID сообщения: `{}` (используй его для `/roles add` и `/roles remove`).",
                sent.id
            ))
            .ephemeral(true),
    )
    .await?;
    Ok(())
}

#[doc = "Add another role button to an existing Vivian role panel message"]
#[poise::command(slash_command, guild_only, required_permissions = "MANAGE_ROLES")]
pub async fn add(
    ctx: Context<'_>,
    #[description = "Message ID of the Vivian role panel"] message_id: String,
    #[description = "Role to add"] role: Role,
    #[description = "Custom button label"] label: Option<String>,
    #[description = "Channel containing the panel (defaults to current channel)"] channel: Option<GuildChannel>,
    #[description = "Button style"] style: Option<RoleButtonStyle>,
    #[description = "Override mode (multi or single)"] mode: Option<RolePanelMode>,
) -> Result<(), Error> {
    let guild_id = ctx.guild_id().unwrap();
    if let Err(reason) = validate_role(&role, guild_id.get()) {
        ctx.send(
            poise::CreateReply::default()
                .content(reason)
                .ephemeral(true),
        )
        .await?;
        return Ok(());
    }

    let Ok(raw_msg_id) = message_id.trim().parse::<u64>() else {
        ctx.send(
            poise::CreateReply::default()
                .content("Некорректный ID сообщения.")
                .ephemeral(true),
        )
        .await?;
        return Ok(());
    };
    let msg_id = MessageId::new(raw_msg_id);
    let target_channel = channel.map(|c| c.id).unwrap_or_else(|| ctx.channel_id());

    let msg = target_channel.message(ctx.http(), msg_id).await?;
    let bot_id = ctx.cache().current_user().id;
    if msg.author.id != bot_id {
        ctx.send(
            poise::CreateReply::default()
                .content("Редактировать можно только сообщения, отправленные Vivian.")
                .ephemeral(true),
        )
        .await?;
        return Ok(());
    }

    let mut specs = extract_existing_buttons(&msg);
    if specs.iter().any(|s| s.role_id == role.id.get()) {
        ctx.send(
            poise::CreateReply::default()
                .content(format!("Кнопка для <@&{}> уже есть на этой панели.", role.id))
                .ephemeral(true),
        )
        .await?;
        return Ok(());
    }
    if specs.len() >= 25 {
        ctx.send(
            poise::CreateReply::default()
                .content("Достигнут лимит Discord: максимум 25 кнопок на одном сообщении.")
                .ephemeral(true),
        )
        .await?;
        return Ok(());
    }

    let mode_code = mode
        .map(|m| m.code().to_string())
        .or_else(|| specs.first().map(|s| s.mode.clone()))
        .unwrap_or_else(|| "m".to_string());

    let btn_style = style.unwrap_or(RoleButtonStyle::Blurple).to_serenity();
    specs.push(RoleButtonSpec {
        custom_id: format!("{ROLE_PREFIX}{mode_code}:{}", role.id.get()),
        label: clean_button_label(label, &role),
        style: btn_style,
        role_id: role.id.get(),
        mode: mode_code,
    });

    target_channel
        .edit_message(
            ctx.http(),
            msg_id,
            EditMessage::new().components(build_button_rows(&specs)),
        )
        .await?;

    ctx.send(
        poise::CreateReply::default()
            .content(format!("Роль <@&{}> добавлена на панель `{msg_id}`.", role.id))
            .ephemeral(true),
    )
    .await?;
    Ok(())
}

#[doc = "Remove a role button from an existing Vivian role panel message"]
#[poise::command(slash_command, guild_only, required_permissions = "MANAGE_ROLES")]
pub async fn remove(
    ctx: Context<'_>,
    #[description = "Message ID of the Vivian role panel"] message_id: String,
    #[description = "Role button to remove"] role: Role,
    #[description = "Channel containing the panel (defaults to current channel)"] channel: Option<GuildChannel>,
) -> Result<(), Error> {
    let Ok(raw_msg_id) = message_id.trim().parse::<u64>() else {
        ctx.send(
            poise::CreateReply::default()
                .content("Некорректный ID сообщения.")
                .ephemeral(true),
        )
        .await?;
        return Ok(());
    };
    let msg_id = MessageId::new(raw_msg_id);
    let target_channel = channel.map(|c| c.id).unwrap_or_else(|| ctx.channel_id());

    let msg = target_channel.message(ctx.http(), msg_id).await?;
    let bot_id = ctx.cache().current_user().id;
    if msg.author.id != bot_id {
        ctx.send(
            poise::CreateReply::default()
                .content("Редактировать можно только сообщения, отправленные Vivian.")
                .ephemeral(true),
        )
        .await?;
        return Ok(());
    }

    let mut specs = extract_existing_buttons(&msg);
    let before = specs.len();
    specs.retain(|s| s.role_id != role.id.get());
    if specs.len() == before {
        ctx.send(
            poise::CreateReply::default()
                .content(format!("Кнопка для <@&{}> не найдена на панели `{msg_id}`.", role.id))
                .ephemeral(true),
        )
        .await?;
        return Ok(());
    }

    target_channel
        .edit_message(
            ctx.http(),
            msg_id,
            EditMessage::new().components(build_button_rows(&specs)),
        )
        .await?;

    ctx.send(
        poise::CreateReply::default()
            .content(format!("Кнопка <@&{}> удалена с панели `{msg_id}`.", role.id))
            .ephemeral(true),
    )
    .await?;
    Ok(())
}

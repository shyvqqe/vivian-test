mod cards;
mod commands;
mod config;
mod models;
mod music;
mod security;
mod services;
mod store;
mod web;

use commands::CommandData;
use config::AppConfig;
use poise::serenity_prelude::{self as serenity, FullEvent, GatewayIntents, VoiceGatewayManager};
use std::sync::Arc;
use store::BotState;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .init();

    let config = AppConfig::from_env()?;
    let http_client = reqwest::Client::new();
    let nodelink = music::NodeLinkManager::new(
        config.nodelink_url.clone(),
        config.nodelink_password.clone(),
        http_client,
    );
    let state = BotState::load(&config.data_dir, nodelink.clone()).await?;
    nodelink.attach_bot_state(state.clone()).await;
    nodelink.spawn_ws_loop();

    let listener = tokio::net::TcpListener::bind(&config.web_bind_addr).await?;
    if config.enable_web {
        let web_state = web::WebState {
            bot: state.clone(),
            config: config.clone(),
        };
        tracing::info!("Vivian web API listening on {}", config.web_bind_addr);
        tokio::spawn(async move {
            if let Err(err) = axum::serve(listener, web::build_router(web_state)).await {
                tracing::error!("Axum web server stopped: {err}");
            }
        });
    } else {
        let health_state = state.clone();
        tracing::info!("Vivian health endpoint listening on {}", config.web_bind_addr);
        tokio::spawn(async move {
            let health_router = axum::Router::new()
                .route("/", axum::routing::get(|| async { "ok" }))
                .route("/healthz", axum::routing::get(|| async { "ok" }))
                .route(
                    "/tts/:id",
                    axum::routing::get(
                        |axum::extract::State(bot): axum::extract::State<BotState>,
                         axum::extract::Path(clip_id): axum::extract::Path<String>| async move {
                            web::serve_tts_clip(&bot, &clip_id).await
                        },
                    ),
                )
                .with_state(health_state);
            if let Err(err) = axum::serve(listener, health_router).await {
                tracing::error!("Health server stopped: {err}");
            }
        });
    }

    let bot_state = state.clone();
    let bot_config = config.clone();

    let framework = poise::Framework::builder()
        .options(poise::FrameworkOptions {
            commands: vec![
                commands::admin::setup(),
                commands::admin::config(),
                commands::admin::logs(),
                commands::admin::serverinfo(),
                commands::admin::help(),
                commands::backup::backup(),
                commands::rooms::room(),
                commands::roles::roles(),
                commands::music::play(),
                commands::music::voice(),
                commands::music::pause(),
                commands::music::resume(),
                commands::music::skip(),
                commands::music::stop(),
                commands::music::seek(),
                commands::music::volume(),
                commands::music::loop_mode(),
                commands::music::shuffle(),
                commands::music::remove(),
                commands::music::clear(),
                commands::music::stay_247(),
                commands::music::nowplaying(),
                commands::music::queue(),
                commands::moderation::warn(),
                commands::moderation::warnings(),
                commands::moderation::jail(),
                commands::moderation::unjail(),
                commands::moderation::mute(),
                commands::moderation::unmute(),
                commands::moderation::kick(),
                commands::moderation::ban(),
                commands::moderation::purge(),
                commands::moderation::lockdown(),
                commands::moderation::unlock(),
                commands::moderation::scan(),
                commands::moderation::threatcheck(),
                commands::casino::poker(),
                commands::casino::blackjack(),
                commands::casino::slots(),
                commands::casino::roulette(),
                commands::casino::coinflip(),
                commands::community::profile(),
                commands::community::card(),
                commands::community::info(),
                commands::games::game(),
                commands::community::daily(),
                commands::community::balance(),
                commands::community::pay(),
                commands::community::leaderboard(),
                commands::community::set_profile(),
                commands::community::wall_post(),
                commands::community::friend(),
                commands::community::marry(),
                commands::community::divorce(),
                commands::community::ask(),
                commands::community::image(),
            ],
            prefix_options: poise::PrefixFrameworkOptions {
                prefix: Some("!".into()),
                ..Default::default()
            },
            pre_command: |ctx| {
                Box::pin(async move {
                    if let Some(gid) = ctx.guild_id() {
                        ctx.data().state.increment_commands(&gid.to_string()).await;
                    }
                })
            },
            event_handler: |ctx, event, _framework, data| {
                Box::pin(async move {
                    match event {
                        FullEvent::Ready { data_about_bot, .. } => {
                            tracing::info!("Vivian online as {}", data_about_bot.user.name);
                            data.state
                                .attach_discord_handles(ctx.http.clone(), ctx.cache.clone())
                                .await;
                            services::spawn_background_tasks(ctx.clone(), data.state.clone());
                        }
                        FullEvent::GuildMemberAddition { new_member } => {
                            services::handle_member_join(ctx, &data.state, &data.config, new_member).await;
                        }
                        FullEvent::Message { new_message } => {
                            services::handle_message(ctx, &data.state, &data.config, new_message).await;
                        }
                        FullEvent::GuildAuditLogEntryCreate { entry, guild_id } => {
                            services::handle_audit_log_entry(ctx, &data.state, &data.config, entry, *guild_id).await;
                        }
                        FullEvent::VoiceStateUpdate { old, new } => {
                            commands::rooms::handle_voice_state_update(ctx, &data.state, old, new).await;
                        }
                        FullEvent::InteractionCreate { interaction } => {
                            if let serenity::Interaction::Component(component) = interaction {
                                if component.data.custom_id.starts_with("vroom:") {
                                    commands::rooms::handle_room_button_interaction(
                                        ctx,
                                        &data.state,
                                        component,
                                    )
                                    .await;
                                } else if component.data.custom_id.starts_with("vivian_role:") {
                                    commands::roles::handle_role_button_interaction(ctx, component)
                                        .await;
                                }
                            }
                        }
                        _ => {}
                    }
                    Ok(())
                })
            },
            ..Default::default()
        })
        .setup(|ctx, _ready, framework| {
            Box::pin(async move {
                poise::builtins::register_globally(ctx, &framework.options().commands).await?;
                Ok(CommandData {
                    state: bot_state,
                    config: bot_config,
                })
            })
        })
        .build();

    let intents = GatewayIntents::GUILD_MESSAGES
        | GatewayIntents::GUILD_MEMBERS
        | GatewayIntents::GUILD_MODERATION
        | GatewayIntents::GUILD_VOICE_STATES
        | GatewayIntents::MESSAGE_CONTENT
        | GatewayIntents::GUILDS;

    tracing::info!("Initializing Discord client");
    let voice_manager: Arc<dyn VoiceGatewayManager> = nodelink;
    let mut client = serenity::ClientBuilder::new(&config.discord_token, intents)
        .framework(framework)
        .voice_manager_arc(voice_manager)
        .await?;

    tracing::info!("Connecting to Discord gateway");
    if let Err(err) = client.start().await {
        tracing::error!("Discord client stopped with error: {err}");
        return Err(err.into());
    }
    Ok(())
}

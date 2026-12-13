mod commands;
mod config;
mod models;
mod music;
mod services;
mod store;
mod web;

use commands::CommandData;
use config::AppConfig;
use poise::serenity_prelude::{self as serenity, FullEvent, GatewayIntents};
use songbird::SerenityInit;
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
    music::init_ytdlp_runtime(&config.ytdlp_bin);
    music::spawn_ytdlp_warmup(config.ytdlp_bin.clone());
    let state = BotState::load(&config.data_dir).await?;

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
        tracing::info!("Vivian health endpoint listening on {}", config.web_bind_addr);
        tokio::spawn(async move {
            let health_router = axum::Router::new()
                .route("/", axum::routing::get(|| async { "ok" }))
                .route("/healthz", axum::routing::get(|| async { "ok" }));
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
                commands::music::play(),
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
                commands::community::profile(),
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
                            let sb = songbird::get(ctx).await;
                            data.state
                                .attach_discord_handles(ctx.http.clone(), ctx.cache.clone(), sb)
                                .await;
                            services::spawn_background_tasks(ctx.clone(), data.state.clone());
                        }
                        FullEvent::GuildMemberAddition { new_member } => {
                            services::handle_member_join(ctx, &data.state, new_member).await;
                        }
                        FullEvent::Message { new_message } => {
                            services::handle_message(ctx, &data.state, new_message).await;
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
        | GatewayIntents::GUILD_VOICE_STATES
        | GatewayIntents::MESSAGE_CONTENT
        | GatewayIntents::GUILDS;

    let mut client = serenity::ClientBuilder::new(&config.discord_token, intents)
        .framework(framework)
        .register_songbird()
        .await?;

    client.start().await?;
    Ok(())
}

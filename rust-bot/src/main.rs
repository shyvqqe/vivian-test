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
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .init();

    let config = AppConfig::from_env()?;
    let state = BotState::load(&config.data_dir).await?;

    // Start Axum dashboard & public profile web server
    let web_state = web::WebState {
        bot: state.clone(),
        config: config.clone(),
    };
    let listener = tokio::net::TcpListener::bind(&config.web_bind_addr).await?;
    tracing::info!("Vivian web API listening on {}", config.web_bind_addr);
    tokio::spawn(async move {
        if let Err(err) = axum::serve(listener, web::build_router(web_state)).await {
            tracing::error!("Axum web server stopped: {err}");
        }
    });

    let bot_state = state.clone();
    let bot_config = config.clone();

    let framework = poise::Framework::builder()
        .options(poise::FrameworkOptions {
            commands: vec![
                commands::music::play(),
                commands::music::pause(),
                commands::music::resume(),
                commands::music::skip(),
                commands::music::stop(),
                commands::music::volume(),
                commands::music::loop_mode(),
                commands::music::shuffle(),
                commands::music::stay_247(),
                commands::music::queue(),
                commands::moderation::warn(),
                commands::moderation::jail(),
                commands::moderation::ban(),
                commands::moderation::purge(),
                commands::community::profile(),
                commands::community::daily(),
                commands::community::set_profile(),
                commands::community::wall_post(),
            ],
            prefix_options: poise::PrefixFrameworkOptions {
                prefix: Some("!".into()),
                ..Default::default()
            },
            event_handler: |ctx, event, _framework, data| {
                Box::pin(async move {
                    match event {
                        FullEvent::Ready { data_about_bot, .. } => {
                            tracing::info!("Vivian online as {}", data_about_bot.user.name);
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

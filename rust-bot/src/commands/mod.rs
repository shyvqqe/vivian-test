pub mod admin;
pub mod backup;
pub mod casino;
pub mod community;
pub mod games;
pub mod moderation;
pub mod music;
pub mod roles;
pub mod rooms;

use crate::config::AppConfig;
use crate::store::BotState;

pub struct CommandData {
    pub state: BotState,
    pub config: AppConfig,
}

pub type Error = anyhow::Error;
pub type Context<'a> = poise::Context<'a, CommandData, Error>;

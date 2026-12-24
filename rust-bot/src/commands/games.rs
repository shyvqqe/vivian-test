use crate::commands::{Context, Error};
use poise::serenity_prelude::{Attachment, CreateEmbed, User};

const EMBED_ACCENT: u32 = 0xBFB0D0;

#[derive(Debug, poise::ChoiceParameter)]
pub enum GameChoice {
    #[name = "chess"]
    Chess,
    #[name = "checkers"]
    Checkers,
    #[name = "connect4"]
    Connect4,
    #[name = "tictactoe"]
    TicTacToe,
}

impl GameChoice {
    fn label(&self) -> &'static str {
        match self {
            Self::Chess => "Шахматы (Chess 8×8)",
            Self::Checkers => "Шашки (Checkers 8×8)",
            Self::Connect4 => "4 в ряд (Connect Four)",
            Self::TicTacToe => "Крестики-нолики (3×3)",
        }
    }

    fn preview_board(&self) -> &'static str {
        match self {
            Self::Chess => {
                "```\n8 ♜ ♞ ♝ ♛ ♚ ♝ ♞ ♜\n7 ♟ ♟ ♟ ♟ ♟ ♟ ♟ ♟\n6 · · · · · · · ·\n5 · · · · · · · ·\n4 · · · · · · · ·\n3 · · · · · · · ·\n2 ♙ ♙ ♙ ♙ ♙ ♙ ♙ ♙\n1 ♖ ♘ ♗ ♕ ♔ ♗ ♘ ♖\n  a b c d e f g h\n```"
            }
            Self::Checkers => {
                "```\n8 · ⚫ · ⚫ · ⚫ · ⚫\n7 ⚫ · ⚫ · ⚫ · ⚫ ·\n6 · ⚫ · ⚫ · ⚫ · ⚫\n5 · · · · · · · ·\n4 · · · · · · · ·\n3 ⚪ · ⚪ · ⚪ · ⚪ ·\n2 · ⚪ · ⚪ · ⚪ · ⚪\n1 ⚪ · ⚪ · ⚪ · ⚪ ·\n```"
            }
            Self::Connect4 => {
                "```\n| · · · · · · · |\n| · · · · · · · |\n| · · · · · · · |\n| · · · · · · · |\n| · · · · · · · |\n| · · · · · · · |\n  1 2 3 4 5 6 7\n```"
            }
            Self::TicTacToe => "```\n1 | 2 | 3\n--+---+--\n4 | 5 | 6\n--+---+--\n7 | 8 | 9\n```",
        }
    }
}

#[doc = "Start Chess, Checkers, Connect Four, or Tic-Tac-Toe with GIF/Video reactions"]
#[poise::command(slash_command, prefix_command, guild_only)]
pub async fn game(
    ctx: Context<'_>,
    #[description = "Game (chess, checkers, connect4, tictactoe)"] mode: Option<GameChoice>,
    #[description = "Opponent user (leave empty to play Vivian AI)"] opponent: Option<User>,
    #[description = "Optional GIF / MP4 / WebM attachment for the match"] media: Option<Attachment>,
    #[description = "Optional Tenor / Giphy / Discord GIF or video URL"] media_url: Option<String>,
) -> Result<(), Error> {
    let chosen = mode.unwrap_or(GameChoice::Chess);
    let vs_label = opponent
        .as_ref()
        .map(|u| format!("**{}** vs **{}**", ctx.author().name, u.name))
        .unwrap_or_else(|| format!("**{}** vs **Vivian AI**", ctx.author().name));

    let base_url = ctx.data().config.public_site_url.trim_end_matches('/');
    let arena_url = format!("{base_url}/game");

    let mut desc = format!(
        "{vs_label}\nРежим: **{}**\n{}\nИнтерактивная доска, ходы и видео/GIF-театр:\n{arena_url}",
        chosen.label(),
        chosen.preview_board()
    );

    let mut embed = CreateEmbed::new()
        .title(format!("Vivian /game · {}", chosen.label()))
        .description(desc.clone())
        .color(EMBED_ACCENT);

    if let Some(att) = media {
        desc.push_str(&format!("\nМедиа-реакция: {}", att.url));
        embed = embed.description(desc).image(att.url);
    } else if let Some(raw_url) = media_url {
        if let Ok(parsed) = reqwest::Url::parse(raw_url.trim()) {
            let allowed = matches!(
                parsed.host_str(),
                Some("media.tenor.com" | "c.tenor.com" | "i.giphy.com" | "media.giphy.com" | "cdn.discordapp.com" | "media.discordapp.net")
            );
            if parsed.scheme() == "https" && allowed {
                desc.push_str(&format!("\nGIF / Видео: {}", parsed));
                embed = embed.description(desc).image(parsed.to_string());
            }
        }
    }

    ctx.send(poise::CreateReply::default().embed(embed)).await?;
    Ok(())
}

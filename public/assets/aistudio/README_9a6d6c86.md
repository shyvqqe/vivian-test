# Vivian — Discord bot (Rust)

Music (Lavalink 4), AI chat (Gemini / Groq / DeepSeek / OpenRouter), economy and profiles, private voice rooms,
moderation, welcome / auto-role / anti-raid, FileGuard, reminders and focus sessions, web dashboard.

## Run
1. `cp .env.example .env` and fill in `DISCORD_TOKEN`, `DASHBOARD_BASE_URL`, Discord OAuth values and the Lavalink password.
2. `docker compose up -d` (bot + Lavalink) or `cargo run --release`.

## Commands added in this version
`/invite` `/support` `/vote` `/privacy` `/terms` `/deletemydata` `/stats` `/serverinfo` `/userinfo` `/avatar` `/config`
`/remind` `/reminders` `/remind_cancel` `/focus start|stop` `/summarize` `/translate`

## Server modules (dashboard → settings)
Economy, games, AI (optional single channel), birthdays, welcome message (`{user}` `{server}` `{count}`), auto-role,
invite-link filter, anti-raid, FileGuard, mod-log channel, warning ladder.
Welcome / auto-role / anti-raid need the **Server Members Intent**: enable it in the Developer Portal, then set `ENABLE_MEMBERS_INTENT=true`.

## top.gg checklist
- [ ] Bot is online 24/7 and answers `/help`, `/ping`.
- [ ] Description (English) explains what the bot does and lists main commands.
- [ ] `/invite` link has no `Administrator` permission (it does not).
- [ ] Privacy policy URL: `https://YOUR-DOMAIN/privacy`, Terms: `https://YOUR-DOMAIN/terms`.
- [ ] Support server: set `SUPPORT_SERVER_URL`.
- [ ] Integrations → copy token to `TOPGG_TOKEN` (server count and command list are posted automatically).
- [ ] Webhook URL `https://YOUR-DOMAIN/topgg/webhook` + secret in `TOPGG_WEBHOOK_SECRET` (vote rewards via `/vote claim:true`).
- [ ] Message Content intent is enabled in the portal and justified (prefix commands, AI mentions, auto-moderation).
- [ ] No NSFW content; AI replies have safety rules; users can delete their data with `/deletemydata`.

## Privacy summary
Message text is not stored (only XP/counts). AI history is capped at 80 entries per user and server (`/forget` clears it).
FileGuard sends only SHA-256 hashes of risky attachments to VirusTotal.

## Suggested top.gg description
**Vivian** — music, AI chat, economy, private voice rooms and light moderation in one Rust-powered bot.
Play music from YouTube/SoundCloud with filters and playlists, chat with AI (`/ask`, mention), summarize channels (`/summarize`),
translate (`/translate`), set reminders and focus sessions, earn coins, build profiles and walls, create private voice rooms,
protect your server with warnings, mod-log, anti-raid and attachment scanning. Doesn't need Administrator. Dashboard included.

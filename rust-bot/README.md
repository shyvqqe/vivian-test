# Vivian (`vivian.lat`) — Rust Discord Bot + NodeLink

Полноценный Discord-бот на **Rust** (Serenity + Poise + **NodeLink v3.9.0**), работающий внутри Discord (`ENABLE_WEB=false` по умолчанию) и настроенный под деплой на **Fly.io**.

## Музыка и команды в Discord (42 команды, `/` и `!`)

- **Музыка и озвучка (NodeLink v3.9.0, протокол Lavalink v4 + Discord DAVE E2EE + Fish Audio TTS)**:
  - Поддержка поиска и прямых ссылок YouTube, SoundCloud, Spotify, Яндекс.Музыки и прямых аудиопотоков.
  - Озвучка текста голосом прямо в голосовом канале через `/voice` (Fish Audio API).
  - Команды: `/play`, `/voice`, `/pause`, `/resume`, `/skip`, `/stop`, `/seek`, `/volume`, `/loop_mode`, `/shuffle`, `/remove`, `/clear`, `/stay_247`, `/nowplaying`, `/queue`.
- **Анти-рейд, модерация, экономика, профили и AI**:
  - Команды: `/warn`, `/warnings`, `/jail`, `/unjail`, `/mute`, `/unmute`, `/kick`, `/ban`, `/purge`, `/lockdown`, `/unlock`, `/logs`, `/setup`, `/config`, `/serverinfo`, `/help`, `/profile`, `/daily`, `/balance`, `/pay`, `/leaderboard`, `/set_profile`, `/wall_post`, `/friend`, `/marry`, `/divorce`, `/ask`.

## Деплой на Fly.io

1. Задайте токен бота:
   ```bash
   fly secrets set DISCORD_TOKEN="ваш_токен_бота" -a vivian-test-4dmsjw
   ```
2. Для озвучки `/voice` задайте ключ Fish Audio (и при желании ID голоса по умолчанию):
   ```bash
   fly secrets set FISH_AUDIO_API_KEY="ваш_ключ_fish_audio" -a vivian-test-4dmsjw
   ```
3. При необходимости проксировать YouTube через ваш VPN (`trojan://...`, `vless://...`, `socks5://...` или `http://...`):
   ```bash
   fly secrets set VPN_PROXY_URI="trojan://..." -a vivian-test-4dmsjw
   ```
4. Запустите деплой:
   ```bash
   fly deploy -a vivian-test-4dmsjw --ha=false
   ```

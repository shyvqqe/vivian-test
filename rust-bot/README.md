# Vivian (`vivian.lat`) — Rust Discord Bot & Web Hub

Многофункциональный Discord-бот на **Rust** (Serenity + Poise + Songbird + Axum), объединяющий музыкальный плеер, защиту от рейдов, автомодерацию, экономику, систему уровней, AI-команду, публичные профили и веб-панель управления.

## Возможности

- **Музыка (Songbird + `yt-dlp`)**:
  - Воспроизведение с YouTube, SoundCloud, прямых аудиопотоков, а также резолв треков Spotify (через oEmbed) и Яндекс.Музыки.
  - Команды: `/play`, `/pause`, `/resume`, `/skip`, `/stop`, `/seek`, `/volume`, `/loop_mode`, `/shuffle`, `/remove`, `/clear`, `/stay_247`, `/nowplaying`, `/queue`.
  - Синхронизация очереди, громкости, паузы/пропуска и режима 24/7 с веб-дашбордом (`/api/guilds/:id/music`).
- **Анти-рейд и модерация**:
  - Автодетектор массовых входов (скользящее окно времени) с автоматической выдачей карантинной роли (`jail_role_id`).
  - Фильтры ссылок, заблокированных доменов, тихих часов (`quiet_hours`), авто-ролей (`auto_role_ids`) и флуда/спама.
  - Команды `/warn`, `/warnings`, `/jail`, `/unjail`, `/mute`, `/unmute`, `/kick`, `/ban`, `/purge`, `/lockdown`, `/unlock` с журналом аудита.
- **Сообщество, экономика, AI и публичные профили**:
  - Начисление XP с анти-спам кулдауном, уровни, `/profile`, `/daily`, `/balance`, `/pay`, `/leaderboard`, `/set_profile`, `/wall_post`, `/friend`, `/marry`, `/divorce`, `/ask`.
  - Публичное API `/api/public/guilds/:guild_id/members/:member_id` со стеной, лайками и редактированием статуса.
- **Веб-дашборд на Axum**:
  - Discord OAuth2 (`/auth/login`, `/auth/callback`, `/auth/logout`), подписанные `HttpOnly`-сессии (HMAC-SHA256), CSRF-защита (`X-CSRF-Token`), проверка права `Manage Server` и валидация настроек.

## Запуск локально

1. Установите Rust (`rustup`), `ffmpeg` и `yt-dlp`.
2. Соберите фронтенд из корня репозитория:
   ```bash
   npm install
   npm run build
   ```
3. Скопируйте `.env.example` в `.env`, укажите `DISCORD_TOKEN`, `DISCORD_CLIENT_ID`, `DISCORD_CLIENT_SECRET`, `SESSION_SECRET` и запустите:
   ```bash
   cd rust-bot
   cargo run --release
   ```

# Vivian (`vivian.lat`) — Rust Discord Bot & Web Hub

Многофункциональный Discord-бот на **Rust** (Serenity + Poise + Songbird + Axum), объединяющий музыкальный плеер высокого качества, защиту от рейдов, автомодерацию, экономику, систему уровней, публичные профили и веб-панель управления.

## Возможности

- **Музыка (Songbird + `yt-dlp`)**:
  - Воспроизведение с YouTube, SoundCloud, прямых аудиопотоков, а также поиск по ссылкам Spotify и Яндекс.Музыки.
  - Команды: `/play`, `/pause`, `/resume`, `/skip`, `/stop`, `/queue`, `/nowplaying`, `/volume`, `/loop`, `/shuffle`, `/seek`, `/remove`, `/clear`, `/247`.
  - Синхронизация очереди и состояния плеера с веб-дашбордом (`/api/guilds/:id/music`).
- **Анти-рейд и модерация**:
  - Автодетектор массовых входов (скользящее окно времени) с автоматической блокировкой или выдачей карантинной роли (`jail_role_id`).
  - Фильтры ссылок, заблокированных доменов и флуда/спама.
  - Команды `/ban`, `/kick`, `/mute`, `/jail`, `/unjail`, `/warn`, `/warnings`, `/purge`, `/lockdown`, `/unlock` с журналом аудита.
- **Сообщество, экономика и публичные профили**:
  - Начисление XP с анти-спам кулдауном, уровни, `/rank`, `/daily`, `/balance`, `/pay`, `/profile`, друзья, браки и стена профиля.
  - Публичное API `/api/public/guilds/:guild_id/members/:member_id` с проверкой приватности.
- **Веб-дашборд на Axum**:
  - Настоящий Discord OAuth2, подписанные `HttpOnly`-сессии (HMAC-SHA256), CSRF-защита (`X-CSRF-Token`), проверка права `Manage Server` и валидация настроек.

## Запуск локально

1. Установите Rust (`rustup`), `ffmpeg` и `yt-dlp` (для воспроизведения музыки).
2. Соберите фронтенд из корня репозитория:
   ```bash
   npm install
   npm run build
   ```
3. Скопируйте конфиг и запустите бота:
   ```bash
   cd rust-bot
   cp .env.example .env
   # заполните DISCORD_TOKEN, DISCORD_CLIENT_ID, DISCORD_CLIENT_SECRET, SESSION_SECRET
   cargo run --release
   ```

# Vivian (`vivian.lat`) — Rust Discord Bot

Полноценный Discord-бот на **Rust** (Serenity + Poise + Songbird), работающий полностью внутри Discord без веб-сайта (`ENABLE_WEB=false` по умолчанию) и настроенный под деплой на **Fly.io**.

## Музыка и команды в Discord (41 команда, `/` и `!`)

- **Музыка (Songbird + `yt-dlp[default]` + Deno + `ffmpeg` + `libopus`)**:
  - Поддержка текстового поиска на YouTube (например `/play green wet land`), прямых ссылок YouTube, SoundCloud, аудиопотоков, а также резолв треков Spotify и Яндекс.Музыки.
  - Команды: `/play`, `/pause`, `/resume`, `/skip`, `/stop`, `/seek`, `/volume`, `/loop_mode`, `/shuffle`, `/remove`, `/clear`, `/stay_247`, `/nowplaying`, `/queue`.
- **Анти-рейд и модерация**:
  - Автодетектор массовых входов за 15 секунд с выдачей карантинной роли (`jail_role_id`) и авто-снятием по таймеру.
  - Авто-роли при входе, фильтры ссылок/доменов, анти-флуд, тихие часы (`quiet_hours`), освобождение стаффа.
  - Команды: `/warn`, `/warnings`, `/jail`, `/unjail`, `/mute`, `/unmute`, `/kick`, `/ban`, `/purge`, `/lockdown`, `/unlock`, `/logs`.
- **Настройка и управление прямо в Discord**:
  - `/setup` — назначение каналов приветствия, аудит-логов, повышений уровня, а также ролей `jail_role`, `auto_role`, `staff_role`.
  - `/config` — включение/отключение модулей, порога анти-рейда, длительности карантина, валюты, ежедневной награды и блокировки доменов.
  - `/serverinfo`, `/help` — статистика сервера и список всех команд.
- **Сообщество, экономика и AI**:
  - Начисление XP с кулдауном, уровни и объявления о повышении.
  - Команды: `/profile`, `/daily`, `/balance`, `/pay`, `/leaderboard`, `/set_profile`, `/wall_post`, `/friend`, `/marry`, `/divorce`, `/ask` (Gemini при наличии `GEMINI_API_KEY`).

## Деплой на Fly.io

В корне репозитория находится `fly.toml` для приложения `vivian-test`, который собирает `rust-bot/Dockerfile` как фоновый Discord-воркер (1 GB RAM, `deno` + `yt-dlp[default]` + `ffmpeg` + `libopus0`).

1. Задайте секрет токена бота на Fly.io:
   ```bash
   fly secrets set DISCORD_TOKEN="ваш_токен_бота" -a vivian-test
   ```
2. Для обхода проверки YouTube («Sign in to confirm you're not a bot») на облачном IP экспортируйте cookies YouTube в файл `cookies.txt` (из чистого браузера/аккаунта) и сохраните в секреты Fly.io:
   ```bash
   fly secrets set YTDLP_COOKIES_B64="$(base64 -w0 cookies.txt)" -a vivian-test
   ```
3. Отправьте изменения в `main` и запустите деплой:
   ```bash
   fly deploy -a vivian-test
   ```

## Локальный запуск

1. Установите Rust (`rustup`), `ffmpeg`, `deno`, `libopus` и `yt-dlp[default]`.
2. Перейдите в `rust-bot`, скопируйте `.env.example` в `.env` и укажите `DISCORD_TOKEN`.
3. Запустите:
   ```bash
   cd rust-bot
   cargo run --release
   ```

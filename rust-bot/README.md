# Vivian (`vivian.lat`) — Rust Discord Bot

Полноценный Discord-бот на **Rust** (Serenity + Poise + Songbird), работающий полностью внутри Discord без необходимости запуска веб-сайта (`ENABLE_WEB=false` по умолчанию).

## Возможности в Discord (41 команда, `/` и `!`)

- **Музыка (Songbird + `yt-dlp`)**:
  - Воспроизведение с YouTube, SoundCloud, прямых потоков, а также резолв треков Spotify и Яндекс.Музыки.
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

## Запуск чистого Discord-бота

1. Установите Rust (`rustup`), `ffmpeg` и `yt-dlp`.
2. Перейдите в `rust-bot`, скопируйте `.env.example` в `.env` и укажите `DISCORD_TOKEN` (при `ENABLE_WEB=false` веб-сервер и OAuth не требуются).
3. Запустите сборку и старт:
   ```bash
   cd rust-bot
   cargo run --release
   ```

При необходимости встроенный веб-дашборд на Axum можно включить переменной `ENABLE_WEB=true` (вместе с `DISCORD_CLIENT_ID`, `DISCORD_CLIENT_SECRET`, `SESSION_SECRET`).

FROM rust:1-slim-bookworm AS rust-builder
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential \
    cmake \
    pkg-config \
    libssl-dev \
    libopus-dev \
    && rm -rf /var/lib/apt/lists/*
COPY rust-bot/Cargo.toml rust-bot/Cargo.lock* ./
COPY rust-bot/src ./src
RUN cargo build --release

FROM denoland/deno:bin AS deno-bin

FROM debian:bookworm-slim
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    libssl3 \
    libopus0 \
    ffmpeg \
    python3 \
    python3-pip \
    && pip install --no-cache-dir --break-system-packages -U "yt-dlp[default]" \
    && rm -rf /var/lib/apt/lists/*
COPY --from=deno-bin /deno /usr/local/bin/deno
COPY --from=rust-builder /app/target/release/vivian-bot /usr/local/bin/vivian-bot
RUN mkdir -p /app/data
ENV DATA_DIR=/app/data
ENV ENABLE_WEB=false
ENV PORT=8080
ENV YTDLP_BIN=yt-dlp
ENV XDG_CACHE_HOME=/tmp/.cache
CMD ["vivian-bot"]

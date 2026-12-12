FROM node:22-slim AS web-builder
WORKDIR /app
COPY package.json bun.lock* package-lock.json* ./
RUN npm install
COPY index.html tsconfig.json vite.config.ts metadata.json ./
COPY src ./src
RUN npm run build

FROM rust:1.83-slim-bookworm AS rust-builder
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends pkg-config libssl-dev cmake make g++ && rm -rf /var/lib/apt/lists/*
COPY rust-bot/Cargo.toml rust-bot/Cargo.lock* ./
COPY rust-bot/src ./src
RUN cargo build --release

FROM debian:bookworm-slim
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates ffmpeg python3 curl && \
    curl -L https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp -o /usr/local/bin/yt-dlp && \
    chmod a+rx /usr/local/bin/yt-dlp && \
    rm -rf /var/lib/apt/lists/*
COPY --from=rust-builder /app/target/release/vivian-bot /usr/local/bin/vivian-bot
COPY --from=web-builder /app/dist /app/dist
ENV FRONTEND_DIST_DIR=/app/dist
ENV DATA_DIR=/app/data
ENV WEB_BIND_ADDR=0.0.0.0:3000
EXPOSE 3000
CMD ["vivian-bot"]

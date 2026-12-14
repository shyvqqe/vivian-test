FROM rust:1-slim-bookworm AS rust-builder
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential \
    pkg-config \
    libssl-dev \
    && rm -rf /var/lib/apt/lists/*
COPY rust-bot/Cargo.toml rust-bot/Cargo.lock* ./
COPY rust-bot/src ./src
RUN cargo build --release

FROM node:24-bookworm-slim AS nodelink-builder
WORKDIR /opt/nodelink
RUN apt-get update && apt-get install -y --no-install-recommends \
    git \
    ca-certificates \
    python3 \
    make \
    g++ \
    curl \
    unzip \
    && git clone --depth 1 --branch v3.9.0 https://github.com/PerformanC/NodeLink.git . \
    && node -e "const fs=require('fs');const p=JSON.parse(fs.readFileSync('package.json','utf8'));if(p.scripts)delete p.scripts.prepare;fs.writeFileSync('package.json',JSON.stringify(p,null,2));" \
    && npm install \
    && node --input-type=commonjs -e "require.resolve('dotenv')" \
    && if [ -f config.default.ts ] && [ ! -f config.ts ]; then cp config.default.ts config.ts; fi \
    && if [ -f config.default.js ] && [ ! -f config.js ]; then cp config.default.js config.js; fi \
    && curl -sSL https://github.com/XTLS/Xray-core/releases/latest/download/Xray-linux-64.zip -o /tmp/xray.zip \
    && unzip -o /tmp/xray.zip xray -d /usr/local/bin \
    && chmod +x /usr/local/bin/xray \
    && rm -rf /tmp/xray.zip /var/lib/apt/lists/*

FROM node:24-bookworm-slim
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    libssl3 \
    ffmpeg \
    fonts-dejavu-core \
    && rm -rf /var/lib/apt/lists/*
COPY --from=nodelink-builder /usr/local/bin/xray /usr/local/bin/xray
COPY --from=nodelink-builder /opt/nodelink /opt/nodelink
COPY --from=rust-builder /app/target/release/vivian-bot /usr/local/bin/vivian-bot
COPY rust-bot/start.mjs /app/start.mjs
RUN mkdir -p /app/data /tmp/vivian_tts
ENV DATA_DIR=/app/data
ENV ENABLE_WEB=false
ENV PORT=8080
ENV NODELINK_URL=http://127.0.0.1:2333
CMD ["/usr/local/bin/node", "/app/start.mjs"]

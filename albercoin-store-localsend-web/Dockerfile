# syntax=docker/dockerfile:1

FROM rust:1.97.1-bookworm AS backend-builder

WORKDIR /src

COPY backend/Cargo.toml backend/Cargo.lock ./
COPY backend/core ./core
COPY backend/src ./src

RUN cargo build --release --locked

FROM caddy:2-alpine AS caddy

FROM debian:bookworm-slim

RUN apt-get update \
  && apt-get install -y --no-install-recommends ca-certificates curl \
  && rm -rf /var/lib/apt/lists/*

COPY --from=caddy /usr/bin/caddy /usr/bin/caddy
COPY --from=backend-builder /src/target/release/localsend-web /usr/local/bin/localsend-web
COPY frontend /srv
COPY Caddyfile /etc/caddy/Caddyfile
COPY entrypoint.sh /entrypoint.sh

RUN chmod +x /entrypoint.sh

ENV DATA_DIR=/data \
    API_PORT=2196 \
    LOCALSEND_PORT=53317 \
    LOCALSEND_DESTINATION=/downloads/LocalSend \
    STATIC_DIR=/srv

ENTRYPOINT ["/entrypoint.sh"]
CMD ["backend"]

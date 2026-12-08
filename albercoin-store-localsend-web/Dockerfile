# syntax=docker/dockerfile:1

FROM rust:1.97.1-bookworm AS backend-builder

WORKDIR /src

COPY backend/Cargo.toml backend/Cargo.lock ./
COPY backend/core ./core
COPY backend/src ./src

RUN cargo build --release --locked

FROM debian:bookworm-slim

ARG TARGETARCH=amd64
ARG CADDY_VERSION=2.10.2

RUN apt-get update \
  && apt-get install -y --no-install-recommends ca-certificates curl gosu util-linux \
  && rm -rf /var/lib/apt/lists/*

# Static Caddy release binary, verified against the published checksums.
RUN cd /tmp \
  && TARBALL="caddy_${CADDY_VERSION}_linux_${TARGETARCH}.tar.gz" \
  && curl -fsSL "https://github.com/caddyserver/caddy/releases/download/v${CADDY_VERSION}/caddy_${CADDY_VERSION}_checksums.txt" -o checksums.txt \
  && curl -fsSL "https://github.com/caddyserver/caddy/releases/download/v${CADDY_VERSION}/${TARBALL}" -o "${TARBALL}" \
  && grep " ${TARBALL}$" checksums.txt | sha512sum -c - \
  && tar -xzf "${TARBALL}" -C /usr/bin caddy \
  && chmod +x /usr/bin/caddy \
  && rm -f checksums.txt "${TARBALL}"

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

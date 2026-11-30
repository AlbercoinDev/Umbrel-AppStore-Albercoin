FROM ghcr.io/albercoindev/simplex-chat-cli:1.0.11@sha256:5e3c019bd92654976588b0eac2f4c0c4654bb20bb817a89149359b2804e3b697 AS probe
FROM python:3.15-slim@sha256:08a4c22c92b79ec821a7ad49768480039ee5b7accac3955228e75366e30abc8e
USER root
LABEL org.opencontainers.image.version="0.1.0" org.opencontainers.image.title="SimpleX Server" io.albercoin.build="tor-check-6"
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends tor gosu libgmp10 libssl3t64 zlib1g libtinfo6 libatomic1 libgomp1 libstdc++6 ca-certificates && rm -rf /var/lib/apt/lists/*
COPY --from=simplexchat/smp-server:v7.1.0@sha256:d84f2cca92fc0ce68028cd9a9f67c3176d06e35f7c3a2a3f2911be9428f82434 /usr/local/bin/smp-server /usr/local/bin/smp-server
RUN pip install --no-cache-dir flask waitress qrcode pillow
COPY --from=probe /usr/local/bin/simplex-chat /usr/local/bin/simplex-chat
COPY --from=probe /usr/share/doc/simplex-chat /usr/share/doc/simplex-chat
COPY src /app
COPY entrypoint.sh /app/entrypoint.sh
RUN chmod 755 /app/entrypoint.sh
ENV DATA_DIR=/data PYTHONUNBUFFERED=1
EXPOSE 2193 5223
STOPSIGNAL SIGINT
ENTRYPOINT ["/app/entrypoint.sh"]

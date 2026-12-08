#!/bin/sh
set -eu

DATA_DIR="${DATA_DIR:-/data}"

case "${1:-backend}" in
  backend)
    # umbrelOS mounts the shared Downloads folder with an owner that may not be
    # uid 1000. Create our subfolder as root, hand it (and app data) to the
    # unprivileged runtime user, then drop privileges.
    mkdir -p "$DATA_DIR" "${LOCALSEND_DESTINATION:-/data/received}"
    # Prepare the shared Downloads subfolder as root too: it is offered as a
    # preset in the UI, and uid 1000 usually cannot create it under /downloads.
    if [ -d /downloads ]; then
      mkdir -p /downloads/LocalSend
      chown -R 1000:1000 /downloads/LocalSend 2>/dev/null || true
    fi
    chown -R 1000:1000 "$DATA_DIR" 2>/dev/null || true
    chown -R 1000:1000 "${LOCALSEND_DESTINATION:-/data/received}" 2>/dev/null || true
    if command -v gosu >/dev/null 2>&1; then
      exec gosu 1000:1000 /usr/local/bin/localsend-web
    fi
    if command -v setpriv >/dev/null 2>&1; then
      exec setpriv --reuid=1000 --regid=1000 --clear-groups /usr/local/bin/localsend-web
    fi
    exec /usr/local/bin/localsend-web
    ;;
  web)
    mkdir -p "$DATA_DIR/caddy"
    # The backend writes the token on first start. Wait for it so the proxy
    # and the API agree on the shared secret.
    attempt=0
    while [ ! -s "$DATA_DIR/api_token" ] && [ "$attempt" -lt 60 ]; do
      sleep 1
      attempt=$((attempt + 1))
    done
    if [ -s "$DATA_DIR/api_token" ]; then
      API_TOKEN="$(cat "$DATA_DIR/api_token")"
    else
      API_TOKEN=""
    fi
    export API_TOKEN
    export API_URL="${API_URL:-host.docker.internal:2196}"
    export XDG_DATA_HOME="$DATA_DIR/caddy"
    export HOME="$DATA_DIR"
    exec /usr/bin/caddy run --config /etc/caddy/Caddyfile --adapter caddyfile
    ;;
  *)
    exec "$@"
    ;;
esac

#!/bin/sh
set -eu

DATA_DIR="${DATA_DIR:-/data}"

case "${1:-backend}" in
  backend)
    mkdir -p "$DATA_DIR" "${LOCALSEND_DESTINATION:-/downloads/LocalSend}"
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

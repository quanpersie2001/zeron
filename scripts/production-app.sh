#!/usr/bin/env bash
# Runs this checkout's zgx against production with the installed app's data
# (~/.zeron, port 27654), the way a packaged build would, without packaging.
# Builds the engine, stops any engine already holding the production port so
# the freshly built one starts, then `cargo run`s the app. When the app exits
# (window closed or Ctrl+C) the engine it started stops too, unless KEEP_ENGINE=1.
#
#   scripts/production-app.sh            # main window
#   scripts/production-app.sh gallery    # any zgx subcommand
#   ENGINE_PROFILE=debug scripts/production-app.sh   # faster engine builds
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PORT=27654
DATA="$HOME/.zeron"
PROFILE="${ENGINE_PROFILE:-release}"

unset ZERON_APP ZERON_ORIGIN ZERON_MANAGED_ENGINE ZERON_DATA_DIR ZERON_IPC_PORT \
  ZERON_EDGE_URL ZERON_WORKOS_CLIENT_ID ZERON_CALLBACK_PORT ZERON_IPC_TOKEN ZERON_IPC_TOKEN_FILE \
  ZERON_ZGX_EDGE ZERON_ZGX_WORKOS_CLIENT ZERON_ZGX_CALLBACK_PORT ZERON_ZGX_ENGINE_HOME

if pgrep -f '/Zeron\.app/Contents/MacOS/zeron' >/dev/null; then
  echo "production-app: the installed Zeron.app is open; quit it first (it shares ~/.zeron)" >&2
  exit 1
fi

if [ "$PROFILE" = release ]; then
  (cd "$ROOT" && LUAU_CXXFLAGS=-DNDEBUG cargo build --release -p zeron --bin zeron-engine)
else
  (cd "$ROOT" && cargo build -p zeron --bin zeron-engine)
fi
ENGINE="$ROOT/target/$PROFILE/zeron-engine"

held="$(lsof -nP -tiTCP:$PORT -sTCP:LISTEN 2>/dev/null || true)"
if [ -n "$held" ]; then
  echo "production-app: stopping the engine on port $PORT (pid $held) so the new build starts"
  kill $held
  for _ in $(seq 1 20); do
    lsof -nP -tiTCP:$PORT -sTCP:LISTEN >/dev/null 2>&1 || break
    sleep 0.5
  done
  if lsof -nP -tiTCP:$PORT -sTCP:LISTEN >/dev/null 2>&1; then
    echo "production-app: port $PORT still held; stop it and retry" >&2
    exit 1
  fi
fi

stop_engine() {
  [ "${KEEP_ENGINE:-0}" = 1 ] && return
  local pid
  pid="$(lsof -nP -tiTCP:$PORT -sTCP:LISTEN 2>/dev/null || true)"
  [ -n "$pid" ] || return 0
  if [ "$(ps -o command= -p "$pid" | awk '{print $1}')" = "$ENGINE" ]; then
    echo "production-app: stopping the engine (pid $pid)"
    kill "$pid" 2>/dev/null || true
  fi
}
trap stop_engine EXIT
trap ':' INT

cd "$ROOT/apps/zgx"
ZERON_ZGX_ENV=production \
ZERON_ZGX_ENGINE_PRODUCTION=1 \
ZERON_ZGX_ENGINE_PORT="$PORT" \
ZERON_ZGX_ENGINE_DATA="$DATA" \
ZERON_ZGX_ENGINE_BIN="$ENGINE" \
  cargo run --release -- "${@:-main}"

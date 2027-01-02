#!/usr/bin/env bash
set -euo pipefail

DIR="/home/marcos/GTA6/PengVIn-0.3.4"
LOCAL="/home/marcos/GTA6/PengVIn-0.3.4/local"

export XDG_CONFIG_HOME="$LOCAL/xdg-config"
export XDG_DATA_HOME="$LOCAL/xdg-data"
export XDG_CACHE_HOME="$LOCAL/xdg-cache"
export XDG_STATE_HOME="$LOCAL/xdg-state"

if [[ -z "${WAYLAND_DISPLAY:-}" ]]; then
    rt="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
    for s in wayland-0 wayland-1; do
        if [[ -S "$rt/$s" ]]; then
            export WAYLAND_DISPLAY="$s"
            break
        fi
    done
fi

cd "$DIR"
if command -v gamemoderun >/dev/null 2>&1; then
    exec gamemoderun "$DIR/target/release/pengvin" run --config "$LOCAL/config.toml" "$@"
else
    exec "$DIR/target/release/pengvin" run --config "$LOCAL/config.toml" "$@"
fi

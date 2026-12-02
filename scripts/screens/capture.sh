#!/usr/bin/env bash
# capture.sh <binary> <outdir>   (Linux, DISPLAY set, ImageMagick `import`)
# Captures 5 scenes x 2 themes as <outdir>/<scene>-<theme>.png. Each launch runs on a
# fresh copy of scripts/screens/fixture/ and a fresh temporary WISP_DATA_DIR, so no user
# settings or data are read. A failed or empty capture stops the script naming the scene.
set -u
unset CDPATH

bin="${1:-}"; out="${2:-}"
[ -n "$bin" ] && [ -n "$out" ] || { echo "usage: capture.sh <binary> <outdir>" >&2; exit 2; }
[ -f "$bin" ] || { echo "no such binary: $bin" >&2; exit 2; }
[ -n "${DISPLAY:-}" ] || { echo "DISPLAY is not set" >&2; exit 2; }
command -v import >/dev/null 2>&1 || { echo "'import' (ImageMagick) not installed" >&2; exit 2; }
bin="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"
here="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
settle="${SETTLE_SECONDS:-6}"

work="$(mktemp -d)"
app_pid=""
# shellcheck disable=SC2329  # invoked via trap, not by name
cleanup() {
  [ -n "$app_pid" ] && kill "$app_pid" 2>/dev/null
  rm -rf "$work"
}
trap cleanup EXIT

fail() { echo "::error::screens: scene $1 ($2): $3" >&2; exit 1; }

for scene in main variables url-states menus buttons; do
  for theme in light dark; do
    label="$scene-$theme"
    data="$(mktemp -d "$work/data.XXXXXX")"
    coll="$(mktemp -d "$work/coll.XXXXXX")"
    cp -R "$here/fixture/." "$coll/"
    printf 'theme = "%s"\n' "$theme" >"$data/settings.toml"
    WISP_DATA_DIR="$data" WISP_SCENE="$scene" "$bin" "$coll" >"$work/$label.out" 2>"$work/$label.err" &
    app_pid=$!
    sleep "$settle"
    if ! kill -0 "$app_pid" 2>/dev/null; then
      tail -n 20 "$work/$label.err" >&2
      fail "$scene" "$theme" "app exited before the capture"
    fi
    if ! timeout 20 import -window root "$out/$label.png" 2>"$work/$label.import"; then
      cat "$work/$label.import" >&2
      fail "$scene" "$theme" "import failed"
    fi
    kill "$app_pid" 2>/dev/null
    wait "$app_pid" 2>/dev/null
    app_pid=""
    [ -s "$out/$label.png" ] || fail "$scene" "$theme" "empty capture"
    echo "captured $label.png"
  done
done

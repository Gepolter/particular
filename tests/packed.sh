#!/usr/bin/env bash
# Exercise the exact tarball in a fresh project. Requires a layer-shell compositor.
set -eu -o pipefail
archive=$(realpath "${1:?pass the packed .tgz}")
work=$(mktemp -d "${TMPDIR:-/tmp}/particular-test.XXXXXXXX")
pid=''
cleanup() {
  local rc=$?
  if [[ $rc != 0 && -n "${panel:-}" ]]; then eww -c "$panel" get model >&2 || true; cat "$work/widget.log" "$work"/cache/eww/*.log >&2 || true; fi
  if [[ -n "${panel:-}" ]]; then eww -c "$panel" kill || true; "$cli" stop 2>/dev/null || true; fi
  if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" || true; fi
  rm -rf "$work"
}
trap cleanup EXIT
case "$WAYLAND_DISPLAY" in /*) ;; *) export WAYLAND_DISPLAY="$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY";; esac
export XDG_RUNTIME_DIR="$work" XDG_CONFIG_HOME="$work/config"
pnpm --dir "$work" add --offline --ignore-scripts "$archive"
cli="$work/node_modules/.bin/particular"
control() { "$cli" control "$@"; }
launch() {
  WAYLAND_DEBUG="${PARTICULAR_FRAME_PROBE:+client}" "$cli" start >"$work/renderer.log" 2>&1 & pid=$!
  for _ in {1..100}; do
    if rg -q 'Presented first wallpaper frame' "$work/renderer.log" && control --get-state >/dev/null; then return; fi
    if ! kill -0 "$pid" 2>/dev/null; then break; fi
    sleep 0.1
  done
  cat "$work/renderer.log" >&2; return 1
}
stop() { "$cli" stop; wait "$pid" || { cat "$work/renderer.log" >&2; return 1; }; pid=''; }
check_speed() { node -e 'if(JSON.parse(require("fs").readFileSync(0)).global_speed !== Number(process.argv[1])) process.exit(1)' "$1"; }
launch
if [[ -n ${PARTICULAR_FRAME_PROBE:-} ]]; then
  # Count actual buffer attachments, not IPC responses or compositor refreshes.
  # Run on an unobstructed output (CI uses a private headless compositor).
  frames() { rg -c 'wl_surface[@#][0-9]+\.attach\(wl_buffer' "$work/renderer.log"; }
  "$cli" scene load chase >/dev/null
  before=$(frames); sleep 2; active=$(( $(frames) - before )); (( active > 1 ))
  control --speed 0 >/dev/null; sleep .5
  before=$(frames); sleep 2; frozen=$(( $(frames) - before )); (( frozen == 0 ))
  control --family red --size 2 >/dev/null
  for _ in {1..50}; do (( $(frames) > before )) && break; sleep .1; done
  (( $(frames) > before ))
  control --speed 0.9 >/dev/null
  before=$(frames); sleep 1; (( $(frames) - before > 1 ))
  printf 'Buffers attached in two seconds (chase): moving=%s, frozen=%s; edit and resume passed.\n' "$active" "$frozen"
fi
if timeout 5 "$cli" start >"$work/duplicate.log" 2>&1; then exit 1; fi
rg -q 'already running' "$work/duplicate.log"
control --speed 0.4 --softness 0.7 --family red --color '#ff0088' --size 1.8 --opacity 0.4 --matrix red blue -0.75 | check_speed 0.4
control --save-default >/dev/null
control --randomize --speed 1 | check_speed 1
control --reset-default | check_speed 0.4
snapshot=$(control --get-state)
"$cli" scene save evening >/dev/null
"$cli" scene load chase | check_speed 0.9
if "$cli" scene save evening || "$cli" scene save clusters || "$cli" scene load missing; then exit 1; fi
[[ $(control --undo) == "$snapshot" ]]
if control --undo; then exit 1; fi
"$cli" scene load quiet-drift | check_speed 0.12
stop
launch
if control --undo; then exit 1; fi
"$cli" scene list | node -e 'const scenes=JSON.parse(require("fs").readFileSync(0)); if (!scenes.includes("evening") || !scenes.includes("clusters")) process.exit(1)'
[[ $("$cli" scene load evening) == "$snapshot" ]]
control --get-state | node -e 'const s=JSON.parse(require("fs").readFileSync(0)); if(s.global_speed !== 0.4 || s.matrix.red_to_blue !== -0.75 || s.softness !== 0.7 || s.sizes[0] !== 1.8 || s.colors[0][0] !== 1 || s.colors[0][3] !== 0.4) process.exit(1)'
stop
"$cli" status --json | node -e 'if(JSON.parse(require("fs").readFileSync(0)).running !== false)process.exit(1)'
if env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET "$cli" start >"$work/no-display.log" 2>&1; then exit 1; fi
rg -q 'No Wayland display' "$work/no-display.log"
if command -v eww >/dev/null; then
  export XDG_CACHE_HOME="$work/cache" PARTICULAR_USE_SYSTEMD=0
  panel=$(realpath "$work/node_modules/particular-wallpaper/desktop/eww")
  "$cli" widget open --anchor 'top left' >"$work/widget.log" 2>&1 || { cat "$work/widget.log"; exit 1; }
  for _ in {1..50}; do eww -c "$panel" active-windows | rg -q 'panel' && break; sleep .1; done
  eww -c "$panel" active-windows | rg 'panel' || { cat "$work/widget.log" "$work"/cache/eww/*.log; exit 1; }
  fifo="$work/particular-panel.fifo"
  for _ in {1..50}; do eww -c "$panel" get model | rg -q '^\{"error"' && break; sleep .1; done
  "$cli" widget start
  for _ in {1..50}; do [[ $("$cli" status) == running ]] && break; sleep .1; done
  printf 'edit 1.8 --family red --size 1500\nedit 1.8 --family red --size 2500\n' >"$fifo"
  for _ in {1..50}; do control --get-state | node -e 'if(JSON.parse(require("fs").readFileSync(0)).sizes[0] !== 2.5)process.exit(1)' && break; sleep .1; done
  eww -c "$panel" update selected=3 expanded=false
  "$cli" widget toggle
  control --get-state | node -e 'const s=JSON.parse(require("fs").readFileSync(0)); if(s.sizes[0] !== 2.5 || s.sizes[3] !== 1)process.exit(1)'
  "$cli" widget open
  for _ in {1..50}; do eww -c "$panel" get model | rg -q '"running":true' && break; sleep .1; done
  control --get-state | node -e 'const s=JSON.parse(require("fs").readFileSync(0)); if(s.softness !== 0.7 || s.colors[3][3] !== 1 || s.matrix.red_to_blue !== -0.75) process.exit(1)'
  eww -c "$panel" update choosing=true expanded=true
  printf 'scene load chase\n' >"$fifo"
  for _ in {1..50}; do control --get-state | check_speed 0.9 && break; sleep .1; done
  control --get-state | check_speed 0.9
  printf 'control --undo\n' >"$fifo"
  for _ in {1..50}; do eww -c "$panel" get model | rg -q '#ff0088' && break; sleep .1; done
  eww -c "$panel" get model | node -e 'const m=JSON.parse(require("fs").readFileSync(0)); if (m.error || m.can_undo || m.swatches[0] !== "#ff0088" || !m.scenes.includes("evening")) process.exit(1)'
  "$cli" widget stop
  for _ in {1..50}; do [[ $("$cli" status) == stopped ]] && break; sleep .1; done
  [[ $("$cli" status) == stopped ]]
  eww -c "$panel" kill; unset panel
fi
printf '%s\n' 'Packed install: first frame, controls, duplicate start, preset, restart and no-display checks passed.'

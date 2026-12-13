#!/bin/bash
# Performance: the real daemon syncing a headless Sway output (pixman, so the compositor
# copy is CPU work too) to the fake bridge. Prints CPU of glint and sway, achieved fps,
# capture time and memory for a few settings. Build dist/ as in e2e.sh first.
#   RES=3840x2160 SECS=10 tests/perf.sh
export CT=glint-perf RES=${RES:-3840x2160}
. "$(dirname "$0")/lib.sh"
SECS=${SECS:-10}
bg 0 0.375:ff0000 0.8125:00ff00 1:0000ff video=0.25,0.2,0.65,0.6:40a0e0
$U mkdir -p /tmp/s && podman cp "$(dirname "$0")/container/stream.py" $CT:/tmp/s/stream.py
bridge --link
t pair --ip 127.0.0.1 >/dev/null && t refresh >/dev/null
ticks() { $U sh -c "p=\$(pgrep -u tester -x $1 | head -1); cut -d' ' -f14,15 /proc/\$p/stat" | awk '{print $1+$2}'; }
rss() { $U sh -c "grep VmRSS /proc/\$(pgrep -u tester -x $1 | head -1)/status" | awk '{print $2/1024}'; }
run() {
  local name=$1; shift
  for kv in "$@"; do t set ${kv%%=*} ${kv#*=} >/dev/null; done
  t start >/dev/null; wait_state streaming || { echo "$name: did not stream"; t stop; return; }
  sleep 2
  [ -n "${PREVIEW:-}" ] && $U sh -c "FRAMES=$((SECS * 4 + 12)) python3 /tmp/s/stream.py /run/user/1000/glint/preview.sock >/dev/null &"
  local g0 s0 g1 s1; g0=$(ticks glint); s0=$(ticks sway); sleep "$SECS"; g1=$(ticks glint); s1=$(ticks sway)
  printf "%-28s glint %5.1f%%  sway %5.1f%%  fps %5s  capture %5s ms  rss %4.1f MB\n" "$name" \
    "$(awk "BEGIN{print ($g1-$g0)/$SECS}")" "$(awk "BEGIN{print ($s1-$s0)/$SECS}")" "$(st fps)" "$(st capture_ms)" "$(rss glint)"
  t stop >/dev/null; wait_state idle
}
echo "output $RES, ${SECS}s per row"
run "30 fps, band 20%, bars on" fps=30 depth=20 black_bars=on channels=each
run "30 fps, bars off" black_bars=off
run "60 fps, bars on" fps=60 black_bars=on
run "60 fps, band 50%" depth=50
run "30 fps, single colour" fps=30 depth=20 channels=single
run "30 fps, auto region" channels=each region=auto
PREVIEW=1 run "30 fps, auto + panel preview"
PREVIEW= run "30 fps, custom box" box=0.1,0.1,0.6,0.6
g0=$(ticks glint); sleep "$SECS"; g1=$(ticks glint); printf "%-28s glint %5.1f%%\n" "idle after stop" "$(awk "BEGIN{print ($g1-$g0)/$SECS}")"
podman rm -f $CT >/dev/null

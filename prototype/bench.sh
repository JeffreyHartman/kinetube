#!/bin/bash
# Throwaway timing runner for issue #19. Usage: bench.sh <label> <outdir>
# Runs the cold folder build, the cold folder build two at once, one forked
# child per Video, and two forked children at once.
set -u
label=$1; out=$2; mkdir -p "$out"
export PATH=$HOME/.local/bin:$PATH
PY=$HOME/.local/opt/kine-helper/bin/python
HERE=$(cd "$(dirname "$0")" && pwd)
IDS="6vFeAxg0ixY dQw4w9WgXcQ"
REPS=${REPS:-3}
now() { $PY -c 'import time;print(time.time())'; }
cold() { # vid -> prints seconds
  local s e; s=$(now)
  yt-dlp --cookies-from-browser safari --no-warnings -J --no-playlist --no-check-formats \
    "https://www.youtube.com/watch?v=$1" >/dev/null 2>>"$out/$label-cold.err" || echo "FAIL $1" >&2
  e=$(now); $PY -c "print(f'{$e-$s:.2f}')"
}
for r in $(seq "$REPS"); do
  for v in $IDS; do echo "cold $v $(cold $v)" | tee -a "$out/$label-cold.txt"; done
done
for r in $(seq "$REPS"); do
  ( echo "coldpair 6vFeAxg0ixY $(cold 6vFeAxg0ixY)" >>"$out/$label-coldpair.txt" ) & pa=$!
  ( echo "coldpair dQw4w9WgXcQ $(cold dQw4w9WgXcQ)" >>"$out/$label-coldpair.txt" ) & pb=$!
  wait $pa $pb
done
cat "$out/$label-coldpair.txt"
$PY -W default "$HERE/fork_lookup.py" --rounds "$REPS" $IDS >"$out/$label-fork1.jsonl" 2>"$out/$label-fork1.err"
$PY -W default "$HERE/fork_lookup.py" --rounds "$REPS" --together $IDS >"$out/$label-fork2.jsonl" 2>"$out/$label-fork2.err"

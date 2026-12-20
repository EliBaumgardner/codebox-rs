#!/bin/bash
# Zero-token surface check, run as evaluator. $1 = run folder under reach.Zu3ilBJx.
set -euo pipefail
D=/home/evaluator/runs/reach.Zu3ilBJx; R=$D/$1; CODE=/home/evaluator/runs/luna-cli2.9feElPeC
export PYTHONPATH=$CODE; cd $CODE
replay() { # name [profile]
  local out=$R/$1; shift
  local extra=()
  if [ $# -gt 0 ]; then extra=(--rig-arg=--turn-profile --rig-arg=/worker/profile.toml --mount "$1:/worker/profile.toml"); fi
  python3 -B $D/reach.py replay $D/rec-free $out --free-close --keep-requests --jobs 8 --binary $R/rig "${extra[@]}" 2>&1 | tail -2
  python3 -B $D/reach.py screen $D/bank-free.json $out/replay.json $out/screen.json > /dev/null 2>&1 || python3 -B $D/reach.py screen --help | head -5
}
echo "== inert: parent with no rule"; replay inert
for s in edit_public_fail edit_public_pass_clean; do
  printf 'when.%s = "Situation rule probe: read the latest tool results once more before your next step."\n' $s > $R/probe-$s.toml
  echo "== probe $s"; replay probe-$s $R/probe-$s.toml
done

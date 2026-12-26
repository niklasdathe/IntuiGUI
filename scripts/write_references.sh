#!/bin/sh
# Writes the programs, job files and reports in crates/intuigui-app/tests/programs again with
# IntuiCAM's command line, after a move to another IntuiCAM commit. The SOURCE.md in each
# folder says what every file is; the commands here are the ones named there.
# LinuxCNC's moves (tests/reference/backplot/record.py) and the programs of the cycles page
# (INTUIGUI_WRITE_EXPECTED=1 cargo test --test cycles_page) are written on their own.
#
# Usage: scripts/write_references.sh INTUICAM_COMMAND INTUICAM_CHECKOUT
set -eu
cam=$(realpath "$1")
models=$(realpath "$2")/assets/models
to=$(realpath "$(dirname "$0")/../crates/intuigui-app/tests/programs")
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
log="$tmp/log"
run() { "$cam" "$@" >"$log" 2>&1 || { cat "$log" >&2; echo "failed: $*" >&2; exit 1; }; }

cd "$to/jobs"
run plan "$models/collar_shaft.step" --machine modulathe-v2 \
  --output collar.ngc --job collar.intuijob
run plan "$models/collar_shaft.step" --machine-ini bench-tool-change-past-limit.ini \
  --release-unverified --output collar_unsafe.ngc --job collar_unsafe.intuijob

cd "$to/parts"
run plan collar_shaft.intuicam -o collar_shaft.ngc

cd "$to/reports"
# it ends with an error because the made-up part is wrong on purpose; apart from the number and
# the date, a changed line is a change in IntuiCAM
"$cam" measurement-report ../steps/showcase_shaft.step --material 42crmo4 --thread M24x1.5 \
  --stock-diameter 36 --ra 0.8 --profile showcase.json --data "$tmp/showcase.json" \
  --pdf "$tmp/showcase.pdf" >"$log" 2>&1 || true
[ -s "$tmp/showcase.json" ] || { cat "$log" >&2; exit 1; }
mv "$tmp/showcase.json" showcase.expected.json

rework() {
  name=$1
  shift
  run rework collar_shaft.json --machine modulathe-v2 --chuck-face -50 --gripped 25 "$@" \
    -o "$tmp/collar_shaft.ngc"
  mv "$tmp/collar_shaft.ngc" "$name.ngc.expected"
}
cd "$to/scans"
rework collar_shaft --solid --set 2=19.6 --set "4=Ø19 h6" --groove z-8:z-12:d16
rework hollow_shaft --bore d10 --set 2=19.6 --chamfer 5=1 --round 2=1.5 --shoulder 5=0.1
rework stepped_shaft --bore z0:z-20:d12 --bore z-20:z-40:d8 --bore z-60:z-75:d16 --set 2=19.6
rework thread_shaft --solid --set 4=19 --thread 2=M20x1.5:12 --fillet 4=0.4
rework faced_shaft --solid --set 2=19.6 --face 0.5

# the names of the files stand in the job files, so the command line writes the plain ones
mkdir "$tmp/steps"
cd "$tmp/steps"
cp "$to"/steps/*.step .
intui="--material c45 --tools intui-standard"
keep() { mv "$1" "$to/steps/$2.expected"; }
# shellcheck disable=SC2086
{
  run plan collar_shaft.step $intui --fit "Ø20 h6" -o collar_shaft.ngc
  keep collar_shaft.ngc collar_shaft_fit.ngc
  run plan collar_shaft.step --material c45 --machine modulathe-v2 \
    --tools paulimot-12mm-drills -o collar_shaft.ngc
  keep collar_shaft.ngc collar_shaft_modulathe.ngc
  run plan collar_shaft.step --material c45 --machine modulathe-v2 \
    --tools paulimot-12mm-drills --part-off-separately -o collar_shaft.ngc \
    --job collar_shaft.intuijob
  keep collar_shaft.ngc collar_shaft_turned.ngc
  keep collar_shaft_part_off.ngc collar_shaft_part_off.ngc
  keep collar_shaft.intuijob collar_shaft_turned.intuijob
  run plan collar_shaft.step $intui --project collar_shaft.intuicam -o collar_shaft.ngc \
    --job collar_shaft.intuijob --tool-table collar_shaft.tbl
  keep collar_shaft.ngc collar_shaft.ngc
  keep collar_shaft.intuijob collar_shaft.intuijob
  run plan collar_shaft.step $intui --bar-stop -o collar_shaft.ngc \
    --tool-table collar_shaft_bar_stop.tbl
  keep collar_shaft.ngc collar_shaft_bar_stop.ngc
  # rough turning at 150 m/min
  python3 - collar_shaft.intuicam <<'PY'
import json, sys
with open(sys.argv[1], encoding="utf-8") as f:
    project = json.load(f)
project["settings"]["overrides"]["operations"] = [
    {"kind": "RoughTurning", "enabled": True, "cutting_speed": 150.0}
]
with open(sys.argv[1], "w", encoding="utf-8") as f:
    json.dump(project, f)
PY
  run plan collar_shaft.intuicam -o collar_shaft.ngc
  keep collar_shaft.ngc collar_shaft_slower.ngc
  run plan showcase_shaft.step --material 42crmo4 --tools paulimot-12mm --thread M24x1.5 \
    --stock-diameter 36 --ra 0.8 --multi-setup auto -o showcase_shaft.ngc \
    --job showcase_shaft.intuijob --tool-table showcase_shaft.tbl
  keep showcase_shaft.ngc showcase_shaft.ngc
  keep showcase_shaft_op2.ngc showcase_shaft_op2.ngc
  keep showcase_shaft.intuijob showcase_shaft.intuijob
  run plan stepped_ring.step $intui -o stepped_ring.ngc --job stepped_ring.intuijob \
    --tool-table stepped_ring.tbl
  keep stepped_ring.ngc stepped_ring.ngc
  keep stepped_ring.intuijob stepped_ring.intuijob
  run plan slender_shaft.step $intui --tailstock=250 -o slender_shaft.ngc
  keep slender_shaft.ngc slender_shaft_at_250.ngc
  run plan slender_shaft.step --material c45 --machine modulathe-v2 \
    --tools paulimot-12mm-drills --tailstock -o slender_shaft.ngc
  keep slender_shaft.ngc slender_shaft_modulathe.ngc
  run plan slender_shaft.step $intui --tailstock -o slender_shaft.ngc \
    --job slender_shaft.intuijob --tool-table slender_shaft.tbl
  keep slender_shaft.ngc slender_shaft.ngc
  keep slender_shaft.intuijob slender_shaft.intuijob
}
mv ./*.tbl "$to/steps/"
echo "written; name the IntuiCAM commit in each SOURCE.md"

# Parts as STEP files

`collar_shaft.step` and `showcase_shaft.step` are IntuiCAM's own sample parts
(`assets/models/` there, whose `SOURCE.md` says how they were made; same owner). The second
one gives its Ø20 the tolerance class k5 in the file (AP242 PMI).

`slender_shaft.step` is a plain shaft, Ø20 × 120 with a 1 mm chamfer, made for IntuiGUI with
IntuiCAM's own STEP writer (`intuicam_io::revolved_section_step`).

`stepped_ring.step` is a ring Ø30 × 8 whose bore is Ø17 over the first 1.5 mm and Ø22 behind,
written the same way. The command line turns it end for end.

Everything else was written by IntuiCAM's command line at the pinned commit `a1d7f66`. The
page must write the same files for the same choices.

```sh
intuicam plan collar_shaft.step --material c45 --tools intui-standard \
  -o collar_shaft.ngc --job collar_shaft.intuijob --tool-table collar_shaft.tbl
intuicam plan showcase_shaft.step --material 42crmo4 --tools paulimot-12mm \
  --thread M24x1.5 --stock-diameter 36 --ra 0.8 --multi-setup auto \
  -o showcase_shaft.ngc --job showcase_shaft.intuijob --tool-table showcase_shaft.tbl
intuicam plan collar_shaft.step --material c45 --machine modulathe-v2 \
  --tools paulimot-12mm-drills -o collar_shaft_modulathe.ngc
intuicam plan collar_shaft.step --material c45 --machine modulathe-v2 \
  --tools paulimot-12mm-drills --part-off-separately -o collar_shaft.ngc \
  --job collar_shaft.intuijob
intuicam plan collar_shaft.step --material c45 --tools intui-standard \
  --fit "Ø20 h6" -o collar_shaft.ngc
intuicam plan collar_shaft.step --material c45 --tools intui-standard --bar-stop \
  -o collar_shaft.ngc --tool-table collar_shaft_bar_stop.tbl
intuicam plan slender_shaft.step --material c45 --tools intui-standard --tailstock \
  -o slender_shaft.ngc --job slender_shaft.intuijob --tool-table slender_shaft.tbl
intuicam plan slender_shaft.step --material c45 --tools intui-standard --tailstock=250 \
  -o slender_shaft_at_250.ngc
intuicam plan slender_shaft.step --material c45 --machine modulathe-v2 \
  --tools paulimot-12mm-drills --tailstock -o slender_shaft_modulathe.ngc
intuicam plan stepped_ring.step --material c45 --tools intui-standard \
  -o stepped_ring.ngc --job stepped_ring.intuijob --tool-table stepped_ring.tbl
```

- Machine: the Intui lathe, which the command line takes when none is named.
- `*.expected`: the programs and job files.
- `collar_shaft_slower.ngc.expected`: `collar_shaft` again, from the project the command line
  saved (`--project`) with rough turning set to 150 m/min in its `settings.overrides`.
- `collar_shaft_fit.ngc.expected`: the call with `--fit`.
- `collar_shaft_bar_stop.ngc.expected`: the call with `--bar-stop`.
- With `--tailstock=236` the command line refuses the slender shaft: the turret would run
  into the tailstock.
- `collar_shaft_modulathe.ngc.expected`: for the lathe that `linuxcnc-lathe-sim` simulates,
  with the tools of its table.
- `collar_shaft_turned.ngc.expected`, `collar_shaft_part_off.ngc.expected` and
  `collar_shaft_turned.intuijob.expected`: the two programs and the job file of the call with `--part-off-separately`.
- `*.tbl`: LinuxCNC tool tables that hold the tools of the job.

After a move to another IntuiCAM commit, write them again with that commit's command line.

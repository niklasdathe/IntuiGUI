# Test scans

- `collar_shaft.json` is IntuiCAM's `tests/reference/scan/collar_shaft_profile.json`: a
  **simulated** IntuiSCAN profile, made by IntuiSCAN's end-to-end simulation of a shaft
  whose true diameters are Ø20.012, Ø16.970, Ø19.993 and Ø30.000
  (`tests/reference/scan/scan_collar_shaft.py` there). Not a measurement.
- `collar_shaft.ngc.expected`, `hollow_shaft.ngc.expected`,
  `thread_shaft.ngc.expected`, `faced_shaft.ngc.expected` and `stepped_shaft.ngc.expected` are the programs IntuiCAM's own CLI posts for the same changes
  the tests make on the screen, at IntuiCAM commit `fee140d`:

  ```sh
  intuicam rework collar_shaft.json --machine modulathe-v2 --chuck-face -50 --gripped 25 \
    --solid --set 2=19.6 --set "4=Ø19 h6" --groove z-8:z-12:d16 -o collar_shaft.ngc
  intuicam rework collar_shaft.json --machine modulathe-v2 --chuck-face -50 --gripped 25 \
    --bore d10 --set 2=19.6 --chamfer 5=1 --round 2=1.5 --shoulder 5=0.1 -o collar_shaft.ngc
  intuicam rework collar_shaft.json --machine modulathe-v2 --chuck-face -50 --gripped 25 \
    --solid --set 4=19 --thread 2=M20x1.5:12 --fillet 4=0.4 -o collar_shaft.ngc
  intuicam rework collar_shaft.json --machine modulathe-v2 --chuck-face -50 --gripped 25 \
    --solid --set 2=19.6 --face 0.5 -o collar_shaft.ngc
  intuicam rework collar_shaft.json --machine modulathe-v2 --chuck-face -50 --gripped 25 \
    --bore z0:z-20:d12 --bore z-20:z-40:d8 --bore z-60:z-75:d16 --set 2=19.6 \
    -o collar_shaft.ngc
  ```

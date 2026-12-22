# Test scans

- `collar_shaft.json` is IntuiCAM's `tests/reference/scan/collar_shaft_profile.json`: a
  **simulated** IntuiSCAN profile, made by IntuiSCAN's end-to-end simulation of a shaft
  whose true diameters are Ø20.012, Ø16.970, Ø19.993 and Ø30.000
  (`tests/reference/scan/scan_collar_shaft.py` there). Not a measurement.
- `collar_shaft.ngc.expected` is the program IntuiCAM's own CLI posts for the same changes
  the test makes on the screen, at IntuiCAM commit `94d92b3`:

  ```sh
  intuicam rework collar_shaft.json --chuck-face -50 --gripped 25 \
    --set 2=19.6 --set "4=Ø19 h6" --groove z-8:z-12:d16 -o collar_shaft.ngc
  ```

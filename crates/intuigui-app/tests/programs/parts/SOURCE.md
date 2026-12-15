# Test parts

- `collar_shaft.intuicam` and `collar_shaft.ngc` were made by IntuiCAM's own CLI at
  IntuiCAM commit `b2cc025`, from IntuiCAM's
  `assets/models/collar_shaft.step`:

  ```sh
  intuicam plan assets/models/collar_shaft.step --machine modulathe-v2 --dialect linuxcnc \
    --project collar_shaft.intuicam -o collar_shaft.ngc
  ```

  At the `c54b4fb` pin, `intuicam_cam::tool_changer_findings` only reports a
  capacity shortfall for automatic changers. The fixture removes the two lines
  of that comment for the manual toolpost. All executable blocks, tool-change
  stops and other findings are unchanged. The test still compares every byte.

  Keep the original `collar_shaft.ngc` intact for the recorded LinuxCNC backplot,
  whose canonical moves refer to the original line numbers. Project posting uses
  `collar_shaft.ngc.expected` for the current pin.

# Test parts

- `collar_shaft.intuicam` and `collar_shaft.ngc` were made by IntuiCAM's own CLI at
  IntuiCAM commit `b2cc025`, from IntuiCAM's
  `assets/models/collar_shaft.step`:

  ```sh
  intuicam plan assets/models/collar_shaft.step --machine modulathe-v2 --dialect linuxcnc \
    --project collar_shaft.intuicam -o collar_shaft.ngc
  ```

  `collar_shaft.ngc.expected` is what the CLI posts from `collar_shaft.intuicam` at the
  current pin, IntuiCAM commit `8a56b4e`
  (`intuicam plan collar_shaft.intuicam -o collar_shaft.ngc`). Against the recorded one,
  the parting blade goes deeper, because its reach counts from the turned bar
  (IntuiCAM #394), and the manual toolpost no longer gets a tool-changer comment.

  Keep the original `collar_shaft.ngc` intact for the recorded LinuxCNC backplot,
  whose canonical moves refer to the original line numbers. Project posting uses
  `collar_shaft.ngc.expected` for the current pin.

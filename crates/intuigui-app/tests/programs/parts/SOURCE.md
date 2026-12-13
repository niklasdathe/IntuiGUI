# Test parts

- `collar_shaft.intuicam` and `collar_shaft.ngc` were made by IntuiCAM's own CLI at
  IntuiCAM commit `b2cc025` (the commit IntuiGUI pins), from IntuiCAM's
  `assets/models/collar_shaft.step`:

  ```sh
  intuicam plan assets/models/collar_shaft.step --machine modulathe-v2 --dialect linuxcnc \
    --project collar_shaft.intuicam -o collar_shaft.ngc
  ```

  The project holds the part's mesh and the settings. The `.ngc` is the program IntuiCAM
  posted from it. It is the reference that the program IntuiGUI posts from the same project
  must equal byte for byte (`tests/project_page.rs`).

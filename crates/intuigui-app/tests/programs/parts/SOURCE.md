# Test parts

- `collar_shaft.intuicam` was made by IntuiCAM's own CLI at IntuiCAM commit `90e7e1c`, from
  IntuiCAM's `assets/models/collar_shaft.step`:

  ```sh
  intuicam plan assets/models/collar_shaft.step --machine modulathe-v2 --dialect linuxcnc \
    --project collar_shaft.intuicam -o collar_shaft.ngc
  ```

- `collar_shaft.ngc` is what the CLI posts from that project at the current pin, IntuiCAM
  commit `c9261e6`: `intuicam plan collar_shaft.intuicam -o collar_shaft.ngc`.

After a move to another IntuiCAM commit, post `collar_shaft.ngc` again and record its
LinuxCNC moves again (`tests/reference/backplot/record.py`).

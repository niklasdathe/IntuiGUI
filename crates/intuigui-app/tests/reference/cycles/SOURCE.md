# Reference data of the cycles page

`g71_g70_shoulder`, `g76_m10`, `g76_m10_left`, `g83_peck`: LinuxCNC's own cycles on the
inputs of the tests in `src/cycles/make/tests.rs`.

- **Source:** the `.ngc` programs were written for IntuiGUI (proprietary, see `LICENSE`).
  The sizes of `g76_m10` and `g76_m10_left` are those of ISO 965-1 and DIN 13-1 for M10-6g,
  each in the middle of its zone. Their first depth of cut (`J`) and infeed angle (`Q`) are IntuiCAM's choice for this thread, the same in both
  programs. `g76_m10_left` starts and ends where the page puts it; what is compared is that
  LinuxCNC takes such a cycle, and how it lays its passes. The `.canon` files are the output
  of LinuxCNC's standalone interpreter `rs274 -g`, LinuxCNC commit
  `f6d2c4efbe7be7a5d8fd3aef4f9cd42fc2ee022f` (the one CI builds), with the two columns of
  sequence numbers removed.
- **Licence:** LinuxCNC is GPL-2.0. These files are its output for our input, not its code.
- **Notes:** `G94` for G71, which cuts nothing under `G95` in this version. `G17` for G83,
  because LinuxCNC drills along the axis square to the plane chosen. Only the geometry is
  compared.
- **Regenerate:** `rs274 -g NAME.ngc | awk '{$1="";$2=""; sub(/^  /,""); print}' > NAME.canon`

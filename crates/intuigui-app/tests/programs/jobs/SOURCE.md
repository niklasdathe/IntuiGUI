# Job hand-off fixtures

Written by IntuiCAM's CLI at the pinned commit `6212a90`, the oracle for the
gate (IntuiCAM `docs/job-handoff.md`). Not edited by hand: the SHA-256 in each
`.intuijob` is that of the `.ngc` beside it.

- `collar.ngc`, `collar.intuijob`: the collar shaft sample on ModuLathe v2, no critical
  finding:
  `intuicam plan assets/models/collar_shaft.step --machine modulathe-v2 --output collar.ngc --job collar.intuijob`
- `collar_unsafe.ngc`, `collar_unsafe.intuijob`: the same part on a bench machine whose
  tool-change position lies past its Z soft limit (`bench-tool-change-past-limit.ini`).
  IntuiCAM's release gate refuses it; released on purpose it carries one critical
  finding:
  `intuicam plan assets/models/collar_shaft.step --machine-ini bench-tool-change-past-limit.ini --release-unverified --output collar_unsafe.ngc --job collar_unsafe.intuijob`

Regenerate with the commands above (paths relative to an IntuiCAM checkout, outputs in
this folder) after a move to another IntuiCAM commit.

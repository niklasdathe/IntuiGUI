#!/usr/bin/env python3
"""Record LinuxCNC's canonical moves (rs274) for the programs the backplot test reads.

Original code (proprietary, see LICENSE). Calls linuxcnc-lathe-sim's
`runner/trace_check.py run_rs274`, which runs LinuxCNC's standalone interpreter on the
program with its file lines as N words, so each canonical call names its program line.

Usage: record.py LINUXCNC_DIR LINUXCNC_LATHE_SIM_DIR
"""

import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
APP = os.path.normpath(os.path.join(HERE, "..", "..", ".."))

PROGRAMS = [
    ("turn", "intuigui-controller/tests/reference/conformance/turn.ngc"),
    ("collar_shaft", "intuigui-app/tests/programs/parts/collar_shaft.ngc"),
]


def main() -> int:
    lcnc, sim = sys.argv[1], sys.argv[2]
    sys.path.insert(0, os.path.join(sim, "runner"))
    from trace_check import run_rs274  # noqa: PLC0415

    ini = os.path.join(sim, "configs/modulathe_v2/modulathe_v2_headless.ini")
    tbl = os.path.join(sim, "configs/modulathe_v2/tool.tbl")
    for name, rel in PROGRAMS:
        canon = run_rs274(lcnc, ini, tbl, os.path.join(APP, "..", rel))
        with open(os.path.join(HERE, f"{name}.canon"), "w", encoding="utf-8") as fh:
            fh.write(canon)
        print(name, len(canon.splitlines()), "canonical calls")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

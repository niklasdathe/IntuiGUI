#!/usr/bin/env python3
"""Hold a tool trace the program page recorded against LinuxCNC's canonical path.

Original code (proprietary, see LICENSE). A thin wrapper around linuxcnc-lathe-sim's
`runner/trace_check.py`: `run_rs274` gives LinuxCNC's canonical moves for the program
(rs274, same ini and tool table as the live run), `compare` the distance of each trace
sample to that path. Prints compare's result as JSON.

Usage: page_trace_check.py LINUXCNC_DIR SIM_DIR PROGRAM.ngc TRACE.csv
"""

import json
import os
import sys


def main() -> int:
    lcnc, sim, ngc, trace = sys.argv[1:5]
    sys.path.insert(0, os.path.join(sim, "runner"))
    from run_trace import read_trace  # noqa: PLC0415
    from trace_check import compare, parse_canon, run_rs274  # noqa: PLC0415

    ini = os.path.join(sim, "configs/modulathe_v2/modulathe_v2_headless.ini")
    tbl = os.path.join(sim, "configs/modulathe_v2/tool.tbl")
    path = parse_canon(run_rs274(lcnc, ini, tbl, ngc))
    res = compare(path, read_trace(trace))
    res.pop("corner_misses", None)
    print(json.dumps(res))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

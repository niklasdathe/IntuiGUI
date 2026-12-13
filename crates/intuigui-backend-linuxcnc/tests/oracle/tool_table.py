"""Test oracle: LinuxCNC's tool table from its own Python interface, as JSON.

Uses only the documented `linuxcnc.stat.tool_table` fields (LinuxCNC manual, "Python
Interface": id, xoffset, zoffset, diameter, orientation). Entries with id <= 0 are empty
slots or the spindle's copy, not tools. Runs in CI next to the simulator; never shipped.
"""
import json

import linuxcnc

s = linuxcnc.stat()
s.poll()
seen = set()
out = []
for t in s.tool_table:
    if t.id <= 0 or t.id in seen:
        continue
    seen.add(t.id)
    out.append({
        "number": t.id,
        "x_offset": t.xoffset,
        "z_offset": t.zoffset,
        "nose_radius": t.diameter / 2.0,
        "orientation": t.orientation,
    })
print(json.dumps(out))

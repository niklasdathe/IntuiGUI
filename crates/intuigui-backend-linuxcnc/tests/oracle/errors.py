"""Print what LinuxCNC's error channel holds, as JSON [[kind, text], ...].

LinuxCNC manual, "Python Interface", `linuxcnc.error_channel()` and `poll()`.
"""

import json
import time

import linuxcnc

ERRORS = (linuxcnc.NML_ERROR, linuxcnc.OPERATOR_ERROR)
channel = linuxcnc.error_channel()
out = []
end = time.time() + 1.0
while time.time() < end:
    entry = channel.poll()
    if entry:
        kind, text = entry
        out.append(["error" if kind in ERRORS else "message", text.strip()])
    else:
        time.sleep(0.01)
print(json.dumps(out))

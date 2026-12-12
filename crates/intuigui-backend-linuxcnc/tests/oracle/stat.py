"""Test oracle: one status snapshot from LinuxCNC's own Python interface, in IntuiGUI's
controller-neutral words, as JSON on standard output.

Uses only the documented `linuxcnc.stat` attributes and constants (LinuxCNC manual,
"Python Interface"). Runs in CI next to the simulator; never shipped with IntuiGUI.
"""
import json
import sys

import linuxcnc

AXES = "XYZABCUVW"

s = linuxcnc.stat()
s.poll()

if s.task_state == linuxcnc.STATE_ESTOP:
    state = "EmergencyStop"
elif s.task_state == linuxcnc.STATE_ON:
    state = "On"
else:
    state = "Off"
mode = {
    linuxcnc.MODE_MANUAL: "Manual",
    linuxcnc.MODE_AUTO: "Automatic",
    linuxcnc.MODE_MDI: "ManualDataInput",
}[s.task_mode]
if s.interp_state == linuxcnc.INTERP_IDLE:
    program_state = "Idle"
elif s.interp_state == linuxcnc.INTERP_PAUSED or s.paused:
    program_state = "Paused"
else:
    program_state = "Running"

coords = sys.argv[1] if len(sys.argv) > 1 else "XZ"
idx = [AXES.index(c) for c in coords]
work = [s.actual_position[i] - s.g5x_offset[i] - s.g92_offset[i] - s.tool_offset[i] for i in range(9)]
spindle = s.spindle[0]
print(json.dumps({
    "state": state,
    "mode": mode,
    "program_state": program_state,
    "homed": [bool(s.homed[j]) for j in range(len(coords))],
    "machine_position": [s.actual_position[i] for i in idx],
    "work_position": [work[i] for i in idx],
    "work_offset": [s.g5x_offset[i] for i in idx],
    "feed_override_percent": s.feedrate * 100.0,
    "spindle_override_percent": spindle["override"] * 100.0,
    "spindle_direction": {0: "Stopped", 1: "Clockwise", -1: "CounterClockwise"}[spindle["direction"]],
    "flood": bool(s.flood),
    "mist": bool(s.mist),
    "tool": s.tool_in_spindle,
    "program": s.file or None,
    "program_line": s.motion_line,
}))

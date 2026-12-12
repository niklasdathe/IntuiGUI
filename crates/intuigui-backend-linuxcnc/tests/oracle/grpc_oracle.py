"""Test oracle: LinuxCNC through linuxcnc-grpc (MIT, a second, independent client of
LinuxCNC), in IntuiGUI's controller-neutral words, as JSON on standard output.

  grpc_oracle.py status ADDR AXES      one status snapshot, same keys as stat.py
  grpc_oracle.py scenario ADDR PROGRAM the conformance session sent through gRPC; prints the
                                checkpoints in intuigui_controller::conformance's format

Uses only the service and messages published in linuxcnc-grpc's `linuxcnc.proto`
(package `linuxcnc_pb`). Runs in CI next to the simulator; never shipped with IntuiGUI.
"""
import json
import sys
import time

import grpc
from linuxcnc_pb import linuxcnc_pb2 as pb
from linuxcnc_pb import linuxcnc_pb2_grpc as pbg

AXES = "xyzabcuvw"


def neutral(st, coords):
    t = st.task
    if t.task_state == pb.STATE_ESTOP:
        state = "EmergencyStop"
    elif t.task_state == pb.STATE_ON:
        state = "On"
    else:
        state = "Off"
    mode = {pb.MODE_MANUAL: "Manual", pb.MODE_AUTO: "Automatic", pb.MODE_MDI: "ManualDataInput"}[t.task_mode]
    if t.interp_state == pb.INTERP_IDLE:
        program_state = "Idle"
    elif t.interp_state == pb.INTERP_PAUSED or st.trajectory.paused:
        program_state = "Paused"
    else:
        program_state = "Running"
    p = st.position
    def axes(pos):
        return [getattr(pos, c.lower()) for c in coords]
    machine = axes(p.actual_position)
    work = [
        getattr(p.actual_position, c) - getattr(p.g5x_offset, c) - getattr(p.g92_offset, c) - getattr(p.tool_offset, c)
        for c in (c.lower() for c in coords)
    ]
    homed = [j.homed for j in sorted(st.joints, key=lambda j: j.joint_number)][: len(coords)]
    sp = sorted(st.spindles, key=lambda s: s.spindle_number)[0]
    return {
        "state": state,
        "mode": mode,
        "program_state": program_state,
        "homed": homed,
        "machine_position": machine,
        "work_position": work,
        "work_offset": axes(p.g5x_offset),
        "feed_override_percent": st.trajectory.feedrate * 100.0,
        "spindle_override_percent": sp.override * 100.0,
        "spindle_direction": {0: "Stopped", 1: "Clockwise", -1: "CounterClockwise"}[sp.direction],
        "flood": st.io.flood == pb.COOLANT_ON,
        "mist": st.io.mist == pb.COOLANT_ON,
        "tool": st.tool.tool_in_spindle,
        "program": t.file or None,
        "program_line": t.motion_line,
    }


class Session:
    def __init__(self, addr):
        self.stub = pbg.LinuxCNCServiceStub(grpc.insecure_channel(addr))
        self.serial = 1
        self.errors_seen = set()

    def status(self):
        return self.stub.GetStatus(pb.GetStatusRequest(), timeout=5)

    def send(self, **kw):
        self.serial += 1
        r = self.stub.SendCommand(pb.LinuxCNCCommand(serial=self.serial, **kw), timeout=5)
        self.stub.WaitComplete(pb.WaitCompleteRequest(serial=r.serial, timeout=5.0), timeout=10)
        return r

    def wait(self, what, pred, timeout=60):
        t0 = time.time()
        while True:
            st = self.status()
            if pred(st):
                return st
            if time.time() - t0 > timeout:
                raise SystemExit(f"timed out: {what}")
            time.sleep(0.05)

    def new_errors(self, st):
        new = [e for e in st.errors if e.type in (pb.ErrorMessage.NML_ERROR, pb.ErrorMessage.OPERATOR_ERROR) and e.sequence not in self.errors_seen]
        self.errors_seen.update(e.sequence for e in st.errors)
        return bool(new)


def checkpoint(step, n, errors, keep_position=True):
    return {
        "step": step,
        "state": n["state"],
        "mode": n["mode"],
        "program_state": n["program_state"],
        "all_homed": all(n["homed"]),
        "machine_position": [[c, round(v * 1000.0) / 1000.0] for c, v in zip("XZ", n["machine_position"])]
        if keep_position
        else [],
        "error_reported": errors,
    }


def scenario(addr, program):
    s = Session(addr)
    out = []
    st = s.status()
    s.new_errors(st)
    out.append(checkpoint("start", neutral(st, "XZ"), False))

    s.send(state=pb.StateCommand(state=pb.STATE_ESTOP_RESET))
    s.send(state=pb.StateCommand(state=pb.STATE_ON))
    st = s.wait("on", lambda st: st.task.task_state == pb.STATE_ON)
    out.append(checkpoint("power on", neutral(st, "XZ"), False))

    s.send(mode=pb.ModeCommand(mode=pb.MODE_MANUAL))
    s.send(home=pb.HomeCommand(joint=-1))
    st = s.wait("homed", lambda st: all(j.homed for j in st.joints))
    out.append(checkpoint("homed", neutral(st, "XZ"), False))

    s.send(mode=pb.ModeCommand(mode=pb.MODE_MDI))
    s.send(mdi=pb.MdiCommand(command="G0 X10 Z-5"))
    st = s.wait(
        "mdi move",
        lambda st: st.task.interp_state == pb.INTERP_IDLE and abs(st.position.actual_position.z + 5.0) < 1e-3,
    )
    out.append(checkpoint("mdi move", neutral(st, "XZ"), s.new_errors(st)))

    s.send(mdi=pb.MdiCommand(command="G0 X9999"))
    time.sleep(0.3)
    st = s.wait("refused move", lambda st: st.task.interp_state == pb.INTERP_IDLE)
    time.sleep(0.3)
    st = s.status()
    out.append(checkpoint("refused move", neutral(st, "XZ"), s.new_errors(st)))

    s.send(mode=pb.ModeCommand(mode=pb.MODE_AUTO))
    s.send(program=pb.ProgramCommand(open=program))
    s.send(program=pb.ProgramCommand(run_from_line=0))
    s.wait("running", lambda st: st.task.interp_state not in (pb.INTERP_IDLE, pb.INTERP_PAUSED))
    s.send(program=pb.ProgramCommand(pause=True))
    st = s.wait("paused", lambda st: st.task.interp_state == pb.INTERP_PAUSED or st.trajectory.paused)
    out.append(checkpoint("paused", neutral(st, "XZ"), False, keep_position=False))

    s.send(program=pb.ProgramCommand(abort=True))
    st = s.wait("aborted", lambda st: st.task.interp_state == pb.INTERP_IDLE)
    out.append(checkpoint("aborted", neutral(st, "XZ"), False, keep_position=False))
    print(json.dumps(out))


if __name__ == "__main__":
    cmd, addr = sys.argv[1], sys.argv[2]
    if cmd == "status":
        print(json.dumps(neutral(Session(addr).status(), sys.argv[3] if len(sys.argv) > 3 else "XZ")))
    elif cmd == "scenario":
        scenario(addr, sys.argv[3])
    else:
        raise SystemExit(f"unknown command {cmd}")

import socket, subprocess, sys, time, re, os, signal
ini, launch = sys.argv[1], sys.argv[2:]
text = open(ini).read()
def run(display, lines):
    open(ini, "w").write(f"[DISPLAY]\nDISPLAY = {display}\n" + text)
    p = subprocess.Popen(launch + [ini], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
    s = None
    t0 = time.time()
    for _ in range(80):
        try: s = socket.create_connection(("127.0.0.1", 5007)); break
        except OSError: time.sleep(.25)
    print("####", display, flush=True)
    for l in (lines if s else []):
        try:
            if l is None: s.close(); s = socket.create_connection(("127.0.0.1", 5007)); continue
            s.sendall((l + "\r\n").encode()); s.settimeout(1.2 if l.startswith("hello") else .35); got = b""
            try:
                while True:
                    d = s.recv(4096)
                    if not d: got += b"<closed>"; break
                    got += d
            except socket.timeout: pass
            print(f"{l!r} -> {got!r}", flush=True)
        except OSError as e: print(l, e); s = socket.create_connection(("127.0.0.1", 5007))
    subprocess.run(["pkill", "-x", "linuxcncrsh"])
    try: p.wait(12)
    except subprocess.TimeoutExpired:
        print("(did not end by itself)")
        os.killpg(p.pid, signal.SIGKILL)
    for n in ("linuxcncsvr", "milltask", "io", "halui", "rtapi_app", "linuxcncrsh"): subprocess.run(["pkill", "-9", "-x", n])
    subprocess.run("halrun -U; rm -f /tmp/linuxcnc.lock", shell=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(1)
if os.environ.get("PW", "1") == "1":
    for n in (4, 8, 12, 15, 16, 20):
        w, e = "W" * n, "E" * n
        run(f"linuxcncrsh --connectpw {w} --enablepw {e}", [f"hello {w} x 1.1", f"set enable {e}", None, "hello EMC x 1.1", "set enable EMCTOO"])
    run("linuxcncrsh -w Turn1 -e Turn2", ["hello Turn1 x 1.1", "set enable Turn2"])
    run("linuxcncrsh --connectpw=Turn1 --enablepw=Turn2", ["hello Turn1 x 1.1", "set enable Turn2"])
run("linuxcncrsh", """hello EMC x 1.1
set echo off
set verbose on
set enable EMCTOO
set wait_mode received
get estop
get machine
get mode
get inifile
get ini TOOL_TABLE EMCIO
get ini COORDINATES TRAJ
get error
get operator_display
get operator_text
set estop off
set machine on
get estop
get machine
set home 0
set home 1
get joint_homed
set mode mdi
set mdi g0 x10
get abs_cmd_pos
get abs_act_pos
get rel_act_pos
get rel_cmd_pos
get pos_offset
get tool
get tool_offset
get program
get program_line
get program_status
get program_codes
get feed_override
get rapid_override
get spindle_override
get spindle
get flood
get mist
get joint_limit
get optional_stop
get linear_units
set mode manual
set spindle forward 500
get spindle
set flood on
set mdi (MSG,hello)
get operator_display
set resume
set run
get nonsense""".splitlines())

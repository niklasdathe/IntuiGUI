# LinuxCNC interfaces as observed (clean-room record)

How LinuxCNC's documented interfaces actually behave, recorded by running them, as the
roadmap's clean-room rules ask: the LinuxCNC backend is written from the documentation
and from this record, not from LinuxCNC's source. LinuxCNC 2.10 `uspace` built at commit
`f6d2c4e` (the commit the sim pins), `linuxcnc-lathe-sim` `modulathe_v2_headless.ini`
staged with `DISPLAY = linuxcncrsh`, observed 2026-12-12 over a local socket and a pipe.

## `linuxcncrsh` (port 5007, `linuxcncrsh(1)`)

- `hello EMC <client> 1.1` → `HELLO ACK EMCNETSVR 1.1`.
- **Echo is on by default**: every request line is sent back before its reply. `set echo
  off` stops it; the echo of that request itself still arrives. The backend switches echo
  off first and discards that one line.
- A `get` reply is one line: the subcommand in upper case, then values separated by
  spaces. Examples: `ESTOP ON`, `MACHINE OFF`, `MODE MANUAL`, `PROGRAM_STATUS IDLE`,
  `JOINT_HOMED NO NO` (one word per joint), `ABS_ACT_POS 10.000000 0.000000 -5.000000 …`
  (nine values, axis order `X Y Z A B C U V W`), `FEED_OVERRIDE 100.000000`,
  `SPINDLE_OVERRIDE 0 100` (spindle, percent), `SPINDLE 0 OFF`, `TOOL 0`,
  `TOOL_OFFSET 0.000000`, `PROGRAM NONE` or the path, `PROGRAM_LINE 43`,
  `PROGRAM_CODES G80 G18 G40 G21 G90 G94 G54 G49 G99 G64 G97 G91.1 G8 F0 S0`,
  `PROGRAM_UNITS MM`, `JOINT_LIMIT OK OK`, `ERROR OK` (no error pending),
  `OPERATOR_DISPLAY OK`, `OPERATOR_TEXT OK`, `FLOOD OFF`.
- With `set verbose on`, a successful `set` replies `SET <SUBCOMMAND> ACK`.
- A failure is two lines: `error: <reason>` then `<GET|SET> [<SUBCOMMAND>] NAK`, e.g.
  `error: Subcommand not found: GET bogus` / `GET NAK`, and
  `error: Connection must be enabled for SET MACHINE` / `SET MACHINE NAK`.
- `set` commands need `set enable EMCTOO` (default enable password) first.
- With `set wait_mode done`, `set run` blocks until the program ends (32.9 s for
  `01_facing_and_od_turn.ngc`), and `set pause` is refused: `error: Sending 'SET PAUSE'
  while not in 'WAIT_MODE RECEIVED' will stall forever`. The backend therefore uses
  `wait_mode received` and follows completion through status.
- Times on this container (one request, round trip): `get` 0.01–0.2 ms; `set estop off`
  33 ms, `set mode` 29–31 ms, `set joint_home -1` 104 ms in `wait_mode done`.

## `halcmd` (`halcmd(1)`, `-s -k -f` reading standard input)

- `getp <pin>` prints the value alone on one line (`18`, `926.7029`, `0`) on standard
  output; a missing pin prints `<stdin>:<line>: parameter or pin '<name>': not found` on
  **standard error** (as does `setp` on a missing pin; a successful `setp` prints nothing).
- On a pipe its output is block-buffered: a reader waiting for a line blocks. Run under
  `stdbuf -oL -eL` (or a pseudo-terminal), it answers line by line.
- Eight `getp` requests written at once, eight lines read back: 0.10–0.13 ms after the
  first batch (5.6 ms for the first, process start-up).
- Pins read: `joint.N.pos-fb`, `axis.L.pos-cmd`, `spindle.0.speed-in`, `spindle.0.revs`,
  `motion.program-line`, `motion.current-vel` (names from the `motion(9)` man page).

## `linuxcncrsh`, second session (same day)

- `get ini COORDINATES TRAJ` → `INI [TRAJ]COORDINATES=X Z`; a missing entry →
  `error: INI file entry '[TRAJ]SPINDLES' not found` / `GET INI NAK`.
- `get joint_pos` → `JOINT_POS 18.000000 10.000000` (one value per joint).
- `get spindle 0` → `SPINDLE 0 FORWARD` after `M3`.
- With verbose off, a successful `set` prints nothing and a failed one prints only
  `SET MDI NAK`.
- **Errors are queued**: one MDI move past the soft limit gave two errors, and each
  `get error` returned the next one (`ERROR Linear move on line 47 would exceed X's
  positive limit`, then `… joint 0's positive limit max:[67.000000]`), then `ERROR OK`.
  The queue is LinuxCNC's one error channel, shared with any other user interface that
  reads it; a second reader takes errors away from the first.
- `(MSG,hello operator)` in MDI → `get operator_display` → `OPERATOR_DISPLAY hello operator`.

## Status latency (phase 1.6, `tests/latency.rs`)

Measured on the ModuLathe v2 headless sim (servo period 1 ms, `[TASK]CYCLE_TIME 0.001`)
in a cloud container, during `G94 G1 Z-100 F1200`: the Z in a status snapshot against
HAL's `joint.1.pos-fb` read right after it, divided by the programmed 20 mm/s.

- Snapshot age when the caller gets it: p50 1 ms, p95 2 ms, max 2 ms over 338 samples
  (the values are whole servo periods).
- One `status()` (18 `linuxcncrsh` gets plus one `halcmd` batch of 4 pins): p50 0.9 ms,
  p95 1.1 ms.
- Far inside the roadmap's 20–50 ms target, so no native HAL binding is needed. What the
  operator sees adds the screen's poll interval and frame time; that is measured again
  on the Raspberry Pi in phase 7.1.

## Jog speed unit (`tests/jog.rs`)

`linuxcncrsh(1)` does not say which unit `set jog` and `set jog_incr` take. Observed on the
ModuLathe v2 (mm machine): `set jog_incr Z 5 1` moved at 0.0833 mm/s (`motion.current-vel`
0.08333333, Z changing 0.044 mm per 0.5 s), so the speed is **units per minute**. The
backend converts the protocol's mm/s by ×60; the live test checks a continuous jog at
10 mm/s for 1 s against the distance `linuxcnc.stat` reports.

## Resume, single block and the program line after abort (`program_page_live.rs`)

Observed on the ModuLathe v2 with `turn.ngc`:

- `set resume` in `wait_mode received` answers a `warning: Sending 'SET RESUME' while not in
  'WAIT_MODE DONE' may return before the system resumes` line and then `SET RESUME NAK`.
  Nothing resumes. The warning line comes before the reply, so the client must skip it
  (issue #38).
- In `wait_mode done`, `set resume` resumes but only answers when the program ends (31 s
  for `turn.ngc`). Meanwhile the whole `linuxcncrsh` process stalls: a second session's
  `set pause` got no answer either. `linuxcncrsh(1)` asks for `wait_mode done` for resume
  and documents `set timeout`. With `set timeout 0.2`, `set resume` resumes and answers
  `error: command 'SET RESUME' timed out` plus `NAK` after about 0.23 s. The backend sends
  it that way and then puts back `wait_mode received` and `timeout 0`.
- `set step` from idle starts the program held before its first line: `linuxcnc.stat`
  reads paused, `motion_line` 0. In single block `stat.paused` stays true (`task_paused`
  1, `interp_state` WAITING) between steps and while a stepped line moves, but
  `get program_status` reads RUNNING. The backend therefore reports paused from a
  `set step` until the next run, resume or abort (issue #39). With `turn.ngc` the first
  further step only reads ahead (no motion), then each step runs one motion line.
  From a paused program, `set step` runs one block and reads paused again.
- During those first steps, `get program_line` can name the line read ahead, or the
  previous run's last line, while `stat.motion_line` is still 0. A motion line that
  doesn't move leaves `motion_line` at 0 too. They agree again once a line has moved
  the tool. The backend therefore holds `program_line` at 0 after `set run` or `set step`
  from idle until `get abs_cmd_pos`, `motion.current-vel`, or `motion.program-line`
  shows motion, matching `stat.motion_line` on every press (issue #43).
- After `set abort`, `get program_line` keeps the last line read (13), while
  `stat.motion_line` is 0. During a run and after a program ends by itself they agree.
  The backend reports 0 after an abort until the next run or step (issue #40).

## One error reader (issue #18, `messages_live.rs`)

LinuxCNC keeps one error queue: each `get error` (or Python `error_channel.poll()`) takes
the next error away from every other reader. IntuiGUI must therefore be the **only**
reader on a machine: no AXIS or second screen next to it, linuxcnc-grpc only with
`--error-channel off`, and the test oracles (`tests/oracle/stat.py`) read `stat` only.
The messages check runs the sim's `runner/run_sim.py` in its own LinuxCNC first, then
the same programs from IntuiGUI in another, never both at once. With that, every error
and operator message the runner reports appeared in IntuiGUI's log with the same text,
for a soft-limit move (3 errors), an unknown G code, `G1` without a feed rate and a
`(MSG, …)` before `M0`.

### One entry of any kind per read (issues #66, #71)

Measured on the ModuLathe v2 with MDI blocks and a bare `linuxcncrsh` session:

- `get error`, `get operator_display` and `get operator_text` each take **one entry of any
  kind** from the queue, keep it as the newest of its kind, then answer (and clear) the
  newest of the kind asked for. Other `get`s and the `set`s tried take nothing.
- So `get error` can answer `OK` with errors still queued (it took a message), and
  `get operator_display` can take an error. The next `get error` then takes the following
  error and overwrites the first: after one `get operator_display`, a soft-limit move
  gives two errors instead of three.
- Reading errors until the first `OK`, then messages, lost 8 of 120 errors when a
  `(MSG, …)` came just before a soft-limit move, and 1 of 120 without a message (a small
  test client). The backend therefore reads errors until two `OK`s running, again after
  every message read, and reads messages only from 100 ms after a command, since a refused
  command queues its errors a moment later. That lost 0 of 600 errors (`tests/events.rs`,
  five runs). An error can still be lost if a burst starts by itself, mid-program, in the
  instant between the last `get error` and a message read.
- Two messages in the queue at once always lose the first (40 of 40), in either order:
  the first `get error` takes one and the next read overwrites it (issue #71).

The next section avoids both losses. The read order above remains only for a LinuxCNC whose
message server cannot be reached.

### Looking at the queue (issue #71)

Observed on LinuxCNC 2.10 (`f6d2c4e`), ModuLathe v2, by relaying and printing the bytes
between LinuxCNC's Python module (its `nmlfile` set to a remote configuration) and
`linuxcncsvr`, then by sending the same requests with changed numbers:

- `linuxcncsvr` listens on TCP port 5005 in the standard configuration, on **every**
  network interface, not only the local one.
- A request is five big-endian 32-bit words: serial number (counting up from 0), request,
  buffer, access, last entry seen. An answer starts with the request's serial number plus one.
- Request 12 for buffer 3 answers 40 bytes: serial, 0, then the buffer's name `emcError`
  padded with zeros. This is how the client checks that it looks at the right buffer.
- Request 1 answers five words (serial, status, entry size, entry number, already read),
  then the entry. Status 1 with size 0: empty queue; status 2: an entry follows.
- Access 1 takes the entry (as the Python module does). **Access 3 shows it and leaves it
  in the queue**: asked three times it gives the same entry number each time, and
  `linuxcncrsh` still returns that entry afterwards.
- An entry is three words, the first being the kind, numbered as `linuxcnc.OPERATOR_ERROR`
  (11), `OPERATOR_TEXT` (12) and `OPERATOR_DISPLAY` (13). **The text is not sent**:
  LinuxCNC's own Python module gives `(-1, 'unrecognized error -1')` for each entry over TCP.
- So the backend looks at the kind of the next entry, then sends the one `linuxcncrsh`
  request that returns that kind with its text (`src/queue.rs`). Two messages, a soft-limit
  move (three errors) and another message arrive complete and in order, equal to
  `linuxcnc.error_channel`, in 40 of 40 rounds (`tests/events.rs`). One look takes under 3 ms.
- **A block sent right after a refused move can run late** (issue #86, on GitHub's CI
  machines). LinuxCNC accepts a message block after about 31 ms, and its message is mostly in
  the queue at once. In 28 of 24 048 rounds it came more than 250 ms later, at most 1.6 s.
  None was lost.
- In 3 of 20 097 other rounds LinuxCNC refused that block (`SET MDI NAK`) and did not run it.
  The refusal reaches the caller of `command`.

![How late the message came](../images/bridge/message-delay.png)

### Typed blocks straight after a refused move (issue #94)

Measured with `G7 G0 X200` (past the limit) and then `(MSG,done)`, thousands of times, with
`linuxcnc.stat` read between the two:

- `set mdi` answers `ACK` before the move has failed. LinuxCNC then clears up; mostly the next
  block still runs. Rarely it is refused (`SET MDI NAK`) or, worse, **accepted and never run**:
  LinuxCNC goes to `RCS_ERROR` and idle about 20 ms later and the block is gone. Both times
  `stat.exec_state` was 5 (`EXEC_WAITING_FOR_IO`) when it was sent.
- It depends on the computer's load: 0 of about 28 000 rounds with free processor time, 4 of
  10 235 (3 refused, 1 lost) with 20 busy loops on 4 cores.
- `set wait done` before the next block does not help: 1 of 1 466 was still refused.
- Waiting until `get program_status` answers `IDLE` does: 0 of 12 587 under the same load, and
  the wait took 94 ms at most. LinuxCNC's manual ("Python Interface") asks for the same
  condition before a typed block.
- So the backend waits up to 0.5 s for `IDLE` before each block and otherwise refuses it as
  "still busy" (`tests/top_speed.rs`). A command never starts long after the button was pressed.
  The delays of up to 1.6 s on GitHub's machines did not show here, so their cause is a guess:
  the same clearing up on a busy machine.

![Commands that did not run](../images/bridge/idle-before-command.png)

## Control ports on the network (issue #78)

Measured on LinuxCNC 2.10 (`f6d2c4e`), ModuLathe v2, from a second network host (a Linux
network namespace on a virtual cable, `tests/network.rs`):

- `linuxcncsvr` (5005) and `linuxcncrsh` (5007) listen on every interface. The second host
  read a buffer name from 5005 without a password, and on 5007, with the published passwords
  `EMC` and `EMCTOO`, it **reset the emergency stop**.
- `linuxcncrsh(1)` documents no option to listen on one interface only, and says that its
  passwords are sent in the clear.
- With `packaging/firewall/intuigui.nft` loaded both ports refuse the second host, and this
  machine through its own network address; 127.0.0.1 works as before, the look at the
  message queue on 5005 included.
- `DISPLAY = linuxcncrsh --connectpw A --enablepw B` in the INI file sets own passwords;
  `--connectpw=A` and `-eB` work too. The published ones are then refused. Port 5005 has no
  password, so passwords do not replace the firewall rule.
- IntuiGUI looks every 30 s whether the ports answer at the machine's own network addresses
  and warns on the machine page while they do (`src/exposure.rs`).

## Starting IntuiGUI with LinuxCNC (`intuigui --setup`, `tests/setup.rs`)

- Of several `[DISPLAY] DISPLAY` lines the first counts, also ahead of an `#INCLUDE`;
  LinuxCNC merges sections that appear twice and warns about it on the terminal.
- `[APPLICATIONS] APP = intuigui --ini "m.ini"` starts the program before `linuxcncrsh`
  listens, in the INI file's folder, with quoted arguments kept together. A quoted program
  name is not started, nor is a program found only in a folder whose name has a space.
- When LinuxCNC ends, applications started this way keep running.
- `linuxcncrsh`'s passwords are on its command line, which other users of the same computer
  can read (`ps`).

## Ending LinuxCNC (issue #87, `tests/closing_live.rs` of the app)

- `shutdown` from a session in control answers `SHUTDOWN ACK`. Where `linuxcncrsh` is the
  display, its port closes within 0.6 s and LinuxCNC's own script stops everything else, also
  with IntuiGUI's `halcmd` still running; LinuxCNC then starts again normally.
- LinuxCNC takes `shutdown` at any time, so the backend refuses it itself unless the machine is
  at rest. A stopped spindle that still runs down is not at rest.
- `spindle.0.speed-out` stays at `[SPINDLE_0] MAX_FORWARD_VELOCITY` for a higher `S`, and at
  `MAX_REVERSE_VELOCITY` for `M4` (issue #83, `tests/top_speed.rs`).

## LinuxCNC 2.9 (Debian 12's package `2.9.0~pre1+git20230208`, observed 2026-12-22)

IntuiGUI does not work with it and says so (owner's decision, 2026-12-23: only 2.10 is
supported, issue #85); everything else here is about 2.10. Seen with the
sim's ModuLathe v2 on a clean Debian 12 machine (other 2.9 versions were not tried):

- **`get spindle_override` crashes `linuxcncrsh`** (the connection closes, the process is
  gone), and LinuxCNC ends with its display. So IntuiGUI must not ask it for a status.
- Replies to `set` end with `\n\r` instead of `\r\n`. IntuiGUI recognises 2.9 by this at
  `set verbose on` (`rsh.rs`) and asks nothing further.
- `set wait_mode received` → `NAK`; `get ini` is not known; positions have six values.
- Passwords of 15 characters are accepted, of 16 and more refused (2.10 takes 20).
- LinuxCNC does not change into the INI file's folder when its path has a space.

## Tool table (issue #59)

- `get inifile` → `INIFILE <absolute path of the staged ini>`; `get ini TOOL_TABLE EMCIO` →
  `INI [EMCIO]TOOL_TABLE=<name>`, relative to the INI file's folder.
- The tool table file read in the documented format ("Tool Table Format") equals
  `linuxcnc.stat.tool_table` on the ModuLathe v2, before and after `G10 L1 P2 R0.3 X1.5` in MDI:
  LinuxCNC writes the file back at once (`tests/tool_table.rs`).
- When it writes the file LinuxCNC leaves out words that are zero, `Q0` and `D0` included, and
  `stat.tool_table` still gives orientation 0 for those tools (the sim's drills T10–T16). The
  backend reads a missing `Q` as 0.

## Setting up tools and zero points (issues #96, #99)

Observed on LinuxCNC 2.10 (`f6d2c4e`), ModuLathe v2, against `linuxcnc.stat`:

- `G10 L1`, `G10 L10` and `G10 L20` read `X` as a diameter in `G7` and as a radius in `G8`, and
  every length in inches in `G20`. The tool table and `stat` stay in radii and millimetres.
- `M61 Q1 G43` in one block takes the tool, then its offsets. `G43 G10 L20 P0 Z0` in one block
  applies the offsets first and computes the zero point with them. `G10 L10 P1 Z0 G43` applies
  the **old** offset, so the `G43` has to follow in its own block.
- `M61` and `G10 L1` with a tool the table lacks: `SET MDI NAK` and `Requested tool 40 not found
  in the tool table` in the error queue. `M61 Q0 G43` clears tool and offsets.
- **`get rel_act_pos` and `get rel_cmd_pos` leave the tool offset in**, although
  `linuxcncrsh(1)` says it is included; `get tool_offset` gives only Z. The HAL pins
  `motion.tooloffset.x` and so on (`motion(9)`) equal `stat.tool_offset`, and the backend
  subtracts them.
- In `G20`, `get pos_offset` answers in inches; the positions stay in millimetres.
- **The pins `motion.tooloffset.*` can be old.** When LinuxCNC ends without its own clean-up (a
  crash), its next start keeps the pins at the offsets from before, while `stat.tool_offset` is 0,
  `G49` is active and moves go without an offset. The first `G43` or `G49` puts the pins right.
  The backend therefore ignores them while `G49` is active (`tests/tool_names.rs`).
- Straight after `M61`, `get tool` can still answer the tool before it, although the block was
  acknowledged. The backend waits for `IDLE` before it reads the tool or the modes for a block;
  otherwise a touch-off could go to the wrong tool (30 changes in a row, `tests/tool_table.rs`).

## Wear (issue #137, `tests/tool_table.rs`)

- LinuxCNC's table has no column for wear ("Tool Table Format"). The table therefore holds the
  tool's own offset and its wear together, so `G43` in every program and every other screen use
  both, and `tool.tbl.wear` beside it holds the share that is wear with the offset it belongs to.
- After `G10 L1` with the sum, `stat.tool_table` and `stat.tool_offset` equal own offset plus wear,
  in `G7`, `G8` and `G20`, and the table file is written by the time LinuxCNC answers `IDLE`.
- If the table's offset is no longer the one the wear belongs to (a touch-off on another screen,
  `G10` in a program), the whole offset counts as the tool's own.
- In `G20`, `get pos_offset` has six decimals of an inch, so a zero point reads up to 0.013 µm off.

## Adding, removing and renaming tools (issue #101, `tests/tool_names.rs`)

Observed on LinuxCNC 2.10 (`f6d2c4e`), ModuLathe v2, against `linuxcnc.stat.tool_table`:

- LinuxCNC reads a changed table file only on `set load_tool_table NAME`; without a name it
  answers `NAK`. The name from the INI file works, relative to the INI file's folder, also when
  that folder has a space in its name. The machine has to be on; the mode does not matter, and
  it is even taken while a block runs, so the backend checks for idle itself.
- A tool in the file that LinuxCNC has not read is unknown to `M61`, and the next `G10 L1` writes
  the whole file from memory: a change it has not read is lost. The backend therefore puts the
  old file back if LinuxCNC refuses to read the new one.
- After reading, the tool in use and its active offsets stay. A tool taken out of the table while
  in use stays in use, so the backend refuses that.
- When LinuxCNC writes the file it keeps **39 bytes** of each name, counted with the space before
  it, and cuts through letters like `ß`: the file is then no longer valid UTF-8. The backend
  remembers the names it has seen, shows them whole, and writes them back once the machine is
  idle and the file has not changed between two looks. A name is still lost if LinuxCNC writes
  the table while IntuiGUI is not running.
- `set jog_incr` is refused in MDI mode, so the page changes to manual first (issue #100).

## Programs LinuxCNC stops part-way (issue #148, `readback_live.rs`)

Observed on the ModuLathe v2 with the programs in `crates/intuigui-app/tests/programs/plain/`:

- A straight move whose end is past a limit is refused before it starts, with the line:
  `Linear move on line 6 would exceed X's positive limit`, the same for the joint, and
  `invalid params in linear command`. The moves before it have run by then.
- An arc whose ends are inside the limits but whose top is not **starts**, and stops at the
  limit: `Exceeded POSITIVE soft limit (67.00000) on joint 0`, then `Joint must be unhomed,
  jogged into limits, rehomed`. The messages name no line.
- `T77` without such a tool in the table: `Requested tool 77 not found in the tool table`,
  also without a line.
- `[AXIS_X]` and `[JOINT_0]` both have `MIN_LIMIT` and `MAX_LIMIT`, and both are held.

## Programs written by hand (issue #151, `rs274` of commit `f6d2c4e`, observed 2026-12-25)

Seen with LinuxCNC's own `rs274` on small programs, where it differs from what its
documentation says or leaves open. `intuicam-nc`'s reader does the same (IntuiCAM #597).

- `o100 call [1]`: the parameters `#2` to `#30` left out are 0 inside the subroutine. The
  documentation says they keep the caller's values.
- `G92 X0` keeps the offset `G92` gave Z before. The documentation sets it to zero.
- `GE` and `LE` count values within 1e-6 of each other as equal; `GT` and `LT` do not.
- `F` in the block of a `G20` or `G21` is still in the unit before it.
- `%` is taken only as the first line that is not empty.
- A subroutine must stand before its call, and an o-number may be used for one block only.

## Hand wheel and teleop mode (issue #196, observed 2026-12-26)

Seen on the simulated Intui lathe with its component `wheel`:

- Jogging an axis by counts needs teleop mode. After a typed command and `set mode manual`
  the machine is in joint mode, and the wheel moves nothing until `set teleop_enable on`.
  The backend sends it whenever it goes back to manual mode while the wheel is on.

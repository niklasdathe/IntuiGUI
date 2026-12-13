# Task analysis (phase U.1)

What the operator of a small CNC lathe does, from switch-on to a finished part, written
before any further layout (ISO 9241-210:2019, "understand and specify the context of use";
method: hierarchical task analysis, Annett and Duncan 1967). **Draft for the owner's
review**: it is written from the roadmap, IntuiCAM's job flow and the published
LinuxCNC lathe documentation, not yet from watching operators. Phase U.2 tests it.

## Users and context

- Hobby or small-shop operator; may never have seen IntuiGUI; knows the lathe, not
  necessarily G-code or LinuxCNC terms.
- Standing at the machine, 10" touchscreen (1280 × 800, portrait or landscape), possibly
  gloves or oily fingers, attention on the chuck, often noise and swarf.
- Safety functions (E-stop, limits, feed hold hardware) are outside IntuiGUI.

## Goal 0: make a good part

**F** = frequent (several times per part or per day), **D** = dangerous if wrong (the
machine moves, or a wrong value cuts wrong or crashes), **↻** = repeated until OK.

| # | Task | Sub-steps | F | D | Where in IntuiGUI |
|---|------|-----------|---|---|-------------------|
| 1 | **Switch on** | 1.1 release E-stop; 1.2 reset; 1.3 drives on | F | | machine page: next-step button (done) |
| 2 | **Home** | 2.1 check nothing is in the way; 2.2 home all axes | F | D | machine page: next-step button (done) |
| 3 | **Clamp the stock** | 3.1 chuck the bar; 3.2 note stick-out | F | D | (operator, at the chuck); setup page (phase 5.3) |
| 4 | **Set up tools** | 4.1 load holders / turret; 4.2 tool table entries; 4.3 touch off X and Z per tool | | D | tools page (phase 4.1–4.2) |
| 5 | **Set the work zero** | 5.1 jog to the face; 5.2 face cut by hand or MDI; 5.3 set Z0; 5.4 measure diameter, set X | F | D | machine page: jog, typed commands (3.2); offsets (4.2) |
| 6 | **Get the program** | 6.1 open G-code, or 6.2 make a job from a STEP part (IntuiCAM), or 6.3 a conversational cycle | F | | program page (3.3), job setup (5), Makros (6) |
| 7 | **Prove it** | 7.1 see the toolpath on the twin; 7.2 check findings; 7.3 dry run above the part or single block with feed override low | F | D | program page (3.3), twin (2) |
| 8 | **Run** ↻ | 8.1 cycle start; 8.2 watch, override feed/spindle; 8.3 pause / stop if wrong; 8.4 answer tool-change prompts | F | D | machine page: pause / continue / stop (done), overrides (3.2); program page (3.3) |
| 9 | **Measure and correct** ↻ | 9.1 measure diameter / length; 9.2 enter wear offset; 9.3 run the finish pass again | F | D | offsets (4.2) |
| 10 | **Part off and repeat** | 10.1 part off; 10.2 feed bar; back to 8 | F | D | program page |
| 11 | **Recover from a problem** | 11.1 read the message; 11.2 retract by jog; 11.3 restart from a line | | D | messages (3.4), jog (3.2), run from line (3.3) |
| 12 | **Switch off** | 12.1 spindle off, coolant off; 12.2 drives off | F | | machine page (done) |

## What this means for the screens

- The **machine page** carries tasks 1, 2, 5, 8 (watching) and 11–12: state, position,
  jog, typed commands, spindle, coolant, overrides. It is the page the operator returns to.
- Steps marked **D** always show *what will move and where* before it moves (roadmap,
  "Intuitive by design"), and are the ones the usability test times and counts errors on.
- Jog is the most frequent D action: it must be impossible to jog by an accidental touch
  (press-and-hold for continuous jog, a visible step size for increments), and the
  direction must be shown in machine terms: **X+ away from the axis, Z+ towards the
  tailstock** (ISO 841).
- Numbers the operator types (MDI, offsets) need a big keypad and a visible history.

## Tasks for the first usability test (U.2)

1. Switch the machine on and home it. (1, 2)
2. Move the tool to X Ø 30, Z 5 with jog and read back the position. (5.1)
3. Run `G0 X20 Z2` as a typed command, then repeat it from the history. (5.2)
4. Start the spindle at 800 rpm, then stop it. (8.2)
5. Start a program, slow the feed to 50 %, pause it, stop it. (8.1–8.3)

Measures per task: completion, time, errors, assists (ISO 9241-11:2018); SUS at the end.

# Design system (v0)

Roadmap phase U.3. Every screen uses these roles and sizes, from
`crates/intuigui-app/src/design.rs`. It is version 0: the values are a starting point and
get changed by the usability tests of phase U.2/U.4, not by taste.

IntuiGUI looks like IntuiCAM: both use the Intui theme of IntuiCAM's `intuicam-theme`
crate (git dependency pinned to a commit; IntuiCAM's
[`docs/theme.md`](https://github.com/niklasdathe/IntuiCAM/blob/main/docs/theme.md)).
It has a light variant (egui 0.38's light style, the default, for a bright shop floor)
and a dark one. The operator picks **Light**, **Dark** or **Like the system** at the foot
of the page; the choice and any colour changes live in the theme file both apps read
(`$INTUI_THEME` or `~/.config/intui/theme.toml`), so switching one app switches the other.
IntuiGUI adds the touch density below and asks for colours by role.

## Colour roles

Colours carry their IEC 60073 meaning and nothing else (IEC 60073:2002, coding
principles for indicators and actuators; clause and table **unverified**, the text could
not be checked).

| Role | Meaning | Fill | Text | Contrast (WCAG 2.2) |
| --- | --- | --- | --- | --- |
| Emergency | hazardous state, act now | `#C62828` red | white | 5.6:1 |
| Abnormal | needs attention soon | `#FFC107` yellow | `#1A1C1E` | 10.5:1 |
| Normal | safe, as expected | `#2E7D32` green | white | 5.1:1 |
| Mandatory | the operator has to do this | `#1565C0` blue | white | 5.7:1 |
| Neutral | no specific meaning | `#E6E6E6` grey | `#3C3C3C` | 8.8:1 |

Light variant: page `#F8F8F8`, cards white, text `#505050`, secondary text `#6E6E6E`,
selection `#90D1FF` (IntuiCAM's). The dark variant keeps the four status fills and lifts
the text. Every text/fill pair in both variants meets WCAG 2.2 success criterion 1.4.3
(4.5:1); unit tests in `intuicam-theme` and in `design.rs` compute the ratios with WCAG's
formula and fail below 4.5:1.

Colour is used sparingly, the way IntuiCAM uses it (owner, 2026-12-21: "less
colorful"):

- **State bar.** The machine state sits in a page-coloured bar at the top of every page,
  with its role colour as a stripe on the left. Only an emergency (emergency stop, no
  connection) fills the whole bar red.
- **Next step.** The one obvious next step on a page is a grey button with an accent
  outline (the mandatory role), not a solid blue one. Emergency buttons keep their red
  fill.
- **Picks.** Page tabs, step sizes, the chosen program, Plan/Toolpath and the current
  program line use IntuiCAM's light selection colour (`#90D1FF` with `#00537D` text,
  5.0:1). A pick should not look like a machine state.
- **Messages and checks.** These are page-coloured boxes with a role stripe, and their
  text stays in the body colour. "not homed" is warning-coloured text, as IntuiCAM writes
  its warnings.

`design::selected`, `design::button_look`, `design::marked` and `design::alarm` implement
these rules, and unit tests check WCAG 1.4.3 contrast in both variants.

## Type

Roboto 2.138 (Apache-2.0, shipped with `intuicam-theme`, the same as IntuiCAM's); egui's bundled fonts are not used.
Roboto's figures are tabular, so a changing readout does not jump.

| Use | Size (pt) | Weight |
| --- | --- | --- |
| Units, secondary labels | 16 | Regular |
| Body, buttons | 20 | Regular |
| Machine state, titles | 28 | Medium |
| Position readout | 48 | Medium |

## Sizes

- Touch targets at least 48 pt (Material Design 48 dp, Apple HIG 44 pt; the larger one).
- Buttons that start or change machine motion: 64 pt high, full column width.
- Every text field opens a pad (`crates/intuigui-app/src/pad.rs`), so no page needs a
  keyboard. Digits lie 7 8 9 at the top. The pad never covers its field, the machine state,
  the position or a button that stops something: a page names these with
  `pad::keep_clear`, and a pad that would cover one opens elsewhere. A keyboard still works.

![The number pad for a new diameter](images/issues/92/size.png)
- Spacing 8 / 16 / 24 pt (inside a control / between controls / between areas).

## Upright screens

The lathe's 10.1" panel is 800 × 1280 and stands upright. Where a screen is higher than wide,
the three columns of a page become two rows (`crates/intuigui-app/src/layout.rs`): what is
looked at most gets the full width, the other two parts stand beside each other over or under
it. Everything else is the same, so a page works the same way on both. A label that has no
room beside its field stands over it. The test `portrait` leads through every page and fails
where something to press leaves the page or lies over another one.

![Machine, program and tools page upright](images/portrait-pages.png)

## Lock

One code, set on the settings page, locks what sets up the lathe: tools, zero points, typed
commands and the settings (`crates/intuigui-app/src/lock.rs`, issue #202). Running a program,
stopping, the lid, language and brightness stay free. It locks at every start and after 5
minutes without a touch.

- A locked control is greyed, or **Unlock with the code** stands in its place (`lock::gate`), so
  that nobody fills in a field and is refused afterwards.
- The code guards against mistakes. It is not a safety function and no protection against
  somebody with access to the lathe's files.
- Code forgotten: close IntuiGUI, take the line `"code"` out of `~/.config/intui/intuigui.json`
  and start it again.

![The tools page while it is locked](images/lock-tools.png)

![Typing the code](images/lock-code.png)

## Languages

English and German, switched on the settings page behind the gear wheel (on the first start at
the foot of the page); each button names its language in that language. The first start follows the system (`LC_ALL`, `LC_MESSAGES`, `LANG`; the phone
page follows the phone), `--language en|de` sets it for one start, and a choice on the screen is
kept in `intuigui.json` beside the theme file, with the commands typed last.

- Write the English text in the code as `tr!("Line {n}")` and add the German to
  `crates/intuigui-words/po/de.po`. Without it the build stops and names the text. Where the
  German order differs, number the placeholders: `{1} … {0}`.
- German words are longer. The test `german` leads through every page, wide and upright, and
  fails where something leaves the page, covers another target or is cut off. With
  `INTUIGUI_TOUR_DIR=DIR` it writes a picture of every view.
- What IntuiCAM says (notes on a program, errors, material names) goes through
  `intuigui_core::intuicam::say` where it is shown. Its German is in IntuiCAM,
  `crates/intuicam-words/po/de.po`; the measurement report is written in German too.
- Numbers keep the decimal point, as in G-code. G-code and its comments, file names, tool
  names and what LinuxCNC says stay as they are.

![IntuiCAM's notes on a part in German](images/german-part-notes.png)

![Cycles page in German](images/german-cycles-turn.png)

## Words

Plain language on the main screens, not controller jargon: "Ready", "Not homed", "Switched
off", "Commands" (not "MDI"), "Program" (not "Auto"). X is shown as a diameter, `X Ø`.

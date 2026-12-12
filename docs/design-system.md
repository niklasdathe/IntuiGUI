# Design system (v0)

Roadmap phase U.3. Every screen uses these roles and sizes, from
`crates/intuigui-app/src/design.rs`. It is version 0: the values are a starting point and
get changed by the usability tests of phase U.2/U.4, not by taste.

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
| Neutral | no specific meaning | `#E3E5E8` grey | `#1A1C1E` | 13.5:1 |

Page `#F4F5F7` (light, for a bright shop floor), surfaces white, text `#1A1C1E`, secondary
text `#4A5058`. Every text/fill pair meets WCAG 2.2 success criterion 1.4.3 (4.5:1); a unit
test computes the ratios with WCAG's formula and fails below 4.5:1.

The one obvious next step on a page is the blue (mandatory) button; the machine state is
the coloured banner at the top of every page.

## Type

Roboto 2.138 (Apache-2.0, shipped with the app); egui's bundled fonts are not used.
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
- Spacing 8 / 16 / 24 pt (inside a control / between controls / between areas).

## Words

Plain language on the main screens, not controller jargon: "Ready", "Not homed", "Switched
off", "Commands" (not "MDI"), "Program" (not "Auto"). X is shown as a diameter, `X Ø`.

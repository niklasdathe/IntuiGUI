#!/usr/bin/env python3
"""Writes the two profiles of this folder: a showcase shaft with known, partly wrong
diameters, as a scanner would give it. A file for tests, not a measurement.

Section: IntuiCAM's `showcase_shaft_section`, lengths from the front face of the drawing.
"""
import json
import pathlib

LENGTH = 74.0
# front, back, diameter "made" (drawing: 30, 20 k5, 30, 21.7, 24)
MADE = [
    (-1.0, -14.0, 30.050),
    (-14.0, -42.0, 19.990),
    (-42.0, -54.0, 29.900),
    (-54.0, -58.5, 21.502),
    (-58.5, -72.5, 23.900),
]


def sample(z, d):
    r = d / 2
    return {
        "z": round(z, 4), "r_mean": r, "r_min": r - 0.001, "r_max": r + 0.001,
        "runout": 0.002, "n": 12, "u95_um": 3.0, "flags": 0, "datum": "centerline",
        "ecc_phase": 0.0,
    }


def profile(turned):
    samples = []
    for front, back, d in MADE:
        for i in range(int((front - back) / 0.2)):
            z = front - 0.1 - 0.2 * i
            samples.append(sample(-LENGTH - z if turned else z, d))
    samples.sort(key=lambda s: s["z"])
    return {
        "format": "intuiscan-profile-v1", "units": "mm",
        "axes": "ISO 841: z along spindle, r = radius", "calibration": "none",
        "method": "fit", "dz": 0.2, "source": "sim",
        "u95_excludes": ["datum-drift", "surface"], "samples": samples,
        "shoulders": [], "warnings": ["made up for a test: not a measurement"],
    }


here = pathlib.Path(__file__).parent
for name, turned in [("showcase.json", False), ("showcase_side_2.json", True)]:
    (here / name).write_text(json.dumps(profile(turned), indent=0) + "\n")

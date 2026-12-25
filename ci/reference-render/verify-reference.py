#!/usr/bin/env python3
"""Validate actual original capture artifacts; no generated reference images."""
import csv
import hashlib
import json
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

from PIL import Image, ImageChops

root = Path(sys.argv[1])
captures = root / "captures"
source = "b9331feaf41b332672d4f0d4302056552a5a8323"
assert (root / "source-revision.txt").read_text().strip() == source
test_xml = ET.parse(root / "original-tests.xml").getroot()
tests = {case.attrib["name"]: case for case in test_xml.iter("testcase")}
expected_tests = {
    "ItemsAbutTheEdgeAndEachOther",
    "LawnPanelReferenceExport",
    "GradientFadesTheSelectedTintAllTheWayToTransparent",
}
assert set(tests) == expected_tests, set(tests)
for name, tc in tests.items():
    assert tc.get("status") == "run" and tc.get("result", "completed") == "completed", name
    assert all(tc.find(tag) is None for tag in ("failure", "error", "skipped")), name
cases = {
    "opaque-light": (0xDA, 255),
    "opaque-dark": (0x20, 255),
    "checked-light": (0xDA, 255),
    "checked-dark": (0x20, 255),
    "maximized": (0, 255),
    "flat-light": (0xF6, 255),
    "flat-dark": (0x1E, 255),
    "gradient-light": (0xF6, 255),
    "gradient-dark": (0x1E, 255),
    "gradient-light-20": (0xF6, 51),
}
components = ["volume", "bluetooth", "wifi", "battery", "keyboard", "control", "clock"]
report = {"original_commit": source, "tests": sorted(tests), "captures": []}
files = set()
for name, (fill, top_alpha) in cases.items():
    for scale, suffix in ((1, "1"), (1.5, "1.5"), (2, "2")):
        prefix = captures / f"{name}-1440x32@{suffix}x"
        paths = {
            "window": Path(f"{prefix}.png"),
            "content": Path(f"{prefix}-content.png"),
            "regions": Path(f"{prefix}.regions.tsv"),
            "layout": Path(f"{prefix}.layout.txt"),
        }
        assert all(p.is_file() and p.stat().st_size > 0 for p in paths.values()), paths
        files.update(paths.values())
        width, height = int(1440 * scale), int(32 * scale)
        full = Image.open(paths["window"]).convert("RGBA")
        content = Image.open(paths["content"]).convert("RGBA")
        assert full.size == content.size == (width, height), name
        x = width // 2
        # The original Window paints uniform fill in the window background;
        # its content View is the raw source for transparent gradients.
        if name.startswith("gradient-"):
            rows = [content.getpixel((x, y))[3] for y in range(height)]
            expected = [round(top_alpha * (1 - y / (height - 1))) for y in range(height)]
            max_error = max(abs(a - b) for a, b in zip(rows, expected))
            assert rows[0] == top_alpha and rows[-1] == 0 and max_error <= 2, (name, scale, rows)
            assert all(a >= b for a, b in zip(rows, rows[1:])), (name, scale, rows)
            # Full window capture is a separate real image; verify it also
            # retains the same transparent fade instead of a forced fill.
            full_rows = [full.getpixel((x, y))[3] for y in range(height)]
            assert max(abs(a - b) for a, b in zip(full_rows, rows)) <= 2, (name, scale)
            background = {"alpha_top": rows[0], "alpha_bottom": rows[-1], "alpha_max_error": max_error}
        else:
            expected = (fill, fill, fill, 255)
            pixels = [full.getpixel((x, y)) for y in (0, height // 2, height - 1)]
            assert all(max(abs(a - b) for a, b in zip(p, expected)) <= 1 for p in pixels), (name, scale, pixels)
            background = {"center_rgba": list(pixels[1])}
        with paths["regions"].open() as f:
            rows = list(csv.DictReader(f, delimiter="\t"))
        assert [r["component"] for r in rows] == components, rows
        regions = {}
        prior_right = None
        for r in rows:
            name_i = r["component"]
            logical = [float(r[k]) for k in ("x", "y", "width", "height")]
            pixel = [int(r[k]) for k in ("pixel_x", "pixel_y", "pixel_width", "pixel_height")]
            lx, ly, lw, lh = logical
            px, py, pw, ph = pixel
            assert abs(ly) <= 0.01 and abs(lh - 32) <= 0.01, (name, name_i, logical)
            assert px >= 0 and py >= 0 and pw > 0 and ph > 0 and px + pw <= width + 1 and py + ph <= height + 1, pixel
            if name_i in ("volume", "bluetooth", "wifi", "control"):
                assert abs(lw - 40) <= 0.01, (name, name_i, logical)
            if prior_right is not None:
                assert abs(lx - prior_right) <= 0.1, (name, name_i, logical, prior_right)
            prior_right = lx + lw
            regions[name_i] = {"logical_rect": logical, "pixel_rect": pixel}
        assert abs(prior_right - 1440) <= 1, prior_right
        row = {"case": name, "scale": scale, "dimensions": [width, height], "background": background, "regions": regions}
        if name.startswith("checked-"):
            before = Image.open(captures / f"{name.replace('checked-', 'opaque-')}-1440x32@{suffix}x.png").convert("RGB")
            after = full.convert("RGB")
            # Real rendered difference; use the actual original control item
            # region so unrelated left-menu state cannot be mistaken for plate.
            cx, cy, cw, ch = regions["control"]["pixel_rect"]
            box = (cx, cy, min(width, cx + cw), min(height, cy + ch))
            diff = ImageChops.difference(before.crop(box), after.crop(box))
            channels = diff.split()
            changed = ImageChops.lighter(ImageChops.lighter(channels[0], channels[1]), channels[2]).point(lambda v: 255 if v > 4 else 0)
            bounds = changed.getbbox()
            assert bounds is not None, (name, scale)
            x1, y1, x2, y2 = bounds
            measured = [x2 - x1, y2 - y1]
            expected_width = round(34 * scale)
            if (expected_width - round(16 * scale)) % 2:
                expected_width -= 1
            assert abs(measured[0] - expected_width) <= 2 and abs(measured[1] - round(24 * scale)) <= 2, (name, scale, measured)
            assert abs(y1 + cy - round(4 * scale)) <= 1, (name, scale, bounds)
            row["checked_plate_pixels"] = [x1 + cx, y1 + cy, *measured]
        report["captures"].append(row)
assert set(captures.iterdir()) == files, "Unexpected or missing original evidence files"
assert len(report["captures"]) == 30 and len(files) == 120
(root / "reference-report.json").write_text(json.dumps(report, indent=2) + "\n")
with (root / "reference-sha256.txt").open("w") as out:
    for p in sorted(files):
        out.write(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.relative_to(root)}\n")
(root / "reference-result.txt").write_text("PASS: original C++ menu bar: 3 original/fixture tests, 30 window + 30 content captures, 30 layouts + 30 measured right-strip region maps.\n")
print((root / "reference-result.txt").read_text(), end="")

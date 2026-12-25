#!/usr/bin/env python3
"""Compare actual original C++ artifact to actual Lawn GPUI fixture captures.

Input: successful original reference workflow evidence directory, and real
Lawn capture directory (the opt-in visual-capture example). Never substitutes
a source-derived mockup. Left global-menu/account inputs are not matched.
"""
import argparse
import json
from pathlib import Path
from PIL import Image, ImageChops, ImageStat

COMPONENTS = ("volume", "bluetooth", "wifi", "battery", "keyboard", "control", "clock")


def foreground_mask(im, bg, threshold=10):
    diff = ImageChops.difference(im.convert("RGB"), Image.new("RGB", im.size, bg))
    r, g, b = diff.split()
    return ImageChops.lighter(ImageChops.lighter(r, g), b).point(lambda p: 255 if p > threshold else 0)


def right_groups(im, scale):
    width, height = im.size
    mask = foreground_mask(im, im.getpixel((width // 2, 0))[:3])
    groups = []
    for x in range(width // 2, width):
        if mask.crop((x, 0, x + 1, height)).getbbox() is None:
            continue
        if not groups or x - groups[-1][-1] > 18 * scale:
            groups.append([])
        groups[-1].append(x)
    boxes = []
    for group in groups:
        x0, x1 = group[0], group[-1] + 1
        b = mask.crop((x0, 0, x1, height)).getbbox()
        boxes.append((x0 + b[0], b[1], x0 + b[2], b[3]))
    return boxes


def source_ink(im, rect):
    x, y, w, h = rect
    crop = im.crop((x, y, min(x + w, im.width), min(y + h, im.height)))
    b = foreground_mask(crop, im.getpixel((im.width // 2, 0))[:3]).getbbox()
    if b is None:
        raise ValueError(f"Empty original ink in {rect}")
    return (x + b[0], y + b[1], x + b[2], y + b[3])


def pair_metrics(src, dst, src_box, dst_box):
    left, right = src.crop(src_box).convert("RGB"), dst.crop(dst_box).convert("RGB")
    w, h = max(left.width, right.width), max(left.height, right.height)
    backgrounds = [im.getpixel((im.width // 2, 0))[:3] for im in (src, dst)]
    def center(im, bg):
        out = Image.new("RGB", (w, h), bg)
        out.paste(im, ((w - im.width) // 2, (h - im.height) // 2))
        return out
    a, b = center(left, backgrounds[0]), center(right, backgrounds[1])
    diff = ImageChops.difference(a, b)
    ma, mb = (foreground_mask(im, bg).convert("1") for im, bg in zip((a, b), backgrounds))
    inter = ImageChops.logical_and(ma, mb).histogram()[255]
    union = ImageChops.logical_or(ma, mb).histogram()[255]
    return {
        "original_ink": list(src_box),
        "lawn_ink": list(dst_box),
        "position_delta_px": [dst_box[0] - src_box[0], dst_box[1] - src_box[1]],
        "size_delta_px": [right.width - left.width, right.height - left.height],
        "centered_ink_rgb_mae": sum(ImageStat.Stat(diff).mean) / 3,
        "centered_ink_mask_iou": inter / union if union else None,
        "centered_pixels_equal": diff.getbbox() is None,
    }


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("original", type=Path)
    p.add_argument("lawn", type=Path)
    p.add_argument("--output", type=Path, required=True)
    args = p.parse_args()
    original = json.loads((args.original / "reference-report.json").read_text())
    assert original["original_commit"] == "b9331feaf41b332672d4f0d4302056552a5a8323"
    assert (args.original / "reference-result.txt").read_text().startswith("PASS:")
    assert "synthetic service state only" in (args.lawn / "fixture.txt").read_text()
    rows = []
    failures = []
    for row in original["captures"]:
        case, scale = row["case"], row["scale"]
        suffix = f"{scale:g}"
        prefix = f"{case}-1440x32@{suffix}x"
        src = Image.open(args.original / "captures" / f"{prefix}.png").convert("RGBA")
        dst = Image.open(args.lawn / f"{prefix}.png").convert("RGBA")
        assert src.size == dst.size == tuple(row["dimensions"])
        w, h = src.size
        x = w // 2
        result = {"case": case, "scale": scale}
        if case.startswith("gradient-"):
            src = Image.open(args.original / "captures" / f"{prefix}-content.png").convert("RGBA")
            white = Image.open(args.lawn / f"{prefix}-white.png").convert("RGBA")
            assert white.size == dst.size
            alpha_error = []
            rgb_error = []
            for y in range(h):
                expected = src.getpixel((x, y))
                b, f = dst.getpixel((x, y)), white.getpixel((x, y))
                for c in range(3):
                    alpha_error.append(abs((255 - f[c] + b[c]) - expected[3]))
                    expected_black = round(expected[c] * expected[3] / 255)
                    rgb_error.extend((abs(b[c] - expected_black), abs(f[c] - min(255, expected_black + 255 - expected[3]))))
            result["center_alpha_max_delta"] = max(alpha_error)
            result["center_composited_rgb_max_delta"] = max(rgb_error)
            if result["center_alpha_max_delta"] > 4 or result["center_composited_rgb_max_delta"] > 5:
                failures.append(f"{prefix}: source gradient differs beyond tolerance")
        else:
            result["center_rgb_max_delta"] = max(abs(a - b) for y in (0, h // 2, h - 1) for a, b in zip(src.getpixel((x, y)), dst.getpixel((x, y))))
            if result["center_rgb_max_delta"] > 2:
                failures.append(f"{prefix}: source background differs")
        if case in ("opaque-light", "opaque-dark"):
            groups = right_groups(dst, scale)
            if len(groups) != len(COMPONENTS):
                failures.append(f"{prefix}: expected seven real Lawn status groups, found {len(groups)}")
            else:
                result["ink_comparisons"] = {
                    name: pair_metrics(src, dst, source_ink(src, row["regions"][name]["pixel_rect"]), group)
                    for name, group in zip(COMPONENTS, groups)
                }
        if "checked_plate_pixels" in row:
            before = Image.open(args.lawn / f"{prefix.replace('checked-', 'opaque-')}.png").convert("RGB")
            diff = ImageChops.difference(before, dst.convert("RGB"))
            r, g, b = diff.split()
            box = ImageChops.lighter(ImageChops.lighter(r, g), b).point(lambda a: 255 if a > 4 else 0).getbbox()
            assert box is not None
            actual = [box[0], box[1], box[2] - box[0], box[3] - box[1]]
            expected = row["checked_plate_pixels"]
            result["checked_plate_original"] = expected
            result["checked_plate_lawn"] = actual
            result["checked_plate_delta_px"] = [a - e for a, e in zip(actual, expected)]
            if any(abs(a - e) > 2 for a, e in zip(actual[1:], expected[1:])):
                failures.append(f"{prefix}: source checked plate geometry differs")
        rows.append(result)
    assert len(rows) == 30
    # Pixel identity is not inferred from tolerance checks. Shape/position
    # comparisons remain explicit for the reviewer, including AA differences.
    exact = all(
        m["centered_pixels_equal"] and m["position_delta_px"] == [0, 0] and m["size_delta_px"] == [0, 0]
        for r in rows for m in r.get("ink_comparisons", {}).values()
    ) and sum(len(r.get("ink_comparisons", {})) for r in rows) == 42
    args.output.write_text(json.dumps({
        "original_commit": original["original_commit"],
        "matching_scope": "right-hand fixture status items, center background, checked plate; no left menu or Wayland/hardware claim",
        "geometry_color_contract_failures": failures,
        "right_opaque_ink_pixels_and_positions_identical": exact,
        "cases": rows,
    }, indent=2) + "\n")
    print("Geometry/color contract", "PASS" if not failures else "FAIL", "right opaque ink exact:", exact)
    return int(bool(failures))


if __name__ == "__main__":
    raise SystemExit(main())

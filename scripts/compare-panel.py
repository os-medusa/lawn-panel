#!/usr/bin/env python3
"""Compare two captured renderer PNGs; never manufacture a reference image.

Both inputs must be real captures at the same logical size and device scale.
Reference alpha and composited pixels are measured separately. Use --regions
with original measured component rectangles so an isolated wrong icon cannot
hide in the mostly transparent whole strip. For GPUI's opaque headless target,
pass the real black capture as actual and the real matching white capture as
--actual-white; alpha is measured by their observed compositing difference.
"""
import argparse
import json
from pathlib import Path
from PIL import Image, ImageChops, ImageStat


def inspect_pair(ref, actual, backdrop):
    if ref.size != actual.size:
        raise ValueError(f"dimension mismatch: reference {ref.size}, actual {actual.size}")
    src_a = ref.getchannel("A")
    dst_a = actual.getchannel("A")
    alpha_diff = ImageChops.difference(src_a, dst_a)
    bg = Image.new("RGBA", ref.size, (*backdrop, 255))
    src_rgb = Image.alpha_composite(bg, ref).convert("RGB")
    dst_rgb = Image.alpha_composite(bg, actual).convert("RGB")
    rgb_diff = ImageChops.difference(src_rgb, dst_rgb)
    stats = ImageStat.Stat(rgb_diff)
    count = ref.width * ref.height
    coverage = lambda alpha: count - alpha.histogram()[0]
    return {
        "dimensions": list(ref.size),
        "ref_nonzero_alpha": coverage(src_a),
        "actual_nonzero_alpha": coverage(dst_a),
        "alpha_mae": ImageStat.Stat(alpha_diff).mean[0],
        "alpha_max": alpha_diff.getextrema()[1],
        "composited_mae": sum(stats.mean) / 3,
        "composited_max": max(stats.extrema[i][1] for i in range(3)),
        "ref_alpha_bounds": src_a.getbbox(),
        "actual_alpha_bounds": dst_a.getbbox(),
    }, rgb_diff, alpha_diff


def inspect_backdrops(ref, black, white):
    """Compare raw RGBA reference to actual real opaque GPU readbacks."""
    if not (ref.size == black.size == white.size):
        raise ValueError("black/white/reference dimensions differ")
    if any(im.getchannel("A").getextrema() != (255, 255) for im in (black, white)):
        raise ValueError("paired headless captures must be opaque composites")
    ref_a = ref.getchannel("A")
    src_black = Image.alpha_composite(Image.new("RGBA", ref.size, (0, 0, 0, 255)), ref).convert("RGB")
    src_white = Image.alpha_composite(Image.new("RGBA", ref.size, (255, 255, 255, 255)), ref).convert("RGB")
    black, white = (im.convert("RGB") for im in (black, white))
    delta_black = ImageChops.difference(src_black, black)
    delta_white = ImageChops.difference(src_white, white)
    delta = ImageChops.lighter(delta_black, delta_white)
    # C_white-C_black=255*(1-alpha). Report all three channel errors
    # conservatively, not a reconstructed RGBA image or screenshot.
    observed_alpha = ImageChops.invert(ImageChops.subtract(white, black))
    observed_rgb = observed_alpha.split()
    alpha = ImageChops.lighter(
        ImageChops.lighter(ImageChops.difference(ref_a, observed_rgb[0]),
                           ImageChops.difference(ref_a, observed_rgb[1])),
        ImageChops.difference(ref_a, observed_rgb[2]),
    )
    alpha_channel_span = ImageChops.subtract(
        ImageChops.lighter(ImageChops.lighter(*observed_rgb[:2]), observed_rgb[2]),
        ImageChops.darker(ImageChops.darker(*observed_rgb[:2]), observed_rgb[2]),
    )
    stats = ImageStat.Stat(delta)
    count = ref.width * ref.height
    return {
        "dimensions": list(ref.size),
        "ref_nonzero_alpha": count - ref_a.histogram()[0],
        "actual_nonzero_alpha": count - ImageChops.lighter(ImageChops.lighter(*observed_rgb[:2]), observed_rgb[2]).histogram()[0],
        "alpha_evidence": "estimated from two actual opaque GPU captures",
        "alpha_mae": ImageStat.Stat(alpha).mean[0],
        "alpha_max": alpha.getextrema()[1],
        "measured_alpha_channel_span_max": alpha_channel_span.getextrema()[1],
        "black_composited_mae": sum(ImageStat.Stat(delta_black).mean) / 3,
        "white_composited_mae": sum(ImageStat.Stat(delta_white).mean) / 3,
        "composited_mae": sum(stats.mean) / 3,
        "composited_max": max(stats.extrema[i][1] for i in range(3)),
        "ref_alpha_bounds": ref_a.getbbox(),
        "observed_alpha_bounds": ImageChops.lighter(ImageChops.lighter(*observed_rgb[:2]), observed_rgb[2]).getbbox(),
    }, delta, alpha


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("reference", type=Path)
    p.add_argument("actual", type=Path)
    p.add_argument("--actual-white", type=Path, help="matching actual white-backdrop capture; actual must be the black-backdrop capture")
    p.add_argument("--regions", type=Path, help="JSON list of pixel rects: name,x,y,width,height, optional max_mae/max_alpha_mae")
    p.add_argument("--background", default="4080c0", help="same opaque RGB background used to composite both captures")
    p.add_argument("--difference", type=Path, help="write a magnified measured difference heatmap")
    p.add_argument("--json", type=Path, help="write measurements to JSON")
    args = p.parse_args()
    if len(args.background) != 6:
        p.error("--background must be 6 hex digits")
    bg = tuple(bytes.fromhex(args.background))
    ref, actual = (Image.open(f).convert("RGBA") for f in (args.reference, args.actual))
    actual_white = Image.open(args.actual_white).convert("RGBA") if args.actual_white else None
    if actual_white is not None:
        all_stats, difference, alpha = inspect_backdrops(ref, actual, actual_white)
    else:
        all_stats, difference, alpha = inspect_pair(ref, actual, bg)
    if all_stats["ref_nonzero_alpha"] == 0 or all_stats["actual_nonzero_alpha"] == 0:
        raise ValueError("reference/candidate image is entirely transparent")
    result = {"full": all_stats, "regions": {}}
    failures = []
    if args.regions:
        for region in json.loads(args.regions.read_text()):
            x, y, w, h = (region[k] for k in ("x", "y", "width", "height"))
            if min(x, y) < 0 or min(w, h) <= 0 or x + w > ref.width or y + h > ref.height:
                raise ValueError(f"out-of-image region: {region['name']}")
            box = (x, y, x + w, y + h)
            if actual_white is not None:
                stats, _, _ = inspect_backdrops(ref.crop(box), actual.crop(box), actual_white.crop(box))
            else:
                stats, _, _ = inspect_pair(ref.crop(box), actual.crop(box), bg)
            result["regions"][region["name"]] = stats
            for expected, metric in (("max_mae", "composited_mae"), ("max_alpha_mae", "alpha_mae")):
                if expected in region and stats[metric] > region[expected]:
                    failures.append(f"{region['name']}: {metric}={stats[metric]:.3f} > {region[expected]}")
    if args.difference:
        r, g, b = difference.split()
        # Red includes alpha difference; amplification exposes low-level AA variations.
        amplify = lambda c: c.point(lambda value: min(255, value * 4))
        Image.merge("RGB", (amplify(ImageChops.lighter(r, alpha)), amplify(g), amplify(b))).save(args.difference)
    result["failures"] = failures
    report = json.dumps(result, indent=2)
    if args.json:
        args.json.write_text(report + "\n")
    print(report)
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())

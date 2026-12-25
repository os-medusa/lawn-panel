// SPDX-FileCopyrightText: 2026 Reion Wong <reionwong@gmail.com>
// SPDX-License-Identifier: BSD-3-Clause
//! Alpha-only translation of the four-tap texture sampler in the original
//! Cutefish Toolkit `multi_effect_blur.{h,cpp}` at b7f50cfaec9c6a78c5591e34afbeadcead5c2765.
//! Source license: assets/cutefish/LICENSE.cutefish. The icon has black ink,
//! so a full RGBA pyramid would merely repeat three identically zero channels.
//! The actual geometry and normalized blend weights come from Lawn Toolkit.

#[derive(Clone, Copy, Debug)]
pub(crate) struct Level {
    pub device: (i32, i32),
    pub logical: (f64, f64),
}

struct Mask {
    width: i32,
    height: i32,
    alpha: Vec<f32>,
}
impl Mask {
    fn new((width, height): (i32, i32)) -> Option<Self> {
        if !(1..=512).contains(&width) || !(1..=512).contains(&height) {
            return None;
        }
        Some(Self {
            width,
            height,
            alpha: vec![0.; usize::try_from(width.checked_mul(height)?).ok()?],
        })
    }

    fn sample(&self, u: f64, v: f64) -> f32 {
        // Source Taps: texel-center coordinates and clamped edge indices.
        let taps = |coordinate: f64, length: i32| {
            let t = coordinate * f64::from(length) - 0.5;
            let low = t.floor() as i32;
            (
                low.clamp(0, length - 1),
                (low + 1).clamp(0, length - 1),
                (t - f64::from(low)) as f32,
            )
        };
        let (x0, x1, fx) = taps(u, self.width);
        let (y0, y1, fy) = taps(v, self.height);
        let at = |x, y| self.alpha[(y * self.width + x) as usize];
        let a = at(x0, y0);
        let b = at(x1, y0);
        let c = at(x0, y1);
        let d = at(x1, y1);
        let upper = a + (b - a) * fx;
        let lower = c + (d - c) * fx;
        upper + (lower - upper) * fy
    }

    fn blur_pass(&self, level: Level) -> Option<Self> {
        let mut out = Self::new(level.device)?;
        let (logical_width, logical_height) = level.logical;
        if !logical_width.is_finite()
            || !logical_height.is_finite()
            || logical_width <= 0.
            || logical_height <= 0.
        {
            return None;
        }
        let ox = 1. / logical_width;
        let oy = 1. / logical_height;
        let dither = 0.33;
        let offsets = [
            (ox, oy * dither),
            (ox * dither, -oy),
            (-ox * dither, oy),
            (-ox, -oy * dither),
        ];
        for y in 0..out.height {
            let v = (f64::from(y) + 0.5) / f64::from(out.height);
            for x in 0..out.width {
                let u = (f64::from(x) + 0.5) / f64::from(out.width);
                let mut sum = 0.;
                for (dx, dy) in offsets {
                    sum += self.sample(u + dx, v + dy) * 0.25;
                }
                out.alpha[(y * out.width + x) as usize] = sum;
            }
        }
        Some(out)
    }
}

/// Copy the GPU SVG silhouette into the original padded source texture,
/// sample each mip level and composite black-ink alpha at source size. Input
/// is a real BGRA/RGBA image: channel three is alpha in either layout.
pub(crate) fn blur_alpha(
    padded: (i32, i32),
    origin: (i32, i32),
    glyph: (i32, i32),
    pixels: &[u8],
    levels: &[Level],
    weights: [f64; 6],
) -> Option<Vec<u8>> {
    let mut base = Mask::new(padded)?;
    let (left, top) = origin;
    let (w, h) = glyph;
    if left < 0
        || top < 0
        || w <= 0
        || h <= 0
        || left.checked_add(w)? > base.width
        || top.checked_add(h)? > base.height
        || levels.len() >= weights.len()
        || pixels.len() != usize::try_from(w.checked_mul(h)?.checked_mul(4)?).ok()?
    {
        return None;
    }
    for y in 0..h {
        for x in 0..w {
            base.alpha[((top + y) * base.width + left + x) as usize] =
                f32::from(pixels[((y * w + x) * 4 + 3) as usize]) / 255.;
        }
    }
    let mut textures = vec![base];
    for &level in levels {
        textures.push(textures.last()?.blur_pass(level)?);
    }
    let mut result = Vec::with_capacity(textures[0].alpha.len());
    for y in 0..padded.1 {
        let v = (f64::from(y) + 0.5) / f64::from(padded.1);
        for x in 0..padded.0 {
            let u = (f64::from(x) + 0.5) / f64::from(padded.0);
            let mut sum = 0.;
            for (texture, weight) in textures.iter().zip(weights) {
                if weight > 0. {
                    sum += texture.sample(u, v) * weight as f32;
                }
            }
            result.push((sum.clamp(0., 1.) * 255. + 0.5) as u8);
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Independent alpha-only C++ oracle of source Taps/blurPass/composite at
    // b7f50cfa, f32 sampling, -ffp-contract=off. Source parameters here are
    // 16x16 glyph, 8px ShadowContent margin + 6px auto padding, blurMax=6,
    // blur=.5, two levels 24x24 and 12x12. Golden samples and sums are from
    // an L-shaped alpha glyph with a separate translucent patch, not from
    // this implementation nor a rectangular replacement shadow.
    #[test]
    fn source_four_tap_alpha_oracle_at_four_device_scales() {
        let cases = [
            (1., [0, 4, 172, 188, 195, 171, 5, 0, 0, 2, 82, 4], 7422),
            (1.25, [0, 1, 163, 176, 213, 192, 5, 0, 0, 7, 81, 6], 11539),
            (1.5, [0, 2, 174, 198, 208, 188, 2, 0, 0, 10, 85, 7], 19085),
            (2., [0, 1, 173, 188, 203, 166, 2, 0, 0, 6, 80, 9], 30594),
        ];
        let positions = [
            (2, 2),
            (16, 16),
            (18, 18),
            (19, 21),
            (21, 24),
            (24, 24),
            (27, 27),
            (30, 30),
            (41, 41),
            (20, 28),
            (23, 19),
            (25, 20),
        ];
        let lod = (0.5_f64 * 6. / 64.).sqrt() * 1.2 - 0.2;
        let mut weights: [f64; 6] =
            std::array::from_fn(|i| (1. - (lod - (0.1 + 0.2 * i as f64)).abs() * 2.).clamp(0., 1.));
        let norm: f64 = weights.iter().sum();
        weights.iter_mut().for_each(|w| *w /= norm);
        for (scale, want, total) in cases {
            let to_device = |logical: i32| (f64::from(logical) * scale).round() as i32;
            let pad = to_device(44);
            let origin = to_device(14);
            let glyph = to_device(30) - origin;
            let mut rgba = Vec::new();
            for y in 0..glyph {
                for x in 0..glyph {
                    let lx = (f64::from(x) + 0.5) / scale;
                    let ly = (f64::from(y) + 0.5) / scale;
                    let alpha = if ((4. ..6.).contains(&lx) && (4. ..12.).contains(&ly))
                        || ((6. ..12.).contains(&lx) && (10. ..12.).contains(&ly))
                    {
                        255
                    } else if (8. ..10.).contains(&lx) && (4. ..6.).contains(&ly) {
                        128
                    } else {
                        0
                    };
                    rgba.extend([0, 0, 0, alpha]);
                }
            }
            let levels = [24, 12].map(|n| Level {
                device: (to_device(n), to_device(n)),
                logical: (f64::from(n), f64::from(n)),
            });
            let result = blur_alpha(
                (pad, pad),
                (origin, origin),
                (glyph, glyph),
                &rgba,
                &levels,
                weights,
            )
            .unwrap();
            for ((x, y), expected) in positions.into_iter().zip(want) {
                let actual = result[(to_device(y) * pad + to_device(x)) as usize];
                assert_eq!(actual, expected, "scale={scale} at {x},{y}");
            }
            assert_eq!(
                result.iter().map(|alpha| u32::from(*alpha)).sum::<u32>(),
                total,
                "scale={scale}"
            );
        }
    }
}

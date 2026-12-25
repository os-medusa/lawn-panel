// SPDX-License-Identifier: MIT
//! Source BarIcon silhouette geometry and the narrow GPUI image adapter for
//! its black alpha-only blur. This is not a rectangular BoxShadow or a
//! second backdrop renderer.
use super::shadow_mask::{Level, blur_alpha};
use gpui::{DevicePixels, RenderImage, SvgRenderer, SvgSize, size};
use lawn_toolkit::ui::blurred_copy::BlurredCopy;
use std::sync::Arc;

// b9331fea src/shell/menubar/bar_item.cpp: shadowBox, ShadowContent, BarIcon
// Original BlurredCopy(6, .5) and black-copy opacity=.25. The .5 is a blur
// level, not a positional offset; shadowBox itself is displaced down by 1.
pub(super) const OPACITY: f32 = 0.25;
const CONTENT_EXTRA: f64 = 16.;
const SHADOW_Y: f64 = 1.;
const BLUR_MAX: f64 = 6.;
const BLUR: f64 = 0.5;

#[derive(Debug)]
pub(super) struct Geometry {
    pub position: (f32, f32),
    pub logical_size: (f32, f32),
    pub padded: (i32, i32),
    pub origin: (i32, i32),
    pub glyph: (i32, i32),
    levels: Vec<Level>,
    weights: [f64; 6],
}

// Source anchorCentre: odd whole logical lengths center at the next integer.
fn centre(length: f64) -> f64 {
    if length as i32 % 2 != 0 {
        (length + 1.) / 2.
    } else {
        length / 2.
    }
}
impl Geometry {
    pub fn new(width: f32, height: f32, scale: f32) -> Option<Self> {
        // Keep the existing physical image limit for the padded shadow, not
        // just the foreground glyph. Reject invalid inputs before allocation.
        super::device_extent(width, height, scale)?;
        let (w, h, s) = (f64::from(width), f64::from(height), f64::from(scale));
        let (box_w, box_h) = (w + CONTENT_EXTRA, h + CONTENT_EXTRA);
        let effect = BlurredCopy::new(BLUR_MAX, BLUR);
        let sizes = effect.level_sizes(box_w, box_h, s);
        let &padded = sizes.first()?;
        if sizes
            .iter()
            .any(|&(w, h)| !(1..=512).contains(&w) || !(1..=512).contains(&h))
        {
            return None;
        }
        // The source draws the child's glyph centered in shadowBox, then
        // BlurredCopy translates that content by its 6px automatic padding.
        let (glyph_x, glyph_y) = (
            effect.blur_max + centre(box_w) - centre(w),
            effect.blur_max + centre(box_h) - centre(h),
        );
        let device = |logical: f64| (logical * s).round() as i32;
        let origin = (device(glyph_x), device(glyph_y));
        let glyph = (
            device(glyph_x + w) - origin.0,
            device(glyph_y + h) - origin.1,
        );
        if glyph.0 < 1 || glyph.1 < 1 {
            return None;
        }
        // The original blurPass offsets depend on the logical downsample
        // sizes, while the texture dimensions follow the shared model at scale.
        let padded_w = (box_w - 1e-6).ceil() + 2. * effect.blur_max;
        let padded_h = (box_h - 1e-6).ceil() + 2. * effect.blur_max;
        let mut logical = ((padded_w / 16.).ceil() * 8., (padded_h / 16.).ceil() * 8.);
        let levels = sizes[1..]
            .iter()
            .map(|&device| {
                let level = Level { device, logical };
                logical.0 /= 2.;
                logical.1 /= 2.;
                level
            })
            .collect();
        Some(Self {
            position: (
                (centre(w) - centre(box_w) - effect.blur_max) as f32,
                (centre(h) - centre(box_h) + SHADOW_Y - effect.blur_max) as f32,
            ),
            // Skia's source draws the cached image at its natural device size;
            // GPUI snaps the final bounds using the actual output origin.
            logical_size: (padded.0 as f32 / scale, padded.1 as f32 / scale),
            padded,
            origin,
            glyph,
            levels,
            weights: effect.weights(),
        })
    }
}

/// Render the actual source SVG at the child-view's snapped device dimensions,
/// then use its real alpha silhouette with the source blur kernel. GPUI's
/// RenderImage takes BGRA; black ink makes the RGB/BGR order immaterial.
pub(super) fn render(
    renderer: &SvgRenderer,
    bytes: &[u8],
    geometry: &Geometry,
) -> Option<Arc<RenderImage>> {
    let svg = renderer.parse_svg(bytes).ok()?;
    let source = renderer
        .render_parsed(
            &svg,
            SvgSize::ExactSize(size(
                DevicePixels(geometry.glyph.0),
                DevicePixels(geometry.glyph.1),
            )),
        )
        .ok()?;
    let alpha = blur_alpha(
        geometry.padded,
        geometry.origin,
        geometry.glyph,
        source.as_bytes(0)?,
        &geometry.levels,
        geometry.weights,
    )?;
    let mut bgra = Vec::with_capacity(alpha.len() * 4);
    for a in alpha {
        bgra.extend([0, 0, 0, a]);
    }
    let image =
        image::RgbaImage::from_raw(geometry.padded.0 as u32, geometry.padded.1 as u32, bgra)?;
    Some(Arc::new(RenderImage::new([image::Frame::new(image)])))
}

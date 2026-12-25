// SPDX-License-Identifier: MIT
//! Exact public Cutefish backdrop material requests on the Panel guest queue.
//! The Toolkit's pinned XML is byte-identical to the compositor's v1 schema;
//! GPUI alone owns the actual popup surface, role and buffer submission.
use super::{Blur, StatusArea, WireState};
use lawn_toolkit::ui::glass_material::GlassMaterial;
use wayland_client::{
    Proxy, QueueHandle,
    protocol::{wl_registry::WlRegistry, wl_surface::WlSurface},
};

/// A rounded body in actual popup-local logical coordinates. The client
/// paints its contents and a transparent body, never a second glass tint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PopupGlassSpec {
    pub area: StatusArea,
    pub radius: i32,
    pub material: GlassMaterial,
}

fn fixed(value: f64) -> Option<f64> {
    // Match libwayland's wl_fixed_from_double round-to-even semantics and
    // reject values that cannot actually be encoded in signed 24.8 wire form.
    let raw = (value * 256.).round_ties_even();
    (raw.is_finite() && raw >= f64::from(i32::MIN) && raw <= f64::from(i32::MAX))
        .then_some(raw / 256.)
}
impl PopupGlassSpec {
    /// Build the full, integral logical viewport actually painted by a
    /// rounded body. Never truncate a nonintegral/stale requested size or
    /// overflow a Wayland integer before targeting the native popup.
    pub fn full_viewport(
        width: f32,
        height: f32,
        radius: i32,
        material: GlassMaterial,
    ) -> Option<Self> {
        let dimension = |value: f32| {
            (value.is_finite()
                && value >= 1.
                && f64::from(value) <= f64::from(i32::MAX)
                && value.fract() == 0.)
                .then_some(value as i32)
        };
        Some(Self {
            area: StatusArea {
                x: 0,
                y: 0,
                width: dimension(width)?,
                height: dimension(height)?,
            },
            radius,
            material,
        })
    }

    /// GPUI may have a resize queued, but only its real configured extent
    /// can cover the exact full viewport the caller is about to paint.
    pub(super) fn matches_full_extent(&self, width: i32, height: i32) -> bool {
        self.area.x == 0
            && self.area.y == 0
            && self.area.width == width
            && self.area.height == height
            && self.area.fits(width, height)
    }

    fn valid(&self, width: i32, height: i32) -> bool {
        let m = self.material;
        let nonnegative = [
            m.blur_sigma,
            m.bevel,
            m.depth,
            m.profile,
            m.chroma,
            m.specular_intensity,
            m.shininess,
            m.sheen,
            m.ambient_occlusion,
            m.ambient_occlusion_radius,
            m.saturation,
            m.rim,
        ];
        let color = [m.tint_red, m.tint_green, m.tint_blue, m.tint_alpha];
        self.area.fits(width, height)
            && self.radius >= 0
            && nonnegative
                .iter()
                .all(|&value| value >= 0. && fixed(value).is_some())
            && color
                .iter()
                .all(|&value| (0.0..=1.0).contains(&value) && fixed(value).is_some())
            && m.ior >= 1.
            && fixed(m.ior).is_some()
            && fixed(m.displacement).is_some()
            && fixed(m.light_angle).is_some()
    }
}

#[derive(Default)]
pub(super) struct GlassEffects {
    binding: Option<(u32, Blur)>,
    // Only actual GPUI-owned popup proxies. A destroyed surface discards its
    // compositor state; prune expired local objects rather than retaining it.
    applied: Vec<(WlSurface, PopupGlassSpec)>,
}
impl GlassEffects {
    pub(super) fn available(&self) -> bool {
        self.binding.is_some()
    }
    pub(super) fn bind(
        &mut self,
        registry: &WlRegistry,
        name: u32,
        qh: &QueueHandle<WireState>,
    ) -> bool {
        if self.binding.is_some() {
            return false;
        }
        self.binding = Some((name, registry.bind(name, 1, qh, ())));
        true
    }
    pub(super) fn remove_global(&mut self, name: u32) -> bool {
        if self
            .binding
            .as_ref()
            .is_none_or(|(bound, _)| *bound != name)
        {
            return false;
        }
        self.retire();
        true
    }
    fn clear(&mut self, surface: &WlSurface) {
        let Some(index) = self.applied.iter().position(|(old, _)| old == surface) else {
            return;
        };
        self.applied.swap_remove(index);
        if let Some((_, blur)) = &self.binding
            && surface.is_alive()
        {
            blur.unset_glass(surface);
            blur.unset(surface);
        }
    }
    pub(super) fn clear_all(&mut self) {
        if let Some((_, blur)) = &self.binding {
            for (surface, _) in self
                .applied
                .drain(..)
                .filter(|(surface, _)| surface.is_alive())
            {
                blur.unset_glass(&surface);
                blur.unset(&surface);
            }
        } else {
            self.applied.clear();
        }
    }
    pub(super) fn retire(&mut self) {
        self.clear_all();
        if let Some((_, blur)) = self.binding.take() {
            blur.destroy();
        }
    }
    /// Send pending material on an already validated typed native popup.
    /// Returns true only for a successfully issued/unchanged active glass spec;
    /// the caller flushes and paints opaque whenever this returns false.
    pub(super) fn apply(
        &mut self,
        surface: &WlSurface,
        width: i32,
        height: i32,
        transparent: bool,
        spec: Option<PopupGlassSpec>,
    ) -> bool {
        self.applied.retain(|(surface, _)| surface.is_alive());
        let Some(spec) =
            spec.filter(|s| transparent && s.valid(width, height) && surface.is_alive())
        else {
            self.clear(surface);
            return false;
        };
        let Some((_, blur)) = &self.binding else {
            return false;
        };
        if self
            .applied
            .iter()
            .any(|(old, value)| old == surface && *value == spec)
        {
            return true;
        }
        let r = spec.area;
        let m = spec.material;
        // The validation above makes all encodings representable. Leave the
        // default source material as data; don't synthesize glass pixels.
        let f = |value| fixed(value).expect("validated wl_fixed material");
        blur.set(
            surface,
            r.x,
            r.y,
            r.width,
            r.height,
            spec.radius.min(r.width.min(r.height) / 2),
        );
        blur.set_glass_material(
            surface,
            f(m.blur_sigma),
            f(m.bevel),
            f(m.depth),
            f(m.ior),
            f(m.profile),
            f(m.displacement),
            f(m.chroma),
        );
        blur.set_glass_lighting(
            surface,
            f(m.light_angle),
            f(m.specular_intensity),
            f(m.shininess),
            f(m.sheen),
            f(m.ambient_occlusion),
            f(m.ambient_occlusion_radius),
        );
        blur.set_glass_tint(
            surface,
            f(m.tint_red),
            f(m.tint_green),
            f(m.tint_blue),
            f(m.tint_alpha),
        );
        blur.set_glass_saturation(surface, f(m.saturation));
        blur.set_glass_rim(surface, f(m.rim));
        blur.set_glass(surface);
        if let Some((_, old)) = self.applied.iter_mut().find(|(old, _)| old == surface) {
            *old = spec;
        } else {
            self.applied.push((surface.clone(), spec));
        }
        true
    }
}

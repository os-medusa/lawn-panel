// SPDX-License-Identifier: MIT
//! Native panel symbols using the original Cutefish assets and the shared
//! Framework/Toolkit Wi-Fi glyphs. No status is invented by this renderer.
use gpui::{
    AnyElement, DevicePixels, Hsla, ObjectFit, RenderImage, StyledImage, SvgRenderer, SvgSize, div,
    img, prelude::*, px, rgba, size, svg,
};
use std::{cell::RefCell, collections::HashMap, sync::Arc};

mod shadow;
mod shadow_mask;

// Exact b9331fea source files and internal symlinks, verified by Git blob ID.
// See assets/cutefish/NOTICE.md; the artwork retains its source licenses.
include!("../assets/cutefish/embedded.rs");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Volume {
    Muted,
    Low,
    Medium,
    High,
}
impl Volume {
    /// The original MenuBarWindow thresholds (volume expressed in percent).
    pub fn from_level(percent: u8, muted: bool) -> Self {
        if muted || percent == 0 {
            Self::Muted
        } else if percent <= 25 {
            Self::Low
        } else if percent <= 75 {
            Self::Medium
        } else {
            Self::High
        }
    }
    fn file(self) -> &'static str {
        match self {
            Self::Muted => "audio-volume-muted-symbolic.svg",
            Self::Low => "audio-volume-low-symbolic.svg",
            Self::Medium => "audio-volume-medium-symbolic.svg",
            Self::High => "audio-volume-high-symbolic.svg",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Network {
    Wired,
    Disabled,
    Hotspot,
    Signal(u8),
}
impl Network {
    fn glyph(self) -> Option<String> {
        match self {
            Self::Wired => None,
            Self::Disabled => Some("network-wireless-disabled".into()),
            Self::Hotspot => Some("network-wireless-hotspot".into()),
            Self::Signal(percent) => Some(lawn_clients::networkmanager::wifi::strength_icon(
                i32::from(percent),
            )),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerProfile {
    Balanced,
    Performance,
    PowerSaver,
}
impl PowerProfile {
    fn file(self) -> &'static str {
        match self {
            Self::Balanced => "power-profile-balanced.svg",
            Self::Performance => "power-profile-performance.svg",
            Self::PowerSaver => "power-profile-power-saver.svg",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Symbol {
    Volume(Volume),
    Network(Network),
    Battery {
        percent: u8,
        on_battery: bool,
        power_saver: bool,
    },
    Bluetooth {
        enabled: bool,
    },
    ControlCenter,
    Brightness,
    PowerProfile(PowerProfile),
    DarkMode,
    DoNotDisturb,
    Camera,
    Microphone,
    MediaCover,
    MediaPlay,
    MediaPause,
    MediaPrevious,
    MediaNext,
    RecordingStop,
}
impl Symbol {
    pub fn logical_size(self) -> (f32, f32) {
        (
            if matches!(self, Self::Battery { .. }) {
                22.
            } else {
                16.
            },
            16.,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    Bar,
    ControlCenter,
}
impl Scope {
    fn directory(self) -> &'static str {
        match self {
            Self::Bar => "menubar",
            Self::ControlCenter => "controlcenter",
        }
    }
}

fn battery_file(percent: u8, on_battery: bool, power_saver: bool) -> String {
    // Original Battery::iconSource: nearest 10%, including boundary 95=>100.
    let range = if percent >= 95 {
        100
    } else if percent >= 5 {
        (percent + 5) / 10 * 10
    } else {
        0
    };
    format!(
        "battery-level-{range}{}{}-symbolic.svg",
        if on_battery { "" } else { "-charging" },
        if power_saver && range > 0 {
            "-saver"
        } else {
            ""
        },
    )
}

fn asset_path(icon: Symbol, scope: Scope, light_contents: bool) -> Option<String> {
    use Symbol::*;
    let variant = if light_contents { "dark" } else { "light" };
    let component = scope.directory();
    let file = match icon {
        Volume(v) => v.file(),
        Network(self::Network::Wired) => "network-wired-symbolic.svg",
        Network(_) => return None,
        Battery {
            percent,
            on_battery,
            power_saver,
        } => {
            // Battery art is intentionally the original 22x16 menubar asset,
            // even if used in a detail view. There is no controlcenter variant.
            return Some(format!(
                "menubar/{variant}/{}",
                battery_file(percent, on_battery, power_saver)
            ));
        }
        Bluetooth { enabled } => {
            if enabled || scope == Scope::ControlCenter {
                "bluetooth-symbolic.svg"
            } else {
                "bluetooth-disabled-symbolic.svg"
            }
        }
        ControlCenter => return Some(format!("menubar/{variant}/control.svg")),
        Brightness => "brightness.svg",
        PowerProfile(profile) => return Some(format!("{component}/{}", profile.file())),
        DarkMode => "dark-mode.svg",
        DoNotDisturb => "do-not-disturb.svg",
        Camera => "camera.svg",
        Microphone => "microphone.svg",
        MediaCover => "media-cover.svg",
        MediaPlay => "media-playback-start-symbolic.svg",
        MediaPause => "media-playback-pause-symbolic.svg",
        MediaPrevious => "media-skip-backward-symbolic.svg",
        MediaNext => "media-skip-forward-symbolic.svg",
        RecordingStop => return Some("menubar/recording-stop.svg".into()),
    };
    Some(format!("{component}/{variant}/{file}"))
}

fn lookup(path: &str) -> Option<(&'static str, &'static [u8])> {
    SOURCE_ASSETS
        .binary_search_by(|(name, _)| name.cmp(&path))
        .ok()
        .map(|index| SOURCE_ASSETS[index])
}

const MAX_CACHED_IMAGES: usize = 256;
const MAX_DEVICE_SIDE: f32 = 512.;
type CacheKey = (&'static str, i32, i32);
#[derive(PartialEq, Eq, Hash)]
enum ShadowSource {
    Original(&'static str),
    // A Toolkit glyph can be registered by name at runtime; keep the actual
    // SVG identity, not a name that could now denote a different silhouette.
    Glyph(Box<[u8]>),
}
#[derive(PartialEq, Eq, Hash)]
struct ShadowKey {
    source: ShadowSource,
    width: u32,
    height: u32,
    scale: u32,
}
#[derive(Default)]
struct ArtCache {
    renderer: Option<SvgRenderer>,
    images: HashMap<CacheKey, Arc<RenderImage>>,
    shadows: HashMap<ShadowKey, Arc<RenderImage>>,
}
impl ArtCache {
    fn make_room(&mut self) {
        // One combined limit, not a second independent 256-image cache.
        if self.images.len() + self.shadows.len() >= MAX_CACHED_IMAGES {
            self.images.clear();
            self.shadows.clear();
        }
    }
}
thread_local! {
    static ART: RefCell<ArtCache> = RefCell::new(ArtCache::default());
}

fn device_extent(width: f32, height: f32, scale: f32) -> Option<(i32, i32)> {
    if !width.is_finite()
        || !height.is_finite()
        || !scale.is_finite()
        || width <= 0.
        || height <= 0.
        || scale <= 0.
    {
        return None;
    }
    let w = (width * scale).round();
    let h = (height * scale).round();
    if w < 1. || h < 1. || w > MAX_DEVICE_SIDE || h > MAX_DEVICE_SIDE {
        return None;
    }
    Some((w as i32, h as i32))
}

fn raster(art: (&'static str, &'static [u8]), device: (i32, i32)) -> Option<Arc<RenderImage>> {
    ART.with(|cache| {
        let mut cache = cache.borrow_mut();
        let key = (art.0, device.0, device.1);
        if let Some(old) = cache.images.get(&key) {
            return Some(old.clone());
        }
        let renderer = cache
            .renderer
            .get_or_insert_with(|| SvgRenderer::new(Arc::new(())));
        let parsed = renderer.parse_svg(art.1).ok()?;
        // GPUI's actual color SVG renderer, not the monochrome SVG element's
        // alpha mask. This preserves the original battery's colored charging/
        // saver artwork and translucent layers at the target device size.
        let image = renderer
            .render_parsed(
                &parsed,
                SvgSize::ExactSize(size(DevicePixels(device.0), DevicePixels(device.1))),
            )
            .ok()?;
        cache.make_room();
        cache.images.insert(key, image.clone());
        Some(image)
    })
}

fn cached_shadow(
    source: ShadowSource,
    bytes: &[u8],
    width: f32,
    height: f32,
    scale: f32,
    geometry: &shadow::Geometry,
) -> Option<Arc<RenderImage>> {
    ART.with(|cache| {
        let mut cache = cache.borrow_mut();
        let key = ShadowKey {
            source,
            width: width.to_bits(),
            height: height.to_bits(),
            scale: scale.to_bits(),
        };
        if let Some(old) = cache.shadows.get(&key) {
            return Some(old.clone());
        }
        let renderer = cache
            .renderer
            .get_or_insert_with(|| SvgRenderer::new(Arc::new(())));
        let image = shadow::render(renderer, bytes, geometry)?;
        cache.make_room();
        cache.shadows.insert(key, image.clone());
        Some(image)
    })
}

fn light_symbol_shadow(
    icon: Symbol,
    scale: f32,
    width: f32,
    height: f32,
) -> Option<(shadow::Geometry, Arc<RenderImage>)> {
    let geometry = shadow::Geometry::new(width, height, scale)?;
    let image = if let Symbol::Network(network) = icon
        && network != Network::Wired
    {
        let name = network.glyph()?;
        lawn_toolkit::ui::icon::with_glyph_data(&name, f64::from(height), |bytes| {
            // Toolkit's built-in glyphs are tiny; bound any registered
            // replacement before copying it into the shadow cache key.
            if bytes.len() > 128 * 1024 {
                return None;
            }
            cached_shadow(
                ShadowSource::Glyph(bytes.into()),
                bytes,
                width,
                height,
                scale,
                &geometry,
            )
        })??
    } else {
        let (path, bytes) = lookup(&asset_path(icon, Scope::Bar, true)?)?;
        cached_shadow(
            ShadowSource::Original(path),
            bytes,
            width,
            height,
            scale,
            &geometry,
        )?
    };
    Some((geometry, image))
}

fn empty(width: f32, height: f32) -> AnyElement {
    div()
        .w(px(width))
        .h(px(height))
        .flex_shrink_0()
        .into_any_element()
}

fn ink(scope: Scope, light_contents: bool) -> Hsla {
    if light_contents {
        rgba(0xffffffff).into()
    } else if scope == Scope::Bar {
        rgba(0x000000d9).into()
    } else {
        rgba(0x383838ff).into()
    }
}

fn wireless_glyph(icon: Symbol, color: Hsla, width: f32, height: f32) -> Option<AnyElement> {
    let Symbol::Network(network) = icon else {
        return None;
    };
    let name = network.glyph()?;
    // Reuse the exact pinned Toolkit built-in monochrome symbols, including
    // the original low-strength translucent rings and source strength steps.
    lawn_toolkit::ui::icon::with_glyph_data(&name, f64::from(height), |bytes| {
        svg()
            .data(bytes)
            .w(px(width))
            .h(px(height))
            .text_color(color)
            .flex_shrink_0()
            .into_any_element()
    })
}

fn tinted_asset(
    icon: Symbol,
    scope: Scope,
    light_contents: bool,
    color: Hsla,
    width: f32,
    height: f32,
) -> AnyElement {
    if let Some(glyph) = wireless_glyph(icon, color, width, height) {
        return glyph;
    }
    // Never flatten a multicolor battery into a monochrome mask.
    if matches!(icon, Symbol::Battery { .. }) {
        return empty(width, height);
    }
    asset_path(icon, scope, light_contents)
        .as_deref()
        .and_then(lookup)
        .map(|(_, bytes)| {
            svg()
                .data(bytes)
                .w(px(width))
                .h(px(height))
                .text_color(color)
                .flex_shrink_0()
                .into_any_element()
        })
        .unwrap_or_else(|| empty(width, height))
}

fn art(
    icon: Symbol,
    scope: Scope,
    light_contents: bool,
    scale: f32,
    width: f32,
    height: f32,
) -> AnyElement {
    let color = ink(scope, light_contents);
    if let Symbol::Network(network) = icon
        && network != Network::Wired
    {
        return wireless_glyph(icon, color, width, height).unwrap_or_else(|| empty(width, height));
    }
    if matches!(icon, Symbol::RecordingStop | Symbol::PowerProfile(_)) {
        // The original mono action artwork uses the current foreground tint.
        return tinted_asset(icon, scope, light_contents, color, width, height);
    }
    let requested = asset_path(icon, scope, light_contents)
        .as_deref()
        .and_then(lookup);
    let Some(image) =
        requested.and_then(|source| raster(source, device_extent(width, height, scale)?))
    else {
        return empty(width, height);
    };
    // Original BarIcon multiplies the non-tinted artwork's alpha by the
    // foreground alpha (217/255 on light wallpaper). Detail panels do not.
    let opacity = if scope == Scope::Bar && !light_contents {
        217. / 255.
    } else {
        1.
    };
    img(image)
        .w(px(width))
        .h(px(height))
        .flex_shrink_0()
        .object_fit(ObjectFit::Contain)
        .opacity(opacity)
        .into_any_element()
}

/// Native top-strip icon using source dimensions and computed compositor
/// foreground polarity. `scale_factor` is the actual GPUI window scale.
pub fn symbol(icon: Symbol, light_contents: bool, scale_factor: f32) -> AnyElement {
    let (width, height) = icon.logical_size();
    symbol_sized(icon, light_contents, scale_factor, width, height)
}

pub fn symbol_sized(
    icon: Symbol,
    light_contents: bool,
    scale_factor: f32,
    width: f32,
    height: f32,
) -> AnyElement {
    let face = art(
        icon,
        Scope::Bar,
        light_contents,
        scale_factor,
        width,
        height,
    );
    // Source BarIcon::updateLook only enables the black silhouette for light
    // contents. The absolute shadow is outside the glyph's layout extent.
    if !light_contents {
        return face;
    }
    let Some((geometry, image)) = light_symbol_shadow(icon, scale_factor, width, height) else {
        return face;
    };
    div()
        .relative()
        .w(px(width))
        .h(px(height))
        .flex_shrink_0()
        .child(
            img(image)
                .absolute()
                .left(px(geometry.position.0))
                .top(px(geometry.position.1))
                .w(px(geometry.logical_size.0))
                .h(px(geometry.logical_size.1))
                .object_fit(ObjectFit::Contain)
                .opacity(shadow::OPACITY),
        )
        .child(face)
        .into_any_element()
}

/// Detail/control-center art uses the source controlcenter variants (not the
/// differently stroked menubar originals), with actual caller geometry.
pub fn control_symbol(
    icon: Symbol,
    light_contents: bool,
    scale_factor: f32,
    width: f32,
    height: f32,
) -> AnyElement {
    art(
        icon,
        Scope::ControlCenter,
        light_contents,
        scale_factor,
        width,
        height,
    )
}

/// Source monochrome artwork for an explicitly tinted control tile glyph.
/// For color battery art, use `control_symbol` instead.
pub fn control_glyph(icon: Symbol, color: impl Into<Hsla>, width: f32, height: f32) -> AnyElement {
    control_glyph_with_polarity(icon, true, color, width, height)
}

pub fn control_glyph_with_polarity(
    icon: Symbol,
    light_contents: bool,
    color: impl Into<Hsla>,
    width: f32,
    height: f32,
) -> AnyElement {
    tinted_asset(
        icon,
        Scope::ControlCenter,
        light_contents,
        color.into(),
        width,
        height,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_source_volume_battery_and_control_variants() {
        assert_eq!(Volume::from_level(0, false), Volume::Muted);
        assert_eq!(Volume::from_level(25, false), Volume::Low);
        assert_eq!(Volume::from_level(26, false), Volume::Medium);
        assert_eq!(Volume::from_level(75, false), Volume::Medium);
        assert_eq!(Volume::from_level(76, false), Volume::High);
        assert_eq!(Volume::from_level(100, true), Volume::Muted);
        assert_eq!(battery_file(4, true, true), "battery-level-0-symbolic.svg");
        assert_eq!(
            battery_file(5, false, true),
            "battery-level-10-charging-saver-symbolic.svg"
        );
        assert_eq!(
            battery_file(94, true, false),
            "battery-level-90-symbolic.svg"
        );
        assert_eq!(
            battery_file(95, true, false),
            "battery-level-100-symbolic.svg"
        );
        for percent in 0..=100 {
            for on_battery in [true, false] {
                for power_saver in [true, false] {
                    let icon = Symbol::Battery {
                        percent,
                        on_battery,
                        power_saver,
                    };
                    assert_eq!(icon.logical_size(), (22., 16.));
                    for light in [true, false] {
                        assert!(lookup(&asset_path(icon, Scope::Bar, light).unwrap()).is_some());
                    }
                }
            }
        }
        let icon = Symbol::Volume(Volume::High);
        let bar = lookup(&asset_path(icon, Scope::Bar, false).unwrap()).unwrap();
        let center = lookup(&asset_path(icon, Scope::ControlCenter, false).unwrap()).unwrap();
        assert_ne!(
            bar.1, center.1,
            "controlcenter light artwork has its own source stroke geometry"
        );
        for network in [
            Network::Disabled,
            Network::Hotspot,
            Network::Signal(0),
            Network::Signal(33),
            Network::Signal(66),
            Network::Signal(100),
        ] {
            let name = network.glyph().unwrap();
            assert!(lawn_toolkit::ui::icon::with_glyph_data(&name, 16., |_| true).unwrap_or(false));
        }
    }

    #[test]
    fn original_asset_table_renders_actual_nonempty_pixels() {
        assert_eq!(SOURCE_ASSETS.len(), 168);
        for pair in SOURCE_ASSETS.windows(2) {
            assert!(pair[0].0 < pair[1].0);
        }
        for &asset in SOURCE_ASSETS {
            let image = raster(asset, (24, 24))
                .unwrap_or_else(|| panic!("original SVG failed to render: {}", asset.0));
            assert!(
                image
                    .as_bytes(0)
                    .unwrap()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|pixel| pixel[3] != 0),
                "original SVG rendered no visible pixels: {}",
                asset.0
            );
        }
    }

    #[test]
    fn light_symbol_shadows_use_source_padded_geometry_and_real_alpha() {
        for scale in [1., 1.25, 1.5, 2.] {
            let volume = Symbol::Volume(Volume::High);
            let (geometry, shadow) = light_symbol_shadow(volume, scale, 16., 16.).unwrap();
            let padded = (44.0_f32 * scale).round() as i32;
            assert_eq!(geometry.padded, (padded, padded));
            assert_eq!(geometry.position, (-14., -13.));
            assert_eq!(
                shadow.size(0),
                size(DevicePixels(padded), DevicePixels(padded))
            );
            let bits = shadow.as_bytes(0).unwrap();
            let pixels = bits.as_chunks::<4>().0;
            assert_eq!(pixels[0], [0, 0, 0, 0]);
            assert!(pixels.iter().all(|rgba| rgba[0..3] == [0, 0, 0]));
            assert!(pixels.iter().any(|rgba| rgba[3] > 0));
            let outside_glyph = pixels.iter().enumerate().any(|(index, rgba)| {
                let x = index as i32 % padded;
                let y = index as i32 / padded;
                rgba[3] != 0
                    && (x < geometry.origin.0
                        || y < geometry.origin.1
                        || x >= geometry.origin.0 + geometry.glyph.0
                        || y >= geometry.origin.1 + geometry.glyph.1)
            });
            assert!(
                outside_glyph,
                "shadow at scale {scale} must extend past the source glyph"
            );
            let (_, same) = light_symbol_shadow(volume, scale, 16., 16.).unwrap();
            assert!(Arc::ptr_eq(&shadow, &same));
            let (_, other) =
                light_symbol_shadow(Symbol::Bluetooth { enabled: true }, scale, 16., 16.).unwrap();
            assert_ne!(
                shadow.as_bytes(0),
                other.as_bytes(0),
                "same rectangle, different real silhouettes"
            );
            let (_, wireless) =
                light_symbol_shadow(Symbol::Network(Network::Signal(66)), scale, 16., 16.).unwrap();
            assert_ne!(shadow.as_bytes(0), wireless.as_bytes(0));
        }
        let battery = shadow::Geometry::new(22., 16., 1.25).unwrap();
        assert_eq!(battery.padded, (63, 55));
        assert_eq!(battery.glyph, (27, 20));
        assert_eq!(battery.position, (-14., -13.));
        assert!(shadow::Geometry::new(512., 16., 1.).is_none());
        ART.with(|cache| {
            let cache = cache.borrow();
            assert!(cache.images.len() + cache.shadows.len() <= MAX_CACHED_IMAGES);
        });
    }

    #[test]
    fn native_svg_renderer_preserves_color_at_fractional_device_size_and_cache() {
        let key = "menubar/dark/battery-level-50-charging-saver-symbolic.svg";
        let art = lookup(key).unwrap();
        let extent = device_extent(22., 16., 1.25).unwrap();
        assert_eq!(extent, (28, 20));
        let image = raster(art, extent).unwrap();
        assert_eq!(image.size(0), size(DevicePixels(28), DevicePixels(20)));
        let bits = image.as_bytes(0).unwrap();
        assert!(bits.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 200));
        assert!(
            bits.as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] > 200 && pixel[2] > pixel[0].saturating_add(64)),
            "gold saver artwork must not be collapsed into a grayscale mask"
        );
        assert!(Arc::ptr_eq(&image, &raster(art, extent).unwrap()));
        assert!(device_extent(22., 16., f32::NAN).is_none());
        assert!(device_extent(22., 16., 1000.).is_none());
    }
}

// SPDX-FileCopyrightText: 2026 Reion Wong <reionwong@gmail.com>
// SPDX-License-Identifier: BSD-3-Clause
//! Source MenuBarWindow/BarItem geometry and source settings projection.
//! Reference: os-medusa/cutefish-compositor b9331fe, shell/menubar.
//! The independent GPUI client uses these same logical-pixel contracts.
use crate::Palette;

pub const ICON_SIZE: f32 = 16.;
pub const BATTERY_WIDTH: f32 = 22.;
pub const TRAY_WIDTH: f32 = 40.;
pub const USER_WIDTH: f32 = 46.;
pub const ITEM_PAD: f32 = 12.;
pub const CLOCK_RIGHT_PAD: f32 = 18.;
pub const CONTENT_GAP: f32 = 6.;
pub const PLATE_INSET: f32 = 3.;
pub const PLATE_Y: f32 = 4.;
// Source BarLabel declares 10pt. The source TextContext/Toolkit Label
// rounds to hundredths and then to integral logical display pixels before
// shaping; the fractional output scale is applied later by the renderer.
pub const FONT_PX: f32 = 10. * 4. / 3.;
pub fn display_font_px() -> f32 {
    ((((f64::from(FONT_PX) * 100. + 0.5).floor()) / 100.).round()) as f32
}
pub const POPUP_GAP: f32 = 6.;

/// All source widths are logical pixels. The compositor/GPU scales them.
pub fn status_width(content: f32) -> f32 {
    content + ITEM_PAD * 2.
}
/// Source StatusIcon retains its inter-child gap even when the keyboard
/// layout glyph has zero width; its real label occupies content+6.
pub fn keyboard_width(content: f32) -> f32 {
    status_width(content) + CONTENT_GAP
}
pub fn clock_width(content: f32) -> f32 {
    content + ITEM_PAD + CLOCK_RIGHT_PAD
}
/// Source BarItem::plateWidth: parity-align checked plate and native glyph
/// in physical pixels, then center that width in the logical slot.
pub fn plate_inset_delta(available: f32, glyph_width: f32, scale: f32) -> f32 {
    let scale = scale.max(1.);
    let mut pixels = (available * scale).round();
    if glyph_width > 0. && ((pixels - (glyph_width * scale).round()) % 2.).abs() > f32::EPSILON {
        pixels -= 1.;
    }
    (available - pixels / scale) / 2.
}

/// Exact foreground policy and already-authoritative backdrop pixels. A
/// fallback does not infer a maximized window or sample wallpaper itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    Flat(u32),
    Gradient(u32),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Appearance {
    /// Straight RGBA (RRGGBBAA) for the GPUI paint API.
    pub fill: Fill,
    pub light_contents: bool,
    pub maximized: bool,
    pub blur_allowed: bool,
}
impl Appearance {
    /// Source opaque accessibility fallback, used when no compositor state is
    /// available (also for an ordinary standalone preview).
    pub const fn fallback(palette: Palette) -> Self {
        match palette {
            Palette::Light => Self {
                fill: Fill::Flat(0xdadadaff),
                light_contents: false,
                maximized: false,
                blur_allowed: false,
            },
            Palette::Dark => Self {
                fill: Fill::Flat(0x202020ff),
                light_contents: true,
                maximized: false,
                blur_allowed: false,
            },
        }
    }
    pub const fn foreground(self) -> u32 {
        if self.light_contents {
            0xffffffff
        } else {
            0x000000d9
        }
    }
    pub const fn menu_foreground(self) -> u32 {
        if self.light_contents {
            0xffffffff
        } else {
            0x000000ff
        }
    }
    pub const fn checked_plate(self) -> u32 {
        if self.light_contents {
            0xffffff33
        } else {
            0x0000001a
        }
    }
    /// Convert straight compositor AARRGGBB to GPUI's RRGGBBAA.
    pub const fn argb_to_rgba(v: u32) -> u32 {
        v.rotate_left(8)
    }
    pub const fn opaque(self) -> bool {
        matches!(self.fill,Fill::Flat(rgba) if rgba & 0xff == 0xff)
    }
    /// Uniform, gradient, and maximized paints are mutually exclusive.
    pub const fn from_compositor(
        fill_argb: u32,
        gradient: Option<u32>,
        light_contents: bool,
        maximized: bool,
        blur_allowed: bool,
    ) -> Self {
        if maximized {
            return Self {
                fill: Fill::Flat(0x000000ff),
                light_contents: true,
                maximized: true,
                blur_allowed: false,
            };
        }
        Self {
            fill: match gradient {
                Some(c) => Fill::Gradient(Self::argb_to_rgba(c)),
                None => Fill::Flat(Self::argb_to_rgba(fill_argb)),
            },
            light_contents,
            maximized: false,
            blur_allowed,
        }
    }
}

/// The first/last physical pixel centers are the source gradient stops.
pub fn gradient_stops(scale_factor: f32, height: f32) -> (f32, f32) {
    let pixels = (scale_factor.max(1.) * height.max(1.)).max(1.);
    let half = (0.5 / pixels).min(0.5);
    (half, 1. - half)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preferences {
    pub show_wifi: bool,
    pub show_battery: bool,
    pub show_sound: bool,
    pub show_bluetooth: bool,
    pub battery_percentage: bool,
    pub clock_date: bool,
    pub clock_seconds: bool,
    pub time_locale: String,
    pub twenty_four_hour: bool,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            show_wifi: true,
            show_battery: true,
            show_sound: true,
            show_bluetooth: false,
            battery_percentage: false,
            clock_date: true,
            clock_seconds: false,
            time_locale: String::new(),
            twenty_four_hour: true,
        }
    }
}
#[cfg(feature = "desktop")]
impl Preferences {
    /// The actual desktop preferences used by original MenuBar (and by the
    /// compositor's appearance owner). Read only until an explicit settings
    /// setter is requested; do not create a duplicate configuration store.
    pub fn read(shell: &std::path::Path, services: &std::path::Path) -> Self {
        use lawn_toolkit::base::{
            locale::{Locale, RegionalPreferences},
            settings::Settings,
        };
        let shell = Settings::new(shell);
        let system = Settings::new(services);
        let language = system.string_value("Language/language", &Locale::system_language());
        let mut regional = RegionalPreferences::read(services);
        if regional.region.is_empty() {
            regional.region = Locale::system_region();
        }
        let locale = Locale::regional(&language, &regional);
        Self {
            show_wifi: shell.bool_value("MenuBar/ShowWiFi", true),
            show_battery: shell.bool_value("MenuBar/ShowBattery", true),
            show_sound: shell.bool_value("MenuBar/ShowSound", true),
            show_bluetooth: shell.bool_value("MenuBar/ShowBluetooth", false),
            battery_percentage: shell.bool_value("MenuBar/BatteryPercentage", false),
            clock_date: shell.bool_value("MenuBar/ShowClockDate", true),
            clock_seconds: shell.bool_value("MenuBar/ShowClockSeconds", false),
            time_locale: locale.formats_id(),
            twenty_four_hour: locale.uses_twenty_four_hour_time(),
        }
    }
    pub fn clock_pattern(&self) -> String {
        crate::clock_format::pattern_with_options(
            &self.time_locale,
            self.twenty_four_hour,
            self.clock_date,
            self.clock_seconds,
        )
    }
    pub fn format_clock(&self, value: &jiff::ZonedDateTime, pattern: &str) -> String {
        use lawn_toolkit::base::locale::{CalendarDate, ClockTime, DateTime, Locale};
        let locale = if self.time_locale.is_empty() {
            Locale::system()
        } else {
            Locale::new(&self.time_locale)
        };
        let date_time = DateTime::utc(
            CalendarDate {
                year: i32::from(value.year()),
                month: i32::from(value.month()),
                day: i32::from(value.day()),
            },
            ClockTime {
                hour: i32::from(value.hour()),
                minute: i32::from(value.minute()),
                second: i32::from(value.second()),
                millisecond: 0,
            },
        );
        locale.format_date_time_pattern(&date_time, pattern)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bar_text_uses_source_label_display_size() {
        assert_eq!(display_font_px(), 13.);
        #[cfg(feature = "desktop")]
        {
            use lawn_toolkit::ui::{label::Label, theme::Theme};
            let mut label = Label::default();
            label.set_font_size(f64::from(FONT_PX));
            assert_eq!(
                f64::from(display_font_px()),
                label.pixel_size(&Theme::default())
            );
        }
    }
    #[test]
    fn source_dimensions_and_checked_plates() {
        assert_eq!(status_width(ICON_SIZE), 40.);
        assert_eq!(status_width(BATTERY_WIDTH), 46.);
        assert_eq!(clock_width(10.), 40.);
        assert_eq!(keyboard_width(17.), 47.);
        assert_eq!(40. - 2. * PLATE_INSET, 34.);
        assert_eq!(plate_inset_delta(34., 16., 1.), 0.);
        assert!((plate_inset_delta(34., 16., 1.5) - 1. / 3.).abs() < 1e-5);
        assert_eq!(plate_inset_delta(34., 16., 2.), 0.);
        assert_eq!(32. - 2. * PLATE_Y, 24.);
        assert_eq!(
            Appearance::fallback(Palette::Light).foreground(),
            0x000000d9
        );
        assert_eq!(
            Appearance::fallback(Palette::Dark).checked_plate(),
            0xffffff33
        );
    }
    #[test]
    fn native_paint_premises_and_gradient_endpoints() {
        let gradient =
            Appearance::from_compositor(0x80f6f6f6, Some(0x80f6f6f6), false, false, true);
        assert_eq!(gradient.fill, Fill::Gradient(0xf6f6f680));
        assert!(!gradient.opaque());
        let maximized =
            Appearance::from_compositor(0x80f6f6f6, Some(0x80f6f6f6), false, true, true);
        assert_eq!(maximized.fill, Fill::Flat(0x000000ff));
        assert!(maximized.opaque() && maximized.light_contents && !maximized.blur_allowed);
        for scale in [1., 1.5, 2.] {
            let (a, b) = gradient_stops(scale, 32.);
            assert_eq!(a, 0.5 / (scale * 32.));
            assert_eq!(b, 1. - a);
        }
    }
    #[test]
    fn source_visibility_defaults_do_not_show_unavailable_status() {
        let p = Preferences::default();
        assert!(
            p.show_wifi
                && p.show_battery
                && p.show_sound
                && !p.show_bluetooth
                && !p.battery_percentage
                && p.clock_date
                && !p.clock_seconds
        );
    }
    #[cfg(feature = "desktop")]
    #[test]
    fn source_localized_clock_skeleton() {
        let p = Preferences {
            time_locale: "en_US".into(),
            twenty_four_hour: true,
            ..Default::default()
        };
        let z: jiff::ZonedDateTime = "2026-12-25T09:03:00+05:00[Asia/Yekaterinburg]"
            .parse()
            .unwrap();
        let label = p.format_clock(&z, &p.clock_pattern());
        assert_eq!(label, "Fri Dec 25  09:03");
    }
}

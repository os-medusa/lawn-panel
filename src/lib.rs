// SPDX-License-Identifier: MIT
//! Platform-independent clock and presentation policy for Lawn Panel.
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(feature = "audio")]
mod audio;
#[cfg(feature = "desktop")]
pub mod media;
#[cfg(feature = "desktop")]
pub mod services;

pub mod bar;
pub mod calendar_model;
#[cfg(feature = "desktop")]
mod clock_format;
#[cfg(feature = "compositor-protocols")]
pub mod compositor_protocols;
#[cfg(feature = "desktop")]
mod native_icu;
#[cfg(feature = "tray")]
pub mod notifications;
#[cfg(feature = "gui")]
pub mod panel_strip;
pub mod settings;
#[cfg(all(feature = "gui", feature = "desktop"))]
pub mod symbols;
#[cfg(feature = "tray")]
pub mod tray;

pub const APP_ID: &str = "ru.medusium.lawn.Panel";
pub const HEIGHT: u32 = 32;
/// A zero width lets layer-shell choose the width from opposite anchors.
/// GPUI Fast 0.1.24 keeps non-zero requested axes fixed.
pub fn requested_size(native: bool) -> (u32, u32) {
    (if native { 0 } else { 900 }, HEIGHT)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemePreference {
    #[default]
    FollowSystem,
    Light,
    Dark,
}
impl ThemePreference {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "system" => Some(Self::FollowSystem),
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }
    pub fn resolve(self, system: Palette) -> Palette {
        match self {
            Self::FollowSystem => system,
            Self::Light => Palette::Light,
            Self::Dark => Palette::Dark,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Palette {
    Light,
    Dark,
}

/// Neutral opaque colors when no trusted compositor appearance signal exists.
/// Wallpaper gradient, contrast and maximized-window backdrop are compositor
/// decisions, not guesswork based on the panel's own window state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colors {
    pub background: u32,
    pub foreground: u32,
    pub secondary: u32,
    pub hover: u32,
}
impl Palette {
    pub fn colors(self) -> Colors {
        #[cfg(feature = "desktop")]
        {
            use lawn_toolkit::ui::theme::Theme;
            let t = if self == Self::Dark {
                Theme::dark()
            } else {
                Theme::light()
            };
            Colors {
                background: t.background.argb() & 0xffffff,
                foreground: t.text.argb() & 0xffffff,
                secondary: t.disabled_text.argb() & 0xffffff,
                hover: t.alternate_background.argb() & 0xffffff,
            }
        }
        #[cfg(not(feature = "desktop"))]
        match self {
            Self::Light => Colors {
                background: 0xf5f6f7,
                foreground: 0x19222d,
                secondary: 0x556575,
                hover: 0xdce1e6,
            },
            Self::Dark => Colors {
                background: 0x171b22,
                foreground: 0xf5f6f7,
                secondary: 0xa1afbe,
                hover: 0x35404c,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clock {
    pub time: String,
    pub date: String,
}
impl Clock {
    pub fn local_now() -> Self {
        Self::from_zoned(&jiff::ZonedDateTime::now())
    }
    pub fn from_zoned(value: &jiff::ZonedDateTime) -> Self {
        Self {
            time: format!("{:02}:{:02}", value.hour(), value.minute()),
            date: format!(
                "{:04}-{:02}-{:02}",
                value.year(),
                value.month(),
                value.day()
            ),
        }
    }
    pub fn label(&self, date: bool) -> String {
        if date {
            format!("{}  {}", self.date, self.time)
        } else {
            self.time.clone()
        }
    }
}

/// Wait for the next wall-clock minute boundary. The UI takes one fresh
/// wall-clock sample on expiry and recomputes; no fixed-rate drift or FPS loop.
pub fn until_next_minute(now: SystemTime) -> Duration {
    until_next_tick(now, false)
}
/// Source clock only wakes on the next actual requested second or minute.
pub fn until_next_tick(now: SystemTime, seconds: bool) -> Duration {
    let period: i128 = if seconds {
        1_000_000_000
    } else {
        60_000_000_000
    };
    let nanos = match now.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_nanos() as i128,
        Err(e) => -(e.duration().as_nanos() as i128),
    };
    Duration::from_nanos((period - nanos.rem_euclid(period)) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_uses_zoned_local_date_instead_of_utc() {
        let local: jiff::ZonedDateTime = "2026-12-25T00:03:59+05:00[Asia/Yekaterinburg]"
            .parse()
            .unwrap();
        let clock = Clock::from_zoned(&local);
        assert_eq!(clock.time, "00:03");
        assert_eq!(clock.date, "2026-12-25");
        assert_eq!(clock.label(true), "2026-12-25  00:03");
        assert_eq!(clock.label(false), "00:03");
    }

    #[test]
    fn dst_transition_is_based_on_zone_not_fixed_offset() {
        let before: jiff::ZonedDateTime = "2026-03-08T01:59:59-05:00[America/New_York]"
            .parse()
            .unwrap();
        let after: jiff::ZonedDateTime = "2026-03-08T03:00:00-04:00[America/New_York]"
            .parse()
            .unwrap();
        assert_eq!(Clock::from_zoned(&before).time, "01:59");
        assert_eq!(Clock::from_zoned(&after).time, "03:00");
    }

    #[test]
    fn schedule_does_not_drift_and_never_busy_loops() {
        assert_eq!(until_next_minute(UNIX_EPOCH), Duration::from_secs(60));
        assert_eq!(
            until_next_minute(UNIX_EPOCH + Duration::from_secs(61)),
            Duration::from_secs(59)
        );
        assert_eq!(
            until_next_minute(UNIX_EPOCH + Duration::from_millis(119_999)),
            Duration::from_millis(1)
        );
        assert_eq!(
            until_next_minute(UNIX_EPOCH + Duration::from_secs(120)),
            Duration::from_secs(60)
        );
        // Clock correction / delay missed a boundary; compute from actual time.
        assert_eq!(
            until_next_minute(UNIX_EPOCH + Duration::from_secs(123)),
            Duration::from_secs(57)
        );
        assert_eq!(
            until_next_minute(UNIX_EPOCH - Duration::from_secs(1)),
            Duration::from_secs(1)
        );
    }

    #[test]
    fn native_width_is_compositor_configured_not_preview_width() {
        assert_eq!(requested_size(true), (0, 32));
        assert_eq!(requested_size(false), (900, 32));
    }

    #[test]
    fn explicit_theme_overrides_system_only_as_requested() {
        assert_eq!(
            ThemePreference::FollowSystem.resolve(Palette::Light),
            Palette::Light
        );
        assert_eq!(
            ThemePreference::FollowSystem.resolve(Palette::Dark),
            Palette::Dark
        );
        assert_eq!(
            ThemePreference::Light.resolve(Palette::Dark),
            Palette::Light
        );
        assert_eq!(ThemePreference::Dark.resolve(Palette::Light), Palette::Dark);
        assert!(ThemePreference::parse("other").is_none());
    }
}

// SPDX-License-Identifier: MIT
//! Account menu in the original Cutefish menu-bar order (app_menus_model.cpp,
//! b9331feaf41b332672d4f0d4302056552a5a8323, copyright 2026 Reion Wong,
//! BSD-3-Clause). The geometry and colors reuse Lawn Toolkit's source menu
//! metrics and palette. This window is parent-anchored and pointer-only.
//!
//! Session actions are deliberately not executable here. Cutefish's internal
//! PowerActions calls org.cutefish.Session (/Session) and ScreenSaver.Lock
//! (/ScreenSaver); the external Lawn Panel protocol does not grant those
//! operations, advertise secure lock readiness, or bind an action to the
//! currently active native seat and transition epoch. An existing D-Bus name
//! is not proof of that authority. Only ordinary Settings launches are allowed.
use gpui::{Context, Render, Rgba, Role, ScrollHandle, Window, div, prelude::*, px, size};
use lawn_panel::{
    Palette,
    settings::{self, Page},
};
use lawn_toolkit::ui::{
    color_id::ColorId,
    color_provider::ColorProvider,
    menu::{CONTENT_MARGIN, ROW_HEIGHT, SEPARATOR_HEIGHT},
    theme::Theme,
};

// Toolkit ui/menu.cpp: 158 logical pixels minimum row width + 5 each side.
pub const SESSION_MENU_WIDTH: f32 = 158. + 2. * CONTENT_MARGIN;
const ROW_PADDING: f32 = 8.;
const LABEL_PADDING: f32 = 4.;
const ERROR_HEIGHT: f32 = 46.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SettingsRequest {
    About,
    General,
}
impl SettingsRequest {
    fn launch(self) -> std::io::Result<()> {
        match self {
            Self::About => settings::launch(Page::About),
            Self::General => settings::launch_general(),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Entry {
    Settings(&'static str, SettingsRequest),
    // There is no action field here: unsupported power items cannot dispatch
    // a D-Bus request, external process, or arbitrary command.
    Unavailable(&'static str),
    Separator,
}
impl Entry {
    fn height(self) -> f32 {
        match self {
            Self::Separator => SEPARATOR_HEIGHT,
            _ => ROW_HEIGHT,
        }
    }
}
const PREVIEW: [Entry; 2] = [
    Entry::Settings("About", SettingsRequest::About),
    Entry::Settings("Settings", SettingsRequest::General),
];
const NATIVE: [Entry; 9] = [
    PREVIEW[0],
    PREVIEW[1],
    Entry::Separator,
    Entry::Unavailable("Suspend"),
    Entry::Unavailable("Restart"),
    Entry::Unavailable("Shutdown"),
    Entry::Separator,
    Entry::Unavailable("Lock screen"),
    Entry::Unavailable("Log out"),
];
fn entries(native: bool) -> &'static [Entry] {
    if native { &NATIVE } else { &PREVIEW }
}
pub fn session_menu_height(native: bool) -> f32 {
    entries(native).iter().map(|row| row.height()).sum::<f32>() + 2. * CONTENT_MARGIN
}

pub struct SessionMenuView {
    palette: Palette,
    native: bool,
    error: Option<String>,
    scroll: ScrollHandle,
}
impl SessionMenuView {
    pub fn new(palette: Palette, native: bool) -> Self {
        Self {
            palette,
            native,
            error: None,
            scroll: ScrollHandle::new(),
        }
    }
    pub fn set_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        if self.palette != palette {
            self.palette = palette;
            cx.notify();
        }
    }
    fn launch(&mut self, request: SettingsRequest, window: &mut Window, cx: &mut Context<Self>) {
        // Availability is checked again at the actual click, not merely when
        // the menu was rendered. No inherited privileged Wayland socket is
        // passed by settings::launch/launch_general.
        let result = if settings::installed() {
            request.launch()
        } else {
            Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "Settings is not installed",
            ))
        };
        match result {
            Ok(()) => window.remove_window(),
            Err(error) => {
                self.error = Some(error.to_string());
                window.resize(size(
                    px(SESSION_MENU_WIDTH),
                    px(crate::pointer_popup::fit_popup_height(
                        window,
                        cx,
                        session_menu_height(self.native) + ERROR_HEIGHT,
                    )),
                ));
                cx.notify();
            }
        }
    }
}
impl Render for SessionMenuView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors =
            ColorProvider::for_mode(Theme::current(cx), self.palette == Palette::Dark, &[]);
        let theme = colors.theme();
        let radius = theme.window_radius;
        let surface = Rgba::from(theme.second_background);
        let highlight = Rgba::from(colors.get(ColorId::MenuHighlight));
        let highlighted = Rgba::from(colors.get(ColorId::HighlightedText));
        let ink = Rgba::from(colors.get(ColorId::Text));
        let disabled = Rgba::from(colors.get(ColorId::MenuDisabledText));
        let separator = Rgba::from(colors.get(ColorId::MenuSeparator));
        let available = settings::installed();
        let hairline = 1. / window.scale_factor().max(0.01);
        let mut root = div()
            .relative()
            .id("session-menu")
            .role(Role::Menu)
            .size_full()
            .p(px(CONTENT_MARGIN))
            .flex()
            .flex_col()
            .text_size(px(theme.font_size() as f32))
            .text_color(ink)
            // The original account Menu never enables continuous corners
            // or an arrow. Use the exact opaque fallback: secondBackground
            // in the ordinary rounded window radius.
            .rounded(px(radius as f32))
            .bg(surface);
        if !theme.font_family.is_empty() {
            root = root.font_family(theme.font_family.clone());
        }
        let mut list = div().w_full().flex().flex_col().flex_none();
        for (index, entry) in entries(self.native).iter().copied().enumerate() {
            let (label, action, reason) = match entry {
                Entry::Settings(label, action) if available => (label, Some(action), None),
                Entry::Settings(label, _) => (label, None, Some("Settings is not installed")),
                Entry::Unavailable(label) => (
                    label,
                    None,
                    Some("Unavailable: no trusted session-action service"),
                ),
                Entry::Separator => {
                    list = list.child(
                        div()
                            .h(px(SEPARATOR_HEIGHT))
                            .flex_none()
                            .px(px(theme.large_spacing as f32))
                            .flex()
                            .flex_col()
                            .justify_center()
                            .child(div().h(px(hairline)).bg(separator)),
                    );
                    continue;
                }
            };
            let enabled = action.is_some();
            let mut row = div()
                .id(("session-row", index))
                .role(Role::MenuItem)
                .aria_disabled(!enabled)
                .aria_label(match reason {
                    Some(reason) => format!("{label}: {reason}"),
                    None => label.to_owned(),
                })
                .h(px(ROW_HEIGHT))
                .w_full()
                .flex_none()
                .pl(px(ROW_PADDING + LABEL_PADDING))
                .pr(px(ROW_PADDING))
                .flex()
                .items_center()
                .rounded(px((radius as f32 - CONTENT_MARGIN).max(0.)))
                .text_color(if enabled { ink } else { disabled })
                .child(label);
            if let Some(action) = action {
                row = row
                    .cursor_pointer()
                    .hover(move |style| style.bg(highlight).text_color(highlighted))
                    .on_click(cx.listener(move |menu, _, window, cx| {
                        menu.launch(action, window, cx);
                    }));
            }
            list = list.child(row);
        }
        if let Some(error) = &self.error {
            list = list.child(
                div()
                    .min_h(px(ERROR_HEIGHT))
                    .flex_none()
                    .px(px(ROW_PADDING + LABEL_PADDING))
                    .text_size(px(11.))
                    .text_color(ink)
                    .child(error.clone()),
            );
        }
        root.overflow_hidden().child(
            div()
                .id("session-menu-scroll")
                .size_full()
                .track_scroll(&self.scroll)
                .overflow_y_scroll()
                .child(list),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_geometry_and_native_order() {
        assert_eq!(SESSION_MENU_WIDTH, 168.);
        assert_eq!(session_menu_height(true), 216.);
        assert_eq!(session_menu_height(false), 62.);
        let labels: Vec<_> = entries(true)
            .iter()
            .map(|entry| match entry {
                Entry::Settings(label, _) | Entry::Unavailable(label) => *label,
                Entry::Separator => "|",
            })
            .collect();
        assert_eq!(
            labels,
            [
                "About",
                "Settings",
                "|",
                "Suspend",
                "Restart",
                "Shutdown",
                "|",
                "Lock screen",
                "Log out",
            ]
        );
    }

    #[test]
    fn only_verified_settings_requests_exist_in_both_modes() {
        for native in [false, true] {
            assert_eq!(
                entries(native)
                    .iter()
                    .filter_map(|entry| match entry {
                        Entry::Settings(_, request) => Some(*request),
                        _ => None,
                    })
                    .collect::<Vec<_>>(),
                [SettingsRequest::About, SettingsRequest::General]
            );
        }
        assert!(
            entries(false)
                .iter()
                .all(|entry| matches!(entry, Entry::Settings(..)))
        );
    }
}

#[cfg(all(test, feature = "visual-capture"))]
mod popup_layout_tests {
    use super::*;
    use crate::pointer_popup::layout_test_helpers;
    use gpui::{AppContext, point};

    #[test]
    fn constrained_account_menu_all_rows_reachable() {
        for scale in [1., 1.5, 2.] {
            let mut app = layout_test_helpers::context();
            let handle = app
                .open_window(size(px(SESSION_MENU_WIDTH), px(100.)), |_, cx| {
                    cx.new(|_| SessionMenuView::new(Palette::Light, true))
                })
                .unwrap();
            layout_test_helpers::scroll_to_bottom(
                &mut app,
                handle,
                scale,
                point(px(84.), px(50.)),
                |view| view.scroll.clone(),
            );
        }
    }
}

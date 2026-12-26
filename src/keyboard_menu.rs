// SPDX-License-Identifier: MIT
//! Existing Keyboard1 owner, source MenuBar layout selector; no new layout
//! configurations and no privileged clipboard/capture or application actions.
use crate::control::LiveState;
use gpui::{
    App, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Rgba, Role,
    StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};
use lawn_panel::{
    Palette,
    compositor_protocols::PanelSession,
    services::{Availability, Command},
};
use lawn_toolkit::ui::{
    color_id::ColorId,
    color_provider::ColorProvider,
    icon::Icon,
    menu::{CONTENT_MARGIN, ROW_HEIGHT},
    theme::Theme,
};
use std::rc::Weak;
pub const WIDTH: f32 = 158. + 2. * CONTENT_MARGIN;
pub fn height(count: usize) -> f32 {
    count as f32 * ROW_HEIGHT + 2. * CONTENT_MARGIN
}
pub struct KeyboardMenuView {
    state: Entity<LiveState>,
    native: Weak<PanelSession>,
    palette: Palette,
    _observe: Subscription,
}
impl KeyboardMenuView {
    pub fn new(
        state: Entity<LiveState>,
        native: Weak<PanelSession>,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> Self {
        let observe = cx.observe(&state, |_, _, cx| cx.notify());
        Self {
            state,
            native,
            palette,
            _observe: observe,
        }
    }
    pub fn set_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        if self.palette != palette {
            self.palette = palette;
            cx.notify();
        }
    }
    fn active(&self) -> bool {
        self.native.upgrade().is_some_and(|session| {
            session.is_authorized() && session.snapshot().current_appearance().is_some()
        })
    }
    fn select(&self, owner: &str, layout: &str, cx: &mut App) -> bool {
        if !self.active() {
            return false;
        }
        let available = matches!(&self.state.read(cx).snapshot.keyboard,Availability::Ready(k) if k.owner==owner && k.layouts.contains(&layout.to_owned()));
        if !available {
            return false;
        }
        self.state.update(cx, |state, cx| {
            state.request(
                Command::KeyboardLayout {
                    owner: owner.into(),
                    layout: layout.into(),
                },
                cx,
            )
        });
        true
    }
}
impl Render for KeyboardMenuView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors =
            ColorProvider::for_mode(Theme::current(cx), self.palette == Palette::Dark, &[]);
        let theme = colors.theme();
        let ink = Rgba::from(colors.get(ColorId::Text));
        let highlight = Rgba::from(colors.get(ColorId::MenuHighlight));
        let selected = Rgba::from(colors.get(ColorId::HighlightedText));
        let check = colors.get(ColorId::Text);
        let mut root = div()
            .id("keyboard-menu")
            .role(Role::Menu)
            .size_full()
            .p(px(CONTENT_MARGIN))
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(Rgba::from(theme.second_background))
            .rounded(px(theme.window_radius as f32))
            .text_color(ink)
            .text_size(px(theme.font_size() as f32));
        if !theme.font_family.is_empty() {
            root = root.font_family(theme.font_family.clone());
        }
        let keyboard = match &self.state.read(cx).snapshot.keyboard {
            Availability::Ready(k) if self.active() && k.layouts.len() > 1 => Some(k.clone()),
            _ => None,
        };
        let mut list = div().w_full().flex().flex_col().flex_none();
        if let Some(keyboard) = keyboard {
            for layout in keyboard.layouts {
                let active = layout == keyboard.current;
                let label = layout.to_uppercase();
                let owner = keyboard.owner.clone();
                let mut marker = div().w(px(19.)).h_full().flex().items_center();
                if active {
                    let mut icon = Icon::new("checkmark", 16.);
                    icon.set_color(Some(check.into()));
                    marker = marker.child(icon.element(cx));
                }
                list = list.child(
                    div()
                        .id(layout.clone())
                        .role(Role::MenuItem)
                        .aria_label(if active {
                            format!("{label} (current)")
                        } else {
                            label.clone()
                        })
                        .w_full()
                        .h(px(ROW_HEIGHT))
                        .flex_none()
                        .flex()
                        .items_center()
                        .px(px(8.))
                        .rounded(px((theme.window_radius as f32 - CONTENT_MARGIN).max(0.)))
                        .child(marker)
                        .child(label)
                        .cursor_pointer()
                        .hover(move |s| s.bg(highlight).text_color(selected))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            if view.select(&owner, &layout, cx) {
                                window.remove_window();
                            }
                        })),
                );
            }
        } else {
            window.remove_window();
        }
        root.child(
            div()
                .id("keyboard-menu-scroll")
                .size_full()
                .overflow_y_scroll()
                .child(list),
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_layout_menu_metrics() {
        assert_eq!(WIDTH, 168.);
        assert_eq!(height(2), 62.);
    }
}

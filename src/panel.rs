// SPDX-License-Identifier: MIT
//! Genuine top layer-shell panel; explicitly separate normal-window preview.
use crate::calendar::CalendarPopup;
#[cfg(feature = "desktop")]
use crate::{
    control::{self, LiveState, QuickSettings},
    pointer_popup::{PointerPopup, anchored_options},
};
#[cfg(feature = "desktop")]
use gpui::Entity;
use gpui::{
    App, AppContext, Bounds, Context, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Subscription, Task, TitlebarOptions, Window,
    WindowAppearance, WindowBounds, WindowKind, WindowOptions, div,
    layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions},
    px, rgb, size,
};
use lawn_panel::{
    APP_ID, Clock, HEIGHT, Palette, ThemePreference, requested_size, until_next_minute,
};
use std::{cell::Cell, io, rc::Rc, time::SystemTime};
#[cfg(feature = "tray")]
use {
    crate::control::TrayMenuView,
    gpui::{MouseButton, ObjectFit, StyledImage},
    lawn_panel::tray,
};

pub fn run(native: bool, theme: ThemePreference) -> io::Result<()> {
    let failed = Rc::new(Cell::new(false));
    let failed_window = failed.clone();
    gpui_platform::application().run(move |cx: &mut App| {
        #[cfg(feature = "desktop")]
        lawn_toolkit::ui::init(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let (width, height) = requested_size(native);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(width as f32), px(height as f32)),
                cx,
            ))),
            kind: if native {
                WindowKind::LayerShell(LayerShellOptions {
                    namespace: APP_ID.to_owned(),
                    layer: Layer::Top,
                    anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
                    exclusive_zone: Some(px(HEIGHT as f32)),
                    keyboard_interactivity: KeyboardInteractivity::None,
                    ..Default::default()
                })
            } else {
                WindowKind::Normal
            },
            titlebar: if native {
                None
            } else {
                Some(TitlebarOptions {
                    title: Some("Lawn Panel — preview".into()),
                    ..Default::default()
                })
            },
            focus: !native,
            is_resizable: !native,
            is_minimizable: !native,
            app_id: Some(APP_ID.to_owned()),
            ..Default::default()
        };
        let task = cx.open_window(options, move |window, cx| {
            cx.new(|cx| Panel::new(window, cx, theme, native))
        });
        cx.spawn(async move |cx: &mut gpui::AsyncApp| {
            if let Err(err) = task.await {
                eprintln!("Cannot open panel surface: {err}");
                failed_window.set(true);
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
    if failed.get() {
        Err(io::Error::other(
            "Panel window creation failed; use --preview if layer-shell is unavailable",
        ))
    } else {
        Ok(())
    }
}
fn system_palette(appearance: WindowAppearance) -> Palette {
    match appearance {
        WindowAppearance::Dark | WindowAppearance::VibrantDark => Palette::Dark,
        _ => Palette::Light,
    }
}
struct Panel {
    theme: ThemePreference,
    system: Palette,
    clock: Clock,
    native: bool,
    calendar: CalendarPopup,
    _appearance: Subscription,
    _clock_task: Task<()>,
    #[cfg(feature = "desktop")]
    state: Entity<LiveState>,
    #[cfg(feature = "desktop")]
    _services: Subscription,
    #[cfg(feature = "desktop")]
    controls: PointerPopup,
    #[cfg(feature = "tray")]
    tray_menu: PointerPopup,
}
impl Panel {
    fn palette(&self, cx: &App) -> Palette {
        #[cfg(feature = "desktop")]
        {
            control::palette(self.theme, self.system, &self.state.read(cx).snapshot)
        }
        #[cfg(not(feature = "desktop"))]
        {
            let _ = cx;
            self.theme.resolve(self.system)
        }
    }
    fn refresh_style(&self, cx: &mut App) {
        let palette = self.palette(cx);
        self.calendar.set_palette(palette, cx);
        #[cfg(feature = "desktop")]
        {
            let snapshot = self.state.read(cx).snapshot.clone();
            control::sync_toolkit_theme(palette, &snapshot, cx);
            if let Some(handle) = self
                .controls
                .visible_handle()
                .and_then(|h| h.downcast::<QuickSettings>())
            {
                let _ = handle.update(cx, |v, _, cx| v.set_palette(palette, cx));
            }
        }
        #[cfg(feature = "tray")]
        if let Some(handle) = self
            .tray_menu
            .visible_handle()
            .and_then(|h| h.downcast::<TrayMenuView>())
        {
            let _ = handle.update(cx, |v, _, cx| v.set_palette(palette, cx));
        }
    }
    fn refresh_clock(&mut self, cx: &mut Context<Self>) {
        #[cfg(feature = "desktop")]
        let now = {
            let now = jiff::ZonedDateTime::now();
            match &self.state.read(cx).snapshot.timezone {
                lawn_panel::services::Availability::Ready(zone) => jiff::tz::TimeZone::get(zone)
                    .ok()
                    .map(|z| now.clone().with_time_zone(z))
                    .unwrap_or(now),
                _ => now,
            }
        };
        #[cfg(not(feature = "desktop"))]
        let now = jiff::ZonedDateTime::now();
        let clock = Clock::from_zoned(&now);
        if self.clock != clock {
            self.clock = clock;
            self.calendar.update_today(now.date(), cx);
            cx.notify();
        }
    }
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        theme: ThemePreference,
        native: bool,
    ) -> Self {
        let appearance = cx.observe_window_appearance(window, |panel, window, cx| {
            let system = system_palette(window.appearance());
            if panel.system != system {
                panel.system = system;
                panel.refresh_style(cx);
                cx.notify();
            }
        });
        let clock_task = cx.spawn(async move |entity, cx| {
            loop {
                if entity
                    .update(cx, |panel, cx| panel.refresh_clock(cx))
                    .is_err()
                {
                    break;
                }
                cx.background_executor()
                    .timer(until_next_minute(SystemTime::now()))
                    .await;
            }
        });
        #[cfg(feature = "desktop")]
        let state = cx.new(LiveState::new);
        #[cfg(feature = "desktop")]
        let services = cx.observe(&state, |panel, _, cx| {
            panel.refresh_style(cx);
            panel.refresh_clock(cx);
            cx.notify();
        });
        let panel = Self {
            theme,
            system: system_palette(window.appearance()),
            clock: Clock::local_now(),
            native,
            calendar: CalendarPopup::new(window, cx),
            _appearance: appearance,
            _clock_task: clock_task,
            #[cfg(feature = "desktop")]
            state,
            #[cfg(feature = "desktop")]
            _services: services,
            #[cfg(feature = "desktop")]
            controls: PointerPopup::new(window, cx, "Control Center"),
            #[cfg(feature = "tray")]
            tray_menu: PointerPopup::new(window, cx, "Status menu"),
        };
        panel.refresh_style(cx);
        panel
    }
    fn calendar(&self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(feature = "desktop")]
        self.controls.dismiss(cx);
        #[cfg(feature = "tray")]
        self.tray_menu.dismiss(cx);
        self.calendar.toggle(window, cx, self.palette(cx));
    }
    #[cfg(feature = "desktop")]
    fn controls(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.calendar.dismiss(cx);
        #[cfg(feature = "tray")]
        self.tray_menu.dismiss(cx);
        let state = self.state.clone();
        let palette = self.palette(cx);
        let opts = anchored_options(window, window.mouse_position().x, 360., 480.);
        self.controls.toggle(opts, cx, move |_, cx| {
            cx.new(|cx| QuickSettings::new(state, palette, cx))
        });
    }
    #[cfg(feature = "tray")]
    fn tray_action(
        &self,
        item: &tray::Item,
        right: bool,
        middle: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.calendar.dismiss(cx);
        self.controls.dismiss(cx);
        let id = item.id.clone();
        if !middle && item.menu_path.is_some() && (right || item.item_is_menu) {
            if self.tray_menu.visible_handle().is_some() {
                self.tray_menu.dismiss(cx);
                self.state
                    .update(cx, |s, cx| s.tray_request(tray::Command::CloseMenu, cx));
                return;
            }
            self.state.update(cx, |s, cx| {
                s.tray_request(tray::Command::OpenMenu { id: id.clone() }, cx)
            });
            let state = self.state.clone();
            let palette = self.palette(cx);
            let opts = anchored_options(window, window.mouse_position().x, 300., 400.);
            self.tray_menu.toggle(opts, cx, move |_, cx| {
                cx.new(|cx| TrayMenuView::new(state, id, palette, cx))
            });
        } else {
            // SNI uses optional global position hints. Wayland does not provide
            // global coordinates, so use a neutral 0,0 hint rather than claim one.
            let cmd = if middle {
                tray::Command::SecondaryActivate { id, x: 0, y: 0 }
            } else if right {
                tray::Command::ContextMenu { id, x: 0, y: 0 }
            } else {
                tray::Command::Activate { id, x: 0, y: 0 }
            };
            self.state.update(cx, |s, cx| s.tray_request(cmd, cx));
        }
    }
}
impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.palette(cx).colors();
        let label = if self.native {
            "Lawn"
        } else {
            "Lawn · Preview"
        };
        let error = self.calendar.last_error();
        #[cfg(feature = "desktop")]
        let error = error.or(self.controls.last_error());
        #[cfg(feature = "tray")]
        let error = error
            .or(self.tray_menu.last_error())
            .or_else(|| self.state.read(cx).tray.error.clone());
        let mut bar = div()
            .size_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .px(px(12.))
            .bg(rgb(colors.background))
            .text_color(rgb(colors.foreground))
            .text_size(px(13.))
            .child(div().flex_shrink_0().child(label))
            .child(
                div()
                    .flex_1()
                    .overflow_hidden()
                    .text_size(px(12.))
                    .text_color(rgb(colors.secondary))
                    .child(error.unwrap_or_else(|| "Global menu unavailable".into())),
            );
        #[cfg(feature = "tray")]
        {
            let snapshot = self.state.read(cx);
            let mut icons = Vec::new();
            if matches!(
                snapshot.tray.availability,
                tray::Availability::Unavailable(_)
            ) {
                icons.push(
                    div()
                        .text_color(rgb(colors.secondary))
                        .child("Tray —")
                        .into_any_element(),
                );
            } else {
                for item in snapshot
                    .tray
                    .items
                    .iter()
                    .filter(|i| i.status != "Passive")
                    .take(32)
                {
                    let click = item.clone();
                    let right = item.clone();
                    let middle = item.clone();
                    let icon = if let Some(image) = snapshot.pixmaps.get(&item.id) {
                        gpui::img(image.clone())
                            .size(px(18.))
                            .object_fit(ObjectFit::Contain)
                            .into_any_element()
                    } else if !item.icon_name.is_empty()
                        && lawn_toolkit::ui::icon::theme_icon_path(
                            &lawn_toolkit::ui::theme::Theme::current(cx).icon_theme,
                            &item.icon_name,
                            18,
                            f64::from(window.scale_factor()),
                        )
                        .is_some()
                    {
                        lawn_toolkit::ui::icon::theme_icon(&item.icon_name, 18., window, cx)
                    } else {
                        div()
                            .text_size(px(11.))
                            .child(item.title.chars().take(12).collect::<String>())
                            .into_any_element()
                    };
                    icons.push(
                        div()
                            .id(format!("tray:{}:{}", item.id.owner, item.id.path))
                            .cursor_pointer()
                            .rounded(px(4.))
                            .px(px(3.))
                            .py(px(2.))
                            .hover(|s| s.bg(rgb(colors.hover)))
                            .child(icon)
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |panel, _, w, cx| {
                                    panel.tray_action(&right, true, false, w, cx)
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Middle,
                                cx.listener(move |panel, _, w, cx| {
                                    panel.tray_action(&middle, false, true, w, cx)
                                }),
                            )
                            .on_click(cx.listener(move |panel, _, w, cx| {
                                panel.tray_action(&click, false, false, w, cx)
                            }))
                            .into_any_element(),
                    );
                }
            }
            bar = bar.child(div().flex().items_center().gap(px(4.)).children(icons));
        }
        #[cfg(feature = "desktop")]
        {
            let controls = control::compact_labels(&self.state.read(cx).snapshot);
            bar = bar.child(
                div()
                    .id("controls")
                    .cursor_pointer()
                    .flex_shrink_0()
                    .px(px(6.))
                    .py(px(3.))
                    .rounded(px(4.))
                    .hover(|s| s.bg(rgb(colors.hover)))
                    .child(controls)
                    .on_click(cx.listener(|s, _, w, cx| s.controls(w, cx))),
            );
        }
        #[cfg(not(feature = "desktop"))]
        {
            let _ = window;
            bar = bar.child(
                div()
                    .text_color(rgb(colors.secondary))
                    .child("Desktop services unavailable"),
            );
        }
        bar.child(
            div()
                .id("clock")
                .flex_shrink_0()
                .rounded(px(4.))
                .px(px(7.))
                .py(px(3.))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(colors.hover)))
                .child(self.clock.label(true))
                .on_click(cx.listener(|panel, _, w, cx| panel.calendar(w, cx))),
        )
    }
}

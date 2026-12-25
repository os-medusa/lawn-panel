// SPDX-License-Identifier: MIT
//! A genuine top-edge layer surface, with an explicit normal-window preview.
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

pub fn run(native: bool, theme: ThemePreference) -> io::Result<()> {
    let failed = Rc::new(Cell::new(false));
    let failed_window = failed.clone();
    gpui_platform::application().run(move |cx: &mut App| {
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
        WindowAppearance::Light | WindowAppearance::VibrantLight => Palette::Light,
    }
}
struct Panel {
    theme: ThemePreference,
    system: Palette,
    clock: Clock,
    show_date: bool,
    native: bool,
    _appearance: Subscription,
    _clock_task: Task<()>,
}
impl Panel {
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        theme: ThemePreference,
        native: bool,
    ) -> Self {
        let appearance = cx.observe_window_appearance(window, |panel, window, cx| {
            let system = system_palette(window.appearance());
            if panel.system != system {
                let old_palette = panel.theme.resolve(panel.system);
                panel.system = system;
                if panel.theme.resolve(system) != old_palette {
                    cx.notify();
                }
            }
        });
        let clock_task = cx.spawn(async move |entity, cx| {
            loop {
                let clock = Clock::local_now();
                if entity
                    .update(cx, |panel, cx| {
                        if panel.clock != clock {
                            panel.clock = clock;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                cx.background_executor()
                    .timer(until_next_minute(SystemTime::now()))
                    .await;
            }
        });
        Self {
            theme,
            system: system_palette(window.appearance()),
            clock: Clock::local_now(),
            show_date: true,
            native,
            _appearance: appearance,
            _clock_task: clock_task,
        }
    }
}
impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.theme.resolve(self.system).colors();
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .px(px(12.))
            .bg(rgb(colors.background))
            .text_color(rgb(colors.foreground))
            .text_size(px(13.))
            .child(div().flex_shrink_0().child(if self.native {
                "Lawn"
            } else {
                "Lawn · Preview"
            }))
            .child(
                div()
                    .flex_1()
                    .overflow_hidden()
                    .text_size(px(12.))
                    .text_color(rgb(colors.secondary))
                    .child("Global menu / workspaces / tray / controls unavailable"),
            )
            .child(
                div()
                    .id("clock")
                    .flex_shrink_0()
                    .rounded(px(4.))
                    .px(px(7.))
                    .py(px(3.))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(colors.hover)))
                    .child(self.clock.label(self.show_date))
                    .on_click(cx.listener(|panel, _, _, cx| {
                        panel.show_date = !panel.show_date;
                        cx.notify();
                    })),
            )
    }
}

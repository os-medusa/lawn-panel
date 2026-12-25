// SPDX-License-Identifier: MIT
//! Actual standalone GPUI top layer-shell MenuBar. The original source row
//! geometry and artwork live in `lawn_panel::{bar,panel_strip,symbols}`.
use crate::calendar::CalendarPopup;
#[cfg(feature = "desktop")]
use crate::{
    control::{self, ControlPage, LiveState, QuickSettings},
    pointer_popup::{PointerPopup, anchored_left_options},
    session_menu::{SESSION_MENU_WIDTH, SessionMenuView, session_menu_height},
};
#[cfg(feature = "desktop")]
use gpui::Entity;
use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Div, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, Render, StatefulInteractiveElement, Styled, Subscription,
    Task, TitlebarOptions, Window, WindowAppearance, WindowBackgroundAppearance, WindowBounds,
    WindowKind, WindowOptions, canvas, div,
    layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions},
    px, size,
};
use lawn_panel::{
    APP_ID, HEIGHT, Palette, ThemePreference, bar,
    panel_strip::{self, EntryKind, StripStyle},
    requested_size, until_next_tick,
};
#[cfg(feature = "desktop")]
use lawn_panel::{
    services::{Availability, Snapshot},
    symbols::{self, Network as NetSymbol, Symbol, Volume},
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    io,
    rc::Rc,
    time::SystemTime,
};
#[cfg(feature = "tray")]
use {
    crate::control::TrayMenuView,
    gpui::{ObjectFit, StyledImage},
    lawn_panel::tray,
    std::sync::Arc,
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
            // Until an actual authorized per-output backdrop arrives, paint
            // the source opaque accessibility fallback, not a fake wallpaper.
            window_background: WindowBackgroundAppearance::Opaque,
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

#[derive(Default, Clone)]
struct Geometry(Rc<RefCell<BTreeMap<String, Bounds<Pixels>>>>);
impl Geometry {
    fn measure(&self, key: &str, item: Div) -> Div {
        let map = self.0.clone();
        let key = key.to_owned();
        item.child(
            canvas(
                move |bounds, _, _| {
                    map.borrow_mut().insert(key, bounds);
                },
                |_, (), _, _| {},
            )
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .size_full(),
        )
    }
    #[cfg(feature = "desktop")]
    fn left(&self, key: &str, window: &Window) -> Pixels {
        self.0
            .borrow()
            .get(key)
            .map_or(window.mouse_position().x, |b| b.origin.x + px(3.))
    }
    fn hit(&self, position: gpui::Point<Pixels>) -> bool {
        self.0.borrow().values().any(|b| {
            position.x >= b.origin.x
                && position.x < b.origin.x + b.size.width
                && position.y >= b.origin.y
                && position.y < b.origin.y + b.size.height
        })
    }
    fn clear(&self) {
        self.0.borrow_mut().clear();
    }
}

#[cfg(feature = "tray")]
type TintedTrayImages = BTreeMap<(tray::ItemId, bool), (tray::IconPixmap, Arc<gpui::RenderImage>)>;

struct Panel {
    theme: ThemePreference,
    system: Palette,
    clock_label: String,
    prefs: bar::Preferences,
    #[cfg(feature = "desktop")]
    clock_pattern: String,
    #[cfg(feature = "desktop")]
    clock_wake: async_channel::Sender<()>,
    native: bool,
    geometry: Geometry,
    calendar: CalendarPopup,
    _appearance: Subscription,
    _clock_task: Task<()>,
    #[cfg(feature = "desktop")]
    state: Entity<LiveState>,
    #[cfg(feature = "desktop")]
    _services: Subscription,
    #[cfg(feature = "desktop")]
    controls: PointerPopup,
    #[cfg(feature = "desktop")]
    control_page: Option<ControlPage>,
    #[cfg(feature = "desktop")]
    pending_control: Option<(ControlPage, &'static str)>,
    #[cfg(feature = "desktop")]
    user_menu: PointerPopup,
    #[cfg(feature = "tray")]
    tray_menu: PointerPopup,
    #[cfg(feature = "tray")]
    active_tray: Option<tray::ItemId>,
    #[cfg(feature = "tray")]
    tray_tinted: RefCell<TintedTrayImages>,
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
    fn style(&self, window: &Window, cx: &App) -> StripStyle {
        let palette = self.palette(cx);
        #[cfg(feature = "desktop")]
        {
            let theme = lawn_toolkit::ui::theme::Theme::current(cx);
            StripStyle {
                appearance: bar::Appearance::fallback(palette),
                font_family: Some(theme.font_family.clone()),
                small_radius: theme.small_radius as f32,
                scale_factor: window.scale_factor(),
            }
        }
        #[cfg(not(feature = "desktop"))]
        {
            StripStyle {
                appearance: bar::Appearance::fallback(palette),
                font_family: None,
                small_radius: 8.,
                scale_factor: window.scale_factor(),
            }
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
            if let Some(handle) = self
                .user_menu
                .visible_handle()
                .and_then(|h| h.downcast::<SessionMenuView>())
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
    fn refresh_clock(&mut self, cx: &mut Context<Self>) -> bool {
        #[cfg(feature = "desktop")]
        let (now, label) = {
            let s = &self.state.read(cx).snapshot;
            if self.prefs != s.bar {
                self.prefs = s.bar.clone();
                self.clock_pattern = self.prefs.clock_pattern();
            }
            let now = jiff::ZonedDateTime::now();
            let now = match &s.timezone {
                Availability::Ready(zone) => jiff::tz::TimeZone::get(zone)
                    .ok()
                    .map(|z| now.clone().with_time_zone(z))
                    .unwrap_or(now),
                _ => now,
            };
            let label = self.prefs.format_clock(&now, &self.clock_pattern);
            (now, label)
        };
        #[cfg(not(feature = "desktop"))]
        let (now, label) = {
            let now = jiff::ZonedDateTime::now();
            let label = now.strftime("%a %b %-d  %H:%M").to_string();
            (now, label)
        };
        if self.clock_label != label {
            self.clock_label = label;
            self.calendar.update_today(now.date(), cx);
            cx.notify();
        }
        self.prefs.clock_seconds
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
        #[cfg(feature = "desktop")]
        let (clock_wake, clock_rx) = async_channel::bounded::<()>(1);
        let clock_task = cx.spawn(async move |entity, cx| {
            loop {
                let Ok(seconds) = entity.update(cx, |panel, cx| panel.refresh_clock(cx)) else {
                    break;
                };
                let timer = cx
                    .background_executor()
                    .timer(until_next_tick(SystemTime::now(), seconds));
                #[cfg(feature = "desktop")]
                {
                    futures_lite::future::or(timer, async {
                        let _ = clock_rx.recv().await;
                    })
                    .await;
                }
                #[cfg(not(feature = "desktop"))]
                timer.await;
            }
        });
        #[cfg(feature = "desktop")]
        let state = cx.new(LiveState::new);
        #[cfg(feature = "desktop")]
        let services = cx.observe(&state, |panel, _, cx| {
            let prev = panel.prefs.clock_seconds;
            panel.refresh_style(cx);
            let seconds = panel.refresh_clock(cx);
            if prev != seconds {
                let _ = panel.clock_wake.try_send(());
            }
            cx.notify();
        });
        let prefs = bar::Preferences::default();
        #[cfg(feature = "desktop")]
        let clock_pattern = prefs.clock_pattern();
        let panel = Self {
            theme,
            system: system_palette(window.appearance()),
            clock_label: String::new(),
            prefs,
            native,
            geometry: Default::default(),
            calendar: CalendarPopup::new(window, cx),
            _appearance: appearance,
            _clock_task: clock_task,
            #[cfg(feature = "desktop")]
            clock_pattern,
            #[cfg(feature = "desktop")]
            clock_wake,
            #[cfg(feature = "desktop")]
            state,
            #[cfg(feature = "desktop")]
            _services: services,
            #[cfg(feature = "desktop")]
            controls: PointerPopup::new(window, cx, "Control Center"),
            #[cfg(feature = "desktop")]
            control_page: None,
            #[cfg(feature = "desktop")]
            pending_control: None,
            #[cfg(feature = "desktop")]
            user_menu: PointerPopup::new(window, cx, "User menu"),
            #[cfg(feature = "tray")]
            tray_menu: PointerPopup::new(window, cx, "Status menu"),
            #[cfg(feature = "tray")]
            active_tray: None,
            #[cfg(feature = "tray")]
            tray_tinted: Default::default(),
        };
        panel.refresh_style(cx);
        panel
    }
    fn dismiss_all(&mut self, cx: &mut Context<Self>) {
        self.calendar.dismiss(cx);
        #[cfg(feature = "desktop")]
        {
            self.controls.dismiss(cx);
            self.user_menu.dismiss(cx);
            self.control_page = None;
            self.pending_control = None;
        }
        #[cfg(feature = "tray")]
        {
            self.tray_menu.dismiss(cx);
            self.active_tray = None;
            self.state
                .update(cx, |s, cx| s.tray_request(tray::Command::CloseMenu, cx));
        }
    }
    fn calendar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(feature = "desktop")]
        {
            self.controls.dismiss(cx);
            self.user_menu.dismiss(cx);
            self.control_page = None;
            self.pending_control = None;
        }
        #[cfg(feature = "tray")]
        {
            self.tray_menu.dismiss(cx);
            self.active_tray = None;
        }
        self.calendar.toggle(window, cx, self.palette(cx));
    }
    #[cfg(feature = "desktop")]
    fn controls(
        &mut self,
        page: ControlPage,
        key: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.calendar.dismiss(cx);
        self.user_menu.dismiss(cx);
        #[cfg(feature = "tray")]
        {
            self.tray_menu.dismiss(cx);
            self.active_tray = None;
        }
        if self.control_page == Some(page) && !self.controls.is_idle() {
            self.controls.dismiss(cx);
            self.control_page = None;
            self.pending_control = None;
            return;
        }
        if !self.controls.is_idle() {
            self.controls.dismiss(cx);
            self.pending_control = Some((page, key));
            self.control_page = None;
            cx.notify();
            return;
        }
        self.pending_control = None;
        let state = self.state.clone();
        let palette = self.palette(cx);
        let height = page.recommended_height(&state.read(cx).snapshot);
        let opts = anchored_left_options(
            window,
            self.geometry.left(key, window),
            page.width(),
            height,
        );
        self.control_page = Some(page);
        self.controls.toggle(opts, cx, move |_, cx| {
            cx.new(|cx| {
                if page == ControlPage::Overview {
                    QuickSettings::new(state, palette, cx)
                } else {
                    QuickSettings::for_page(state, palette, page, cx)
                }
            })
        });
    }
    #[cfg(feature = "desktop")]
    fn user_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.calendar.dismiss(cx);
        self.controls.dismiss(cx);
        self.control_page = None;
        self.pending_control = None;
        #[cfg(feature = "tray")]
        {
            self.tray_menu.dismiss(cx);
            self.active_tray = None;
        }
        let palette = self.palette(cx);
        let opts = anchored_left_options(
            window,
            self.geometry.left("user", window),
            SESSION_MENU_WIDTH,
            session_menu_height(false),
        );
        self.user_menu.toggle(opts, cx, move |_, cx| {
            cx.new(|_| SessionMenuView::new(palette, false))
        });
    }
    #[cfg(feature = "tray")]
    fn tray_action(
        &mut self,
        item: &tray::Item,
        right: bool,
        middle: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.calendar.dismiss(cx);
        self.controls.dismiss(cx);
        self.user_menu.dismiss(cx);
        self.control_page = None;
        self.pending_control = None;
        let id = item.id.clone();
        if !middle && item.menu_path.is_some() && (right || item.item_is_menu) {
            if self.tray_menu.visible_handle().is_some() {
                self.tray_menu.dismiss(cx);
                self.state
                    .update(cx, |s, cx| s.tray_request(tray::Command::CloseMenu, cx));
                self.active_tray = None;
                return;
            }
            self.state.update(cx, |s, cx| {
                s.tray_request(tray::Command::OpenMenu { id: id.clone() }, cx)
            });
            let state = self.state.clone();
            let palette = self.palette(cx);
            let key = tray_key(&id);
            let opts = anchored_left_options(window, self.geometry.left(&key, window), 300., 400.);
            self.active_tray = Some(id.clone());
            self.tray_menu.toggle(opts, cx, move |_, cx| {
                cx.new(|cx| TrayMenuView::new(state, id, palette, cx))
            });
        } else {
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
    #[cfg(feature = "desktop")]
    fn status_button(
        &self,
        style: &StripStyle,
        key: &'static str,
        page: ControlPage,
        symbol: Symbol,
        label: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let checked = self.control_page == Some(page) && !self.controls.is_idle();
        let width = symbol.logical_size().0;
        let icon = symbols::symbol(symbol, style.appearance.light_contents, style.scale_factor);
        let labeled = label.is_some();
        let mut row = div()
            .flex()
            .items_center()
            .gap(px(bar::CONTENT_GAP))
            .child(icon);
        if let Some(label) = label {
            row = row.child(label);
        }
        self.geometry
            .measure(
                key,
                panel_strip::entry_with_glyph(
                    style,
                    EntryKind::Status,
                    checked,
                    (!labeled).then_some(width),
                    row,
                ),
            )
            .id(key)
            .cursor_pointer()
            .on_click(cx.listener(move |panel, _, w, cx| panel.controls(page, key, w, cx)))
            .into_any_element()
    }
    #[cfg(feature = "tray")]
    fn tray_image(
        &self,
        item: &tray::Item,
        style: &StripStyle,
        window: &mut Window,
        cx: &App,
    ) -> Option<AnyElement> {
        use lawn_toolkit::ui::icon::{ThemeIcon, theme_icon_path};
        let theme = &lawn_toolkit::ui::theme::Theme::current(cx).icon_theme;
        let valid_name = !item.icon_name.is_empty();
        if valid_name
            && item.icon_name.starts_with('/')
            && std::path::Path::new(&item.icon_name).is_file()
        {
            return Some(
                gpui::img(std::path::PathBuf::from(&item.icon_name))
                    .size(px(bar::ICON_SIZE))
                    .object_fit(ObjectFit::Contain)
                    .into_any_element(),
            );
        }
        if valid_name
            && theme_icon_path(
                theme,
                &item.icon_name,
                bar::ICON_SIZE as i32,
                f64::from(window.scale_factor()),
            )
            .is_some()
        {
            return Some(
                ThemeIcon::new(&item.icon_name, bar::ICON_SIZE as f64).element(window, cx),
            );
        }
        if let Some(raw) = &item.icon_pixmap {
            if monochrome(&raw.rgba) {
                let key = (item.id.clone(), style.appearance.light_contents);
                let mut cache = self.tray_tinted.borrow_mut();
                if let Some((_, image)) = cache.get(&key).filter(|(old, _)| old == raw) {
                    return Some(
                        gpui::img(image.clone())
                            .size(px(bar::ICON_SIZE))
                            .object_fit(ObjectFit::Contain)
                            .into_any_element(),
                    );
                }
                let mut pixels = raw.rgba.clone();
                let ink = if style.appearance.light_contents {
                    255
                } else {
                    0
                };
                let alpha = if style.appearance.light_contents {
                    255
                } else {
                    217
                };
                for pixel in pixels.as_chunks_mut::<4>().0 {
                    let a = (u16::from(pixel[3]) * alpha / 255) as u8;
                    *pixel = [ink, ink, ink, a];
                }
                if let Some(p) = image::RgbaImage::from_raw(raw.width, raw.height, pixels) {
                    let i = Arc::new(gpui::RenderImage::new([image::Frame::new(p)]));
                    cache.insert(key, (raw.clone(), i.clone()));
                    return Some(
                        gpui::img(i)
                            .size(px(bar::ICON_SIZE))
                            .object_fit(ObjectFit::Contain)
                            .into_any_element(),
                    );
                }
            }
            if let Some(image) = self.state.read(cx).pixmaps.get(&item.id).cloned() {
                return Some(
                    gpui::img(image)
                        .size(px(bar::ICON_SIZE))
                        .object_fit(ObjectFit::Contain)
                        .into_any_element(),
                );
            }
        }
        // Original TrayItemView's actual theme fallback; never fabricate a
        // text glyph or show a diagnostic placeholder in the strip.
        theme_icon_path(
            theme,
            "application-x-desktop",
            bar::ICON_SIZE as i32,
            f64::from(window.scale_factor()),
        )
        .map(|_| ThemeIcon::new("application-x-desktop", bar::ICON_SIZE as f64).element(window, cx))
    }
}
#[cfg(feature = "tray")]
fn tray_key(id: &tray::ItemId) -> String {
    format!("tray:{}:{}", id.owner, id.path)
}
#[cfg(feature = "tray")]
fn monochrome(pixels: &[u8]) -> bool {
    let mut first = None::<[u8; 3]>;
    for p in pixels.as_chunks::<4>().0 {
        if p[3] < 250 {
            continue;
        }
        let rgb = [p[0], p[1], p[2]];
        if let Some(f) = first {
            if rgb.into_iter().zip(f).any(|(a, b)| a.abs_diff(b) > 8) {
                return false;
            }
        } else {
            first = Some(rgb);
        }
    }
    first.is_some_and(|f| {
        let max = u16::from(*f.iter().max().unwrap());
        let min = u16::from(*f.iter().min().unwrap());
        max == 0 || (255 * (max - min) + max / 2) / max < 24
    })
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(feature = "desktop")]
        if self.pending_control.is_some() && self.controls.is_idle() {
            let parent = window.window_handle();
            cx.defer(move |cx| {
                if let Some(parent) = parent.downcast::<Panel>() {
                    let _ = parent.update(cx, |panel, window, cx| {
                        if panel.controls.is_idle()
                            && let Some((page, key)) = panel.pending_control.take()
                        {
                            panel.controls(page, key, window, cx);
                        }
                    });
                }
            });
        }
        let style = self.style(window, cx);
        self.geometry.clear();
        let mut leading = Vec::<AnyElement>::new();
        let mut trailing = Vec::<AnyElement>::new();
        #[cfg(feature = "desktop")]
        {
            let account = self.state.read(cx).snapshot.account.clone();
            let login = account.as_ref().map_or("", |a| a.user_name.as_str());
            let color = lawn_clients::accounts::picture_color(login);
            let avatar = account
                .as_ref()
                .filter(|a| !a.icon_file.is_empty())
                .map(|a| std::path::PathBuf::from(&a.icon_file));
            leading.push(
                self.geometry
                    .measure(
                        "user",
                        panel_strip::avatar(
                            &style,
                            color,
                            avatar,
                            self.user_menu.visible_handle().is_some(),
                        ),
                    )
                    .id("user")
                    .cursor_pointer()
                    .on_click(cx.listener(|panel, _, w, cx| panel.user_menu(w, cx)))
                    .into_any_element(),
            );
        }
        #[cfg(not(feature = "desktop"))]
        {
            leading.push(panel_strip::avatar(&style, 0xc9714a, None, false).into_any_element());
        }
        // A live authorized menu/status provider will extend these slots in
        // the native bridge. No guessed focus, no "Global menu unavailable"
        // or unavailable-service strings in the panel itself.
        #[cfg(feature = "tray")]
        {
            let mut items = self.state.read(cx).tray.items.clone();
            self.tray_tinted
                .borrow_mut()
                .retain(|(id, _), _| items.iter().any(|i| &i.id == id));
            items.retain(|i| i.status != "Passive");
            items.truncate(32);
            for item in items.into_iter().rev() {
                let Some(icon) = self.tray_image(&item, &style, window, cx) else {
                    continue;
                };
                let key = tray_key(&item.id);
                let checked = self.active_tray.as_ref() == Some(&item.id)
                    && self.tray_menu.visible_handle().is_some();
                let click = item.clone();
                let right = item.clone();
                let middle = item;
                trailing.push(
                    self.geometry
                        .measure(
                            &key,
                            panel_strip::entry(&style, EntryKind::Tray, checked, icon),
                        )
                        .id(key)
                        .cursor_pointer()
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
        #[cfg(feature = "desktop")]
        {
            let snapshot: Snapshot = self.state.read(cx).snapshot.clone();
            let prefs = &snapshot.bar;
            if prefs.show_sound
                && let Availability::Ready(audio) = &snapshot.audio
            {
                trailing.push(self.status_button(
                    &style,
                    "volume",
                    ControlPage::Sound,
                    Symbol::Volume(Volume::from_level(
                        audio.percent.min(100) as u8,
                        audio.muted,
                    )),
                    None,
                    cx,
                ));
            }
            if prefs.show_bluetooth
                && let Availability::Ready(bt) = &snapshot.bluetooth
            {
                trailing.push(self.status_button(
                    &style,
                    "bluetooth",
                    ControlPage::Bluetooth,
                    Symbol::Bluetooth {
                        enabled: bt.enabled,
                    },
                    None,
                    cx,
                ));
            }
            if prefs.show_wifi
                && let Availability::Ready(network) = &snapshot.network
                && (network.hardware_wifi == Some(true) || network.wired)
            {
                let wired = network.wired && !(network.wifi == Some(true) && network.hotspot);
                let icon = if wired {
                    NetSymbol::Wired
                } else if network.wifi != Some(true) {
                    NetSymbol::Disabled
                } else if network.hotspot {
                    NetSymbol::Hotspot
                } else {
                    NetSymbol::Signal(network.wireless_signal.unwrap_or(0))
                };
                trailing.push(self.status_button(
                    &style,
                    "network",
                    if wired {
                        ControlPage::Ethernet
                    } else {
                        ControlPage::Network
                    },
                    Symbol::Network(icon),
                    None,
                    cx,
                ));
            }
            if prefs.show_battery
                && let Availability::Ready(battery) = &snapshot.battery
            {
                let power_saver =
                    matches!(&snapshot.power,Availability::Ready(p) if p.active=="power-saver");
                let icon = Symbol::Battery {
                    percent: battery.percent,
                    on_battery: battery.on_battery.unwrap_or(true),
                    power_saver,
                };
                let label = prefs
                    .battery_percentage
                    .then(|| format!("{}%", battery.percent));
                trailing.push(self.status_button(
                    &style,
                    "battery",
                    ControlPage::Battery,
                    icon,
                    label,
                    cx,
                ));
            }
            trailing.push(self.status_button(
                &style,
                "control",
                ControlPage::Overview,
                Symbol::ControlCenter,
                None,
                cx,
            ));
        }
        trailing.push(
            self.geometry
                .measure(
                    "clock",
                    panel_strip::clock(&style, &self.clock_label, self.calendar.is_open()),
                )
                .id("clock")
                .cursor_pointer()
                .on_click(cx.listener(|panel, _, w, cx| panel.calendar(w, cx)))
                .into_any_element(),
        );
        let _ = self.native;
        panel_strip::strip(&style, leading, trailing)
            .id("panel-row")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|panel, _, w, cx| {
                    if !panel.geometry.hit(w.mouse_position()) {
                        panel.dismiss_all(cx);
                    }
                }),
            )
    }
}
#[cfg(test)]
mod tests {
    #[cfg(feature = "tray")]
    #[test]
    fn source_tray_monochrome_is_not_any_colored_image() {
        assert!(super::monochrome(&[0, 0, 0, 255, 4, 4, 4, 255]));
        assert!(!super::monochrome(&[255, 0, 0, 255, 251, 0, 0, 255]));
        assert!(!super::monochrome(&[0, 0, 0, 0]));
    }
}

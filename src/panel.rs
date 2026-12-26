// SPDX-License-Identifier: MIT
//! Actual standalone GPUI top layer-shell MenuBar. The original source row
//! geometry and artwork live in `lawn_panel::{bar,panel_strip,symbols}`.
use crate::calendar::CalendarPopup;
#[cfg(all(feature = "native-protocols", feature = "desktop"))]
use crate::keyboard_menu::{self, KeyboardMenuView};
#[cfg(all(feature = "native-protocols", feature = "tray"))]
use crate::notification_center::NotificationCenter;
#[cfg(all(feature = "native-protocols", feature = "desktop"))]
use crate::{
    application_menu::{self, ApplicationMenuView},
    pointer_popup::MenuIntent,
};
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
#[cfg(all(feature = "native-protocols", feature = "desktop"))]
use lawn_panel::compositor_protocols::MenuSnapshot;
#[cfg(feature = "native-protocols")]
use lawn_panel::compositor_protocols::{NativeLayerBlur, PanelSession, PanelSnapshot, StatusArea};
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
    crate::tray_menu::{self, TrayMenuView},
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
    #[cfg(any(feature = "native-protocols", feature = "tray"))]
    fn bounds_for_popup(&self, key: &str) -> Option<Bounds<Pixels>> {
        self.0.borrow().get(key).copied()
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
    #[cfg(feature = "native-protocols")]
    native_session: Option<Rc<PanelSession>>,
    #[cfg(feature = "native-protocols")]
    native_state: PanelSnapshot,
    #[cfg(feature = "native-protocols")]
    native_active: bool,
    #[cfg(feature = "native-protocols")]
    native_ever_authorized: bool,
    #[cfg(feature = "native-protocols")]
    _native_events: Option<Task<()>>,
    #[cfg(feature = "native-protocols")]
    window_background: WindowBackgroundAppearance,
    #[cfg(all(feature = "native-protocols", feature = "tray"))]
    notifications: NotificationCenter,
    #[cfg(all(feature = "native-protocols", feature = "tray"))]
    _notification_release: Subscription,
    #[cfg(all(feature = "native-protocols", feature = "tray"))]
    _notification_quit: Subscription,
    #[cfg(all(feature = "native-protocols", feature = "desktop"))]
    application_menu: PointerPopup,
    #[cfg(all(feature = "native-protocols", feature = "desktop"))]
    menu_open: Option<MenuIntent>,
    #[cfg(all(feature = "native-protocols", feature = "desktop"))]
    menu_pending: Option<MenuIntent>,
    #[cfg(all(feature = "native-protocols", feature = "desktop"))]
    keyboard_menu: PointerPopup,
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
    pending_tray: Option<(tray::ItemId, Option<u64>)>,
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
        let fallback = bar::Appearance::fallback(palette);
        #[cfg(feature = "native-protocols")]
        let appearance = if self.native_active {
            self.native_state
                .current_appearance()
                .map(|state| {
                    bar::Appearance::from_compositor(
                        state.fill_argb,
                        state.has_gradient().then_some(state.gradient_argb),
                        state.light_contents(),
                        state.maximized(),
                        state.blur_allowed(),
                    )
                })
                .unwrap_or(fallback)
        } else {
            fallback
        };
        #[cfg(not(feature = "native-protocols"))]
        let appearance = fallback;
        #[cfg(feature = "desktop")]
        {
            let theme = lawn_toolkit::ui::theme::Theme::current(cx);
            StripStyle {
                appearance,
                font_family: Some(theme.font_family.clone()),
                small_radius: theme.small_radius as f32,
                scale_factor: window.scale_factor(),
            }
        }
        #[cfg(not(feature = "desktop"))]
        {
            StripStyle {
                appearance,
                font_family: None,
                small_radius: 8.,
                scale_factor: window.scale_factor(),
            }
        }
    }
    fn refresh_style(&self, cx: &mut App) {
        let palette = self.palette(cx);
        self.calendar.set_palette(palette, cx);
        #[cfg(all(feature = "native-protocols", feature = "tray"))]
        self.notifications.set_palette(palette, cx);
        #[cfg(all(feature = "native-protocols", feature = "desktop"))]
        if let Some(handle) = self
            .keyboard_menu
            .visible_handle()
            .and_then(|h| h.downcast::<KeyboardMenuView>())
        {
            let _ = handle.update(cx, |v, _, cx| v.set_palette(palette, cx));
        }
        #[cfg(all(feature = "native-protocols", feature = "desktop"))]
        if let Some(handle) = self
            .application_menu
            .visible_handle()
            .and_then(|h| h.downcast::<ApplicationMenuView>())
        {
            let _ = handle.update(cx, |v, _, cx| v.set_palette(palette, cx));
        }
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
        #[cfg(all(feature = "native-protocols", feature = "tray"))]
        self.notifications.refresh_time(cx);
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
            #[cfg(feature = "native-protocols")]
            native_session: None,
            #[cfg(feature = "native-protocols")]
            native_state: PanelSnapshot::default(),
            #[cfg(feature = "native-protocols")]
            native_active: false,
            #[cfg(feature = "native-protocols")]
            native_ever_authorized: false,
            #[cfg(feature = "native-protocols")]
            _native_events: None,
            #[cfg(feature = "native-protocols")]
            window_background: WindowBackgroundAppearance::Opaque,
            #[cfg(all(feature = "native-protocols", feature = "tray"))]
            notifications: NotificationCenter::new(window, cx, false),
            #[cfg(all(feature = "native-protocols", feature = "tray"))]
            _notification_release: cx.on_release(|panel, cx| panel.notifications.retire(cx)),
            #[cfg(all(feature = "native-protocols", feature = "tray"))]
            _notification_quit: cx.on_app_quit(|panel, cx| {
                // Actual display transport errors may end the native loop
                // before its deferred guest event runs. Revoke before App
                // clears windows and any retained child notification views.
                panel.notifications.retire(cx);
                async {}
            }),
            #[cfg(all(feature = "native-protocols", feature = "desktop"))]
            application_menu: PointerPopup::new(window, cx, "Application menu"),
            #[cfg(all(feature = "native-protocols", feature = "desktop"))]
            menu_open: None,
            #[cfg(all(feature = "native-protocols", feature = "desktop"))]
            menu_pending: None,
            #[cfg(all(feature = "native-protocols", feature = "desktop"))]
            keyboard_menu: PointerPopup::new(window, cx, "Keyboard layouts"),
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
            pending_tray: None,
            #[cfg(feature = "tray")]
            tray_tinted: Default::default(),
        };
        panel.refresh_style(cx);
        #[cfg(feature = "native-protocols")]
        if native {
            // A real GPUI-owned layer and its first submitted buffer are
            // established before the persistent, same-connection guest queue.
            let weak = cx.weak_entity();
            window.on_next_frame(move |window, cx| {
                let _ = weak.update(cx, |panel, cx| panel.attach_native(window, cx));
            });
        }
        panel
    }
    #[cfg(feature = "native-protocols")]
    fn attach_native(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.native || self.native_session.is_some() {
            return;
        }
        let Some((session, events)) = PanelSession::attach(window) else {
            eprintln!(
                "Native Panel consumer unavailable on this Wayland window; using local panel controls"
            );
            return;
        };
        self.native_session = Some(Rc::new(session));
        let parent = window.window_handle();
        self._native_events = Some(cx.spawn(async move |_, cx| {
            while events.recv().await.is_ok() {
                let Some(parent) = parent.downcast::<Panel>() else {
                    break;
                };
                if parent
                    .update(cx, |panel, window, cx| panel.native_changed(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
        self.native_changed(window, cx);
    }
    #[cfg(feature = "native-protocols")]
    fn native_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.native_session.as_ref().cloned() else {
            return;
        };
        if !session.is_alive() {
            // A terminal native connection/role death cannot leave a headless
            // Panel worker alive. Secure snapshots or absence of grants on
            // an ordinary live layer are not terminal and take the path below.
            self.native_active = false;
            self.native_state = PanelSnapshot::default();
            #[cfg(all(feature = "native-protocols", feature = "tray"))]
            self.notifications.set_authorized(cx, false);
            self.dismiss_all(cx);
            self.native_session.take();
            window.remove_window();
            cx.quit();
            return;
        }
        let authorized = session.is_authorized();
        let next = session.snapshot();
        let active = authorized && next.current_appearance().is_some();
        let was_active = self.native_active;
        self.native_ever_authorized |= authorized;
        self.native_active = active;
        if was_active && !active {
            self.dismiss_all(cx);
        }
        #[cfg(all(feature = "native-protocols", feature = "tray"))]
        self.notifications.set_authorized(cx, active);
        #[cfg(all(feature = "native-protocols", feature = "desktop"))]
        if active {
            self.sync_application_menu(&next, cx);
        } else {
            self.close_application_menu(cx);
        }
        self.native_state = next;
        // A material global may be removed/rebound while the actual popup is
        // open, without changing its service Snapshot. Redraw its body for
        // the new effect state instead of leaving stale transparent pixels.
        #[cfg(feature = "desktop")]
        if let Some(handle) = self
            .controls
            .visible_handle()
            .and_then(|h| h.downcast::<QuickSettings>())
        {
            let _ = handle.update(cx, |_, _, cx| cx.notify());
        }
        let appearance = self.style(window, cx).appearance;
        let background = if appearance.opaque() {
            WindowBackgroundAppearance::Opaque
        } else if matches!(appearance.fill, bar::Fill::Gradient(_)) || !appearance.blur_allowed {
            WindowBackgroundAppearance::Transparent
        } else {
            WindowBackgroundAppearance::Blurred
        };
        if self.window_background != background {
            self.window_background = background;
            window.set_background_appearance(background);
        }
        #[cfg(all(feature = "native-protocols", feature = "desktop"))]
        if active && let Some((revision, id)) = session.take_activation_requested() {
            // App-requested opening only prepares a subtree, never activation.
            // Wait for a measured current top-level row before choosing its anchor.
            self.queue_application_menu(revision, id, false, cx);
        }
        cx.notify();
    }
    fn dismiss_native_popups(&mut self, cx: &mut Context<Self>) {
        #[cfg(all(feature = "native-protocols", feature = "tray"))]
        self.notifications.dismiss(cx);
        #[cfg(all(feature = "native-protocols", feature = "desktop"))]
        {
            self.close_application_menu(cx);
            self.keyboard_menu.dismiss(cx);
        }
        #[cfg(not(any(
            all(feature = "native-protocols", feature = "tray"),
            all(feature = "native-protocols", feature = "desktop")
        )))]
        let _ = cx;
    }
    fn dismiss_all(&mut self, cx: &mut Context<Self>) {
        self.dismiss_native_popups(cx);
        self.calendar.dismiss(cx);
        #[cfg(feature = "desktop")]
        {
            self.controls.dismiss(cx);
            self.user_menu.dismiss(cx);
            self.control_page = None;
            self.pending_control = None;
        }
        #[cfg(feature = "tray")]
        self.dismiss_tray(cx);
    }
    fn calendar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(all(feature = "native-protocols", feature = "desktop"))]
        {
            self.close_application_menu(cx);
            self.keyboard_menu.dismiss(cx);
        }
        #[cfg(feature = "desktop")]
        {
            self.controls.dismiss(cx);
            self.user_menu.dismiss(cx);
            self.control_page = None;
            self.pending_control = None;
        }
        #[cfg(feature = "tray")]
        self.dismiss_tray(cx);
        #[cfg(all(feature = "native-protocols", feature = "tray"))]
        if self.native_active {
            self.calendar.dismiss(cx);
            self.notifications.toggle(window, cx, self.palette(cx));
            return;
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
        self.dismiss_native_popups(cx);
        self.calendar.dismiss(cx);
        self.user_menu.dismiss(cx);
        #[cfg(feature = "tray")]
        self.dismiss_tray(cx);
        if crate::pointer_popup::repeated_request(
            &page,
            self.control_page.as_ref(),
            self.pending_control.as_ref().map(|(page, _)| page),
            self.controls.is_idle(),
        ) {
            self.controls.dismiss(cx);
            self.control_page = None;
            self.pending_control = None;
            cx.notify();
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
        let height = crate::pointer_popup::fit_popup_height(
            window,
            cx,
            page.recommended_height(&state.read(cx).snapshot),
        );
        #[cfg(feature = "native-protocols")]
        let actions = self
            .native_session
            .as_ref()
            .filter(|_| self.native_active)
            .map(|session| session.actions());
        let opts = anchored_left_options(
            window,
            self.geometry.left(key, window),
            page.width(),
            height,
        );
        self.control_page = Some(page);
        self.controls.toggle(opts, cx, move |_, cx| {
            cx.new(|cx| {
                let settings = if page == ControlPage::Overview {
                    QuickSettings::new(state, palette, cx)
                } else {
                    QuickSettings::for_page(state, palette, page, cx)
                };
                #[cfg(feature = "native-protocols")]
                let settings = settings.with_native_actions(actions);
                settings
            })
        });
    }
    #[cfg(feature = "desktop")]
    fn user_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_native_popups(cx);
        self.calendar.dismiss(cx);
        self.controls.dismiss(cx);
        self.control_page = None;
        self.pending_control = None;
        #[cfg(feature = "tray")]
        self.dismiss_tray(cx);
        let palette = self.palette(cx);
        #[cfg(feature = "native-protocols")]
        let authorized = self.native_active;
        #[cfg(not(feature = "native-protocols"))]
        let authorized = false;
        let opts = anchored_left_options(
            window,
            self.geometry.left("user", window),
            SESSION_MENU_WIDTH,
            crate::pointer_popup::fit_popup_height(window, cx, session_menu_height(authorized)),
        );
        self.user_menu.toggle(opts, cx, move |_, cx| {
            cx.new(|_| SessionMenuView::new(palette, authorized))
        });
    }
    #[cfg(feature = "tray")]
    fn dismiss_tray(&mut self, cx: &mut Context<Self>) {
        let active = self.active_tray.take().is_some() || self.pending_tray.is_some();
        self.pending_tray = None;
        self.tray_menu.dismiss(cx);
        if active {
            self.state
                .update(cx, |s, cx| s.tray_request(tray::Command::CloseMenu, cx));
        }
    }
    #[cfg(feature = "tray")]
    fn tray_action(
        &mut self,
        item: &tray::Item,
        right: bool,
        middle: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_native_popups(cx);
        self.calendar.dismiss(cx);
        self.controls.dismiss(cx);
        self.user_menu.dismiss(cx);
        self.control_page = None;
        self.pending_control = None;
        let id = item.id.clone();
        if !middle && item.menu_path.is_some() && (right || item.item_is_menu) {
            if self.active_tray.as_ref() == Some(&id)
                && (!self.tray_menu.is_idle() || self.pending_tray.is_some())
            {
                self.dismiss_tray(cx);
                return;
            }
            self.dismiss_tray(cx);
            // Wait for the real opened menu generation, then measure its
            // actual width before clamping the native popup's anchor.
            let previous = self.state.read(cx).tray.menu.as_ref().map(|m| m.generation);
            self.active_tray = Some(id.clone());
            self.pending_tray = Some((id.clone(), previous));
            self.state.update(cx, |s, cx| {
                s.tray_request(tray::Command::OpenMenu { id }, cx)
            });
            cx.notify();
        } else {
            self.dismiss_tray(cx);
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
    #[cfg(feature = "tray")]
    fn queued_tray_ready(&self, cx: &App) -> bool {
        let Some((item, previous)) = self.pending_tray.as_ref() else {
            return false;
        };
        let snapshot = &self.state.read(cx).tray;
        snapshot.menu.as_ref().is_some_and(|menu| {
            menu.item == *item
                && Some(menu.generation) != *previous
                && snapshot.items.iter().any(|entry| {
                    entry.id == *item
                        && entry.status != "Passive"
                        && entry.menu_path.as_deref() == Some(menu.path.as_str())
                })
        })
    }
    #[cfg(feature = "tray")]
    fn open_queued_tray_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.tray_menu.is_idle() || !self.queued_tray_ready(cx) {
            return;
        }
        let Some((id, _)) = self.pending_tray.take() else {
            return;
        };
        let key = tray_key(&id);
        let Some(bounds) = self.geometry.bounds_for_popup(&key) else {
            self.dismiss_tray(cx);
            return;
        };
        let state = self.state.clone();
        let palette = self.palette(cx);
        let (width, height) = tray_menu::popup_size(state.read(cx).tray.menu.as_ref(), window, cx);
        let options = anchored_left_options(
            window,
            bounds.origin.x + px(bar::PLATE_INSET),
            width,
            height,
        );
        self.tray_menu.toggle(options, cx, move |window, cx| {
            cx.new(|cx| TrayMenuView::new(state, id, palette, window, cx))
        });
    }
    #[cfg(all(feature = "native-protocols", feature = "desktop"))]
    fn keyboard_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.native_active {
            return;
        }
        let opened = !self.keyboard_menu.is_idle();
        self.dismiss_all(cx);
        if opened {
            return;
        }
        let Some(session) = self.native_session.as_ref() else {
            return;
        };
        let weak = Rc::downgrade(session);
        let count = match &self.state.read(cx).snapshot.keyboard {
            Availability::Ready(keyboard) if keyboard.layouts.len() > 1 => keyboard.layouts.len(),
            _ => return,
        };
        let options = anchored_left_options(
            window,
            self.geometry.left("keyboard", window),
            keyboard_menu::WIDTH,
            crate::pointer_popup::fit_popup_height(window, cx, keyboard_menu::height(count)),
        );
        let state = self.state.clone();
        let palette = self.palette(cx);
        self.keyboard_menu.toggle(options, cx, move |_, cx| {
            cx.new(|cx| KeyboardMenuView::new(state, weak, palette, cx))
        });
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
    #[cfg(all(feature = "native-protocols", feature = "desktop"))]
    fn close_application_menu(&mut self, cx: &mut Context<Self>) {
        self.menu_pending = None;
        if let Some(intent) = self.menu_open.take()
            && let Some(session) = &self.native_session
        {
            session.actions().close(intent.key.0, intent.key.1);
        }
        self.application_menu.dismiss(cx);
    }
    #[cfg(all(feature = "native-protocols", feature = "desktop"))]
    fn sync_application_menu(&mut self, next: &PanelSnapshot, cx: &mut Context<Self>) {
        let Some(intent) = self.menu_open else {
            if let Some(pending) = self.menu_pending
                && next
                    .menu
                    .as_ref()
                    .is_none_or(|m| m.revision != pending.key.0)
            {
                self.menu_pending = None;
            }
            return;
        };
        let (old_revision, id) = intent.key;
        let compatible = self
            .native_state
            .menu
            .as_ref()
            .zip(next.menu.as_ref())
            .is_some_and(|(old, new)| application_menu::compatible_revision(old, new, id));
        if !compatible {
            self.close_application_menu(cx);
            return;
        }
        let Some(menu) = next.menu.clone() else {
            self.close_application_menu(cx);
            return;
        };
        if let Some(handle) = self
            .application_menu
            .visible_handle()
            .and_then(|h| h.downcast::<ApplicationMenuView>())
        {
            let current = handle
                .update(cx, |view, window, cx| {
                    view.update_snapshot(Some(menu.clone()), window, cx)
                })
                .unwrap_or(false);
            if !current {
                self.close_application_menu(cx);
                return;
            }
        } else if old_revision != menu.revision && !self.application_menu.is_idle() {
            // The role is opening while the application supplied its lazy
            // children. Cancel the stale role and reopen the same verified
            // subtree once that role has actually closed.
            self.application_menu.dismiss(cx);
            self.menu_open = None;
            self.menu_pending = Some(intent.with_revision(menu.revision));
            return;
        }
        self.menu_open = Some(intent.with_revision(menu.revision));
    }
    #[cfg(all(feature = "native-protocols", feature = "desktop"))]
    fn queue_application_menu(
        &mut self,
        revision: u32,
        id: i32,
        explicit_click: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self
            .native_state
            .menu
            .as_ref()
            .filter(|menu| menu.revision == revision && menu.has_menu && !menu.limited)
        else {
            return;
        };
        if menu.item(id).is_none_or(|item| {
            item.parent != 0 || !item.enabled() || !item.visible() || !item.submenu()
        }) {
            return;
        }
        let key = (revision, id);
        if let Some(pending) = self.menu_pending.as_mut()
            && pending.confirm(key, explicit_click)
        {
            return;
        }
        if !self.application_menu.is_idle()
            && let Some(active) = self.menu_open.as_mut()
            && active.confirm(key, explicit_click)
        {
            return;
        }
        self.close_application_menu(cx);
        self.menu_pending = Some(MenuIntent::new(key, explicit_click));
        cx.notify();
    }
    #[cfg(all(feature = "native-protocols", feature = "desktop"))]
    fn application_click(
        &mut self,
        revision: u32,
        id: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) =
            self.native_state.menu.as_ref().filter(|m| {
                self.native_active && m.revision == revision && m.has_menu && !m.limited
            })
        else {
            return;
        };
        let Some(item) = menu
            .item(id)
            .filter(|i| i.parent == 0 && i.visible() && i.enabled() && !i.separator())
        else {
            return;
        };
        if !item.submenu() {
            if let Some(session) = self.native_session.as_ref() {
                session.actions().activate(revision, id, window);
            }
            self.close_application_menu(cx);
        } else if crate::pointer_popup::repeated_request(
            &(revision, id),
            self.menu_open.as_ref().and_then(|intent| {
                intent.toggle_key(self.application_menu.visible_handle().is_some())
            }),
            self.menu_pending
                .as_ref()
                .and_then(MenuIntent::explicit_key),
            self.application_menu.is_idle(),
        ) {
            // A repeated pointer release cancels an unconsumed queued open.
            // Hover/remote prepare still goes through the idempotent queue.
            self.close_application_menu(cx);
            cx.notify();
        } else {
            self.queue_application_menu(revision, id, true, cx);
        }
    }
    #[cfg(all(feature = "native-protocols", feature = "desktop"))]
    fn open_queued_application_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.native_active || !self.application_menu.is_idle() {
            return;
        }
        let Some(intent) = self.menu_pending.take() else {
            return;
        };
        let (revision, id) = intent.key;
        let Some(menu) = self
            .native_state
            .menu
            .as_ref()
            .filter(|m| m.revision == revision && m.has_menu && !m.limited)
            .cloned()
        else {
            return;
        };
        let Some(item) = menu
            .item(id)
            .filter(|i| i.parent == 0 && i.visible() && i.enabled() && i.submenu())
        else {
            return;
        };
        let key = menu_key(item.id);
        let Some(bounds) = self.geometry.bounds_for_popup(&key) else {
            return;
        };
        let Some(session) = self.native_session.as_ref() else {
            return;
        };
        let actions = session.actions();
        if !actions.open(revision, id) {
            return;
        }
        self.calendar.dismiss(cx);
        self.controls.dismiss(cx);
        self.control_page = None;
        self.pending_control = None;
        self.user_menu.dismiss(cx);
        #[cfg(feature = "tray")]
        {
            self.dismiss_tray(cx);
            self.notifications.dismiss(cx);
        }
        self.keyboard_menu.dismiss(cx);
        let palette = self.palette(cx);
        let (width, height) = application_menu::popup_size(&menu, id, window, cx);
        let opts = anchored_left_options(
            window,
            bounds.origin.x + px(bar::PLATE_INSET),
            width,
            height,
        );
        self.menu_open = Some(intent);
        self.application_menu.toggle(opts, cx, move |window, cx| {
            cx.new(|cx| ApplicationMenuView::new(actions, menu, id, palette, window, cx))
        });
    }
    #[cfg(all(feature = "native-protocols", feature = "desktop"))]
    fn app_entry(
        &self,
        style: &StripStyle,
        menu: &MenuSnapshot,
        id: i32,
        text: &str,
        application: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = menu_key(id);
        let revision = menu.revision;
        let checked = self
            .menu_open
            .is_some_and(|intent| intent.key == (revision, id))
            && self.application_menu.visible_handle().is_some();
        let row = self
            .geometry
            .measure(&key, panel_strip::menu(style, text, application, checked));
        let Some(item) = menu
            .item(id)
            .filter(|i| i.enabled() && i.visible() && !i.separator())
        else {
            return row.into_any_element();
        };
        let row = row.id(key).cursor_pointer().on_mouse_up(
            MouseButton::Left,
            cx.listener(move |panel, _, w, cx| panel.application_click(revision, id, w, cx)),
        );
        if item.submenu() {
            row.on_hover(cx.listener(move |panel, hovered, _, cx| {
                if *hovered && (panel.menu_open.is_some() || panel.menu_pending.is_some()) {
                    panel.queue_application_menu(revision, id, false, cx);
                }
            }))
            .into_any_element()
        } else {
            row.into_any_element()
        }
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
    #[cfg(feature = "native-protocols")]
    fn decorate_native(
        &self,
        mut root: Div,
        style: &StripStyle,
        clock_checked: bool,
        cx: &App,
    ) -> Div {
        let Some(session) = self.native_session.as_ref() else {
            return root;
        };
        let weak = Rc::downgrade(session);
        if self.native_active
            && let Some(status) = self.native_state.status.as_ref()
        {
            for item in status.items.iter().filter(|i| i.placed() && i.highlighted) {
                if item.width > 6 && item.height > 8 {
                    root = root.child(
                        div()
                            .absolute()
                            .left(px(item.x as f32 + 3.))
                            .top(px(item.y as f32 + 4.))
                            .w(px(item.width as f32 - 6.))
                            .h(px(item.height as f32 - 8.))
                            .rounded(px(style.small_radius))
                            .bg(gpui::rgba(style.appearance.checked_plate())),
                    );
                }
            }
        }
        let mut selected = clock_checked.then(|| "clock".to_owned());
        #[cfg(feature = "desktop")]
        {
            if self.user_menu.visible_handle().is_some() {
                selected = Some("user".into());
            }
            if let Some(page) = self
                .control_page
                .filter(|_| self.controls.visible_handle().is_some())
            {
                selected = Some(
                    match page {
                        ControlPage::Sound => "volume",
                        ControlPage::Bluetooth => "bluetooth",
                        ControlPage::Network | ControlPage::Ethernet => "network",
                        ControlPage::Battery => "battery",
                        _ => "control",
                    }
                    .into(),
                );
            }
            if self.keyboard_menu.visible_handle().is_some() {
                selected = Some("keyboard".to_owned());
            }
            if let Some(intent) = self
                .menu_open
                .filter(|_| self.application_menu.visible_handle().is_some())
            {
                selected = Some(menu_key(intent.key.1));
            }
        }
        #[cfg(feature = "tray")]
        if let Some(id) = self
            .active_tray
            .as_ref()
            .filter(|_| self.tray_menu.visible_handle().is_some())
        {
            selected = Some(tray_key(id));
        }
        #[cfg(feature = "desktop")]
        let battery_labeled = self.state.read(cx).snapshot.bar.battery_percentage;
        #[cfg(not(feature = "desktop"))]
        let battery_labeled = {
            let _ = cx;
            false
        };
        let geometry = self.geometry.clone();
        let style = style.clone();
        let active = self.native_active;
        root.overflow_hidden().child(
            canvas(
                move |_, _, cx| {
                    let Some(session) = weak.upgrade() else {
                        return;
                    };
                    session.set_status_area(if active {
                        geometry
                            .bounds_for_popup("native-status")
                            .and_then(native_area)
                    } else {
                        None
                    });
                    let blur =
                        if !active || !style.appearance.blur_allowed || style.appearance.opaque() {
                            NativeLayerBlur::Disabled
                        } else if matches!(style.appearance.fill, bar::Fill::Gradient(_)) {
                            selected
                                .as_ref()
                                .and_then(|key| {
                                    geometry
                                        .bounds_for_popup(key)
                                        .map(|b| selected_blur(b, key, &style, battery_labeled))
                                })
                                .unwrap_or(NativeLayerBlur::Disabled)
                        } else {
                            NativeLayerBlur::Default
                        };
                    let weak = Rc::downgrade(&session);
                    cx.defer(move |_| {
                        if let Some(session) = weak.upgrade() {
                            session.set_layer_blur(blur);
                        }
                    });
                },
                |_, (), _, _| {},
            )
            .absolute()
            .left(px(0.))
            .top(px(0.))
            .size_full(),
        )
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

#[cfg(all(feature = "native-protocols", feature = "desktop"))]
fn menu_key(id: i32) -> String {
    format!("application:{id}")
}

#[cfg(feature = "native-protocols")]
fn native_area(bounds: Bounds<Pixels>) -> Option<StatusArea> {
    let x = f32::from(bounds.origin.x).ceil() as i32;
    let y = f32::from(bounds.origin.y).ceil() as i32;
    let width = f32::from(bounds.origin.x + bounds.size.width).floor() as i32 - x;
    let height = f32::from(bounds.origin.y + bounds.size.height).floor() as i32 - y;
    (x >= 0 && y >= 0 && width > 0 && height > 0).then_some(StatusArea {
        x,
        y,
        width,
        height,
    })
}
#[cfg(feature = "native-protocols")]
fn selected_blur(
    bounds: Bounds<Pixels>,
    key: &str,
    style: &StripStyle,
    battery_labeled: bool,
) -> NativeLayerBlur {
    let dim = f32::from(bounds.size.width);
    let (mut left, mut right, glyph) = if key == "user" {
        (9., 3., Some(bar::ICON_SIZE))
    } else if key == "clock" {
        (3., 9., None)
    } else if key == "battery" {
        (3., 3., (!battery_labeled).then_some(bar::BATTERY_WIDTH))
    } else if key.starts_with("tray:")
        || ["volume", "bluetooth", "network", "control"].contains(&key)
    {
        (3., 3., Some(bar::ICON_SIZE))
    } else {
        (3., 3., None)
    };
    if let Some(glyph) = glyph {
        let delta = bar::plate_inset_delta(dim - left - right, glyph, style.scale_factor);
        left += delta;
        right += delta;
    }
    let x = (f32::from(bounds.origin.x) + left).ceil() as i32;
    let y = (f32::from(bounds.origin.y) + bar::PLATE_Y).ceil() as i32;
    let width = (dim - left - right).floor() as i32;
    let height = (f32::from(bounds.size.height) - 2. * bar::PLATE_Y).floor() as i32;
    if width > 0 && height > 0 {
        NativeLayerBlur::Region {
            x,
            y,
            width,
            height,
            radius: style.small_radius.round().max(0.) as i32,
        }
    } else {
        NativeLayerBlur::Disabled
    }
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
        #[cfg(all(feature = "native-protocols", feature = "desktop"))]
        if self.application_menu.is_idle() && self.menu_pending.is_none() {
            self.menu_open = None;
        }
        #[cfg(all(feature = "native-protocols", feature = "desktop"))]
        if self.menu_pending.is_some() && self.application_menu.is_idle() {
            let weak = cx.weak_entity();
            window.on_next_frame(move |window, cx| {
                let _ = weak.update(cx, |panel, cx| {
                    panel.open_queued_application_menu(window, cx)
                });
            });
        }
        #[cfg(feature = "tray")]
        {
            if self.tray_menu.is_idle() && self.pending_tray.is_none() {
                self.active_tray = None;
            }
            if self.tray_menu.is_idle() && self.queued_tray_ready(cx) {
                let weak = cx.weak_entity();
                window.on_next_frame(move |window, cx| {
                    let _ = weak.update(cx, |panel, cx| panel.open_queued_tray_menu(window, cx));
                });
            }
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
        let _ = &mut leading;
        #[cfg(all(feature = "native-protocols", feature = "desktop"))]
        if self.native_active
            && let Some(menu) = self.native_state.menu.as_ref()
        {
            let app = menu.children(0).find(|i| i.role == 1);
            if !menu.title.is_empty() {
                if let Some(item) = app {
                    leading.push(self.app_entry(&style, menu, item.id, &menu.title, true, cx));
                } else {
                    leading.push(
                        panel_strip::menu(&style, &menu.title, true, false).into_any_element(),
                    );
                }
            }
            if menu.has_menu && !menu.limited {
                for item in menu.children(0).filter(|i| i.role != 1 && !i.separator()) {
                    leading.push(self.app_entry(
                        &style,
                        menu,
                        item.id,
                        &application_menu::plain_label(&item.label),
                        false,
                        cx,
                    ));
                }
            }
        }
        #[cfg(feature = "native-protocols")]
        if self.native_active
            && let Some(status) = self.native_state.status.as_ref()
        {
            let desired = status.items.iter().fold(0i32, |sum, item| {
                sum.saturating_add(item.desired_width.max(0))
            });
            if desired > 0 {
                trailing.push(
                    self.geometry
                        .measure(
                            "native-status",
                            div()
                                .relative()
                                .h_full()
                                .w(px(desired as f32))
                                .min_w(px(0.))
                                .flex_shrink_1(),
                        )
                        .into_any_element(),
                );
            }
        }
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
            #[cfg(feature = "native-protocols")]
            if self.native_active
                && let Availability::Ready(k) = &snapshot.keyboard
                && k.layouts.len() > 1
            {
                trailing.push(
                    self.geometry
                        .measure(
                            "keyboard",
                            panel_strip::keyboard(
                                &style,
                                &k.current.to_uppercase(),
                                self.keyboard_menu.visible_handle().is_some(),
                            ),
                        )
                        .id("keyboard")
                        .cursor_pointer()
                        .on_click(
                            cx.listener(|panel, _, window, cx| panel.keyboard_popup(window, cx)),
                        )
                        .into_any_element(),
                );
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
        #[cfg(all(feature = "native-protocols", feature = "tray"))]
        let clock_checked = if self.native_active {
            self.notifications.is_open()
        } else {
            self.calendar.is_open()
        };
        #[cfg(not(all(feature = "native-protocols", feature = "tray")))]
        let clock_checked = self.calendar.is_open();
        trailing.push(
            self.geometry
                .measure(
                    "clock",
                    panel_strip::clock(&style, &self.clock_label, clock_checked),
                )
                .id("clock")
                .cursor_pointer()
                .on_click(cx.listener(|panel, _, w, cx| panel.calendar(w, cx)))
                .into_any_element(),
        );
        let _ = self.native;
        #[cfg(feature = "native-protocols")]
        if self.native_ever_authorized && !self.native_active {
            // Secure/revoked snapshot never leaves private menu, account,
            // tray, notification or clock data painted in the external layer.
            leading.clear();
            trailing.clear();
        }
        let root = panel_strip::strip(&style, leading, trailing);
        #[cfg(feature = "native-protocols")]
        let root = self.decorate_native(root, &style, clock_checked, cx);
        root.id("panel-row").on_mouse_down(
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

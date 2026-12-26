// SPDX-License-Identifier: MIT
//! Reusable pointer-only, parent-anchored native popup lifecycle. No keyboard
//! focus or grab, no guessed compositor-global window coordinates.
use gpui::{
    AnyWindowHandle, App, Bounds, Context, Entity, Pixels, Render, Subscription, Window,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, point,
    popup::{PopupAnchor, PopupConstraintAdjustment, PopupGravity, PopupOptions},
    px, size,
};
use lawn_panel::calendar_model::{PopupAction, PopupGate};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
struct State {
    gate: PopupGate<AnyWindowHandle>,
    error: Option<String>,
}
pub struct PointerPopup {
    state: Rc<RefCell<State>>,
    label: &'static str,
    _closed: Subscription,
    _release: Subscription,
}

/// Available vertical space below the top panel in the actual display's
/// visible workarea. The Wayland positioner can further constrain a popup on
/// an ordinary desktop; no guessed global window coordinate is used.
pub fn fit_popup_height(window: &Window, cx: &App, preferred: f32) -> f32 {
    let gap = lawn_panel::bar::POPUP_GAP;
    let room = window.display(cx).map(|display| {
        let full = display.bounds();
        let visible = display.visible_bounds();
        let top = (visible.origin.y - full.origin.y).as_f32().max(0.);
        let bottom = (top + visible.size.height.as_f32()).min(full.size.height.as_f32());
        (bottom - top.max(lawn_panel::HEIGHT as f32 + gap) - gap)
            .floor()
            .max(1.)
    });
    preferred.ceil().max(1.).min(room.unwrap_or(f32::MAX))
}

pub fn anchored_options(
    window: &Window,
    right_edge: Pixels,
    width: f32,
    height: f32,
) -> WindowOptions {
    let viewport = window.viewport_size();
    let x = right_edge
        .max(px(0.))
        .min((viewport.width - px(1.)).max(px(0.)));
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(width), px(height)),
        })),
        kind: WindowKind::AnchoredPopup(PopupOptions {
            parent: window.window_handle(),
            anchor_rect: Bounds {
                origin: point(x, px(0.)),
                size: size(px(1.), viewport.height.max(px(1.))),
            },
            anchor: PopupAnchor::BottomRight,
            gravity: PopupGravity::BottomLeft,
            // Keep the original flip/slide behavior. Lawn's current
            // positioner (ea549f9 xdg_positioner.rs) can score a reversed
            // flipped+resized range as visible and produce a 1px popup.
            // The measured workarea cap and scrolling own vertical fitting.
            constraint_adjustment: PopupConstraintAdjustment::SLIDE_X
                | PopupConstraintAdjustment::FLIP_Y,
            offset: point(px(0.), px(lawn_panel::bar::POPUP_GAP)),
            grab: false,
        }),
        titlebar: None,
        window_background: WindowBackgroundAppearance::Transparent,
        focus: false,
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    }
}
/// Source panel geometry: align at entry's logical left+inset and clamp
/// against the panel viewport's two output-local edges with 6px margins.
/// Wayland popup parent remains the compositor's actual panel surface.
pub fn anchored_left_options(
    window: &Window,
    left: Pixels,
    width: f32,
    height: f32,
) -> WindowOptions {
    let margin = px(lawn_panel::bar::POPUP_GAP);
    let viewport = window.viewport_size();
    let right = (viewport.width - px(width) - margin).max(margin);
    let x = left.max(margin).min(right);
    let mut options = anchored_options(window, x, width, height);
    if let WindowKind::AnchoredPopup(popup) = &mut options.kind {
        popup.anchor = PopupAnchor::BottomLeft;
        popup.gravity = PopupGravity::BottomRight;
    }
    options
}
fn close_handle(handle: AnyWindowHandle, cx: &mut App) -> bool {
    handle
        .update(cx, |_, window, _| window.remove_window())
        .is_ok()
}
fn retire(state: &Rc<RefCell<State>>, cx: &mut App) {
    let handle = state.borrow_mut().gate.retire();
    if let Some(handle) = handle {
        // The gate is Dead now, even if an opening task completes later.
        // Do not recursively emit window_closed while GPUI is delivering its
        // parent window_closed subscribers. Retire only this exact child
        // after the current effect cycle so descendants receive their own
        // closure events as well.
        cx.defer(move |cx| {
            close_handle(handle, cx);
        });
    }
}
impl PointerPopup {
    pub fn new<T: 'static>(window: &Window, cx: &mut Context<T>, label: &'static str) -> Self {
        let state = Rc::new(RefCell::new(State::default()));
        let parent_id = window.window_handle().window_id();
        let on_close = state.clone();
        let owner = cx.weak_entity();
        let closed = cx.on_window_closed(move |cx, id| {
            if id == parent_id {
                retire(&on_close, cx);
            } else {
                let reset = {
                    let mut state = on_close.borrow_mut();
                    if let Some(handle) = state.gate.handle().filter(|h| h.window_id() == id) {
                        state.gate.closed(handle)
                    } else {
                        false
                    }
                };
                if reset {
                    // Removing a child from a parent widget callback may
                    // synchronously invoke on_window_closed while GPUI has
                    // leased the parent's entity. Clear the exact child
                    // gate immediately, but never lease that entity again
                    // from this callback. Redraw the live parent after the
                    // current effect cycle, without touching popup state.
                    let owner = owner.clone();
                    cx.defer(move |cx| {
                        if cx
                            .windows()
                            .iter()
                            .any(|window| window.window_id() == parent_id)
                            && let Some(owner) = owner.upgrade()
                        {
                            cx.notify(owner.entity_id());
                        }
                    });
                }
            }
        });
        let on_release = state.clone();
        let release = cx.on_release(move |_, cx| retire(&on_release, cx));
        Self {
            state,
            label,
            _closed: closed,
            _release: release,
        }
    }
    pub fn is_idle(&self) -> bool {
        self.state.borrow().gate.is_closed()
    }
    pub fn visible_handle(&self) -> Option<AnyWindowHandle> {
        self.state.borrow().gate.visible()
    }

    /// Dismiss a child or cancel a pending request, without opening another.
    pub fn dismiss<T: 'static>(&self, cx: &mut Context<T>) {
        let action = self.state.borrow_mut().gate.dismiss();
        if let PopupAction::Close(handle) = action {
            if handle
                .update(cx, |_, window, _| window.remove_window())
                .is_err()
            {
                self.state.borrow_mut().gate.closed(handle);
            }
            cx.notify();
        }
    }

    /// Toggle one attached child. If opening is pending, cancel/reinstate the
    /// request in place; never create another native surface for it.
    pub fn toggle<T: 'static, V: Render + 'static>(
        &self,
        options: WindowOptions,
        cx: &mut Context<T>,
        build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
    ) {
        let action = {
            let mut state = self.state.borrow_mut();
            state.error = None;
            state.gate.toggle()
        };
        match action {
            PopupAction::Wait => return,
            PopupAction::Close(handle) => {
                if handle
                    .update(cx, |_, window, _| window.remove_window())
                    .is_err()
                {
                    self.state.borrow_mut().gate.closed(handle);
                }
                cx.notify();
                return;
            }
            PopupAction::Open => {}
        }
        let task = cx.open_window(options, build);
        let state = self.state.clone();
        let label = self.label;
        cx.spawn(async move |owner, cx| {
            let result = task.await;
            match result {
                Ok(handle) => {
                    let handle: AnyWindowHandle = handle.into();
                    let live = cx.update(|cx| cx.windows().contains(&handle));
                    let keep = {
                        let mut state = state.borrow_mut();
                        if live {
                            state.gate.opened(handle)
                        } else {
                            if state.gate.failed() {
                                state.error = Some(format!("{label} closed by compositor"));
                            }
                            false
                        }
                    };
                    if !keep || owner.update(cx, |_, cx| cx.notify()).is_err() {
                        let closed = cx.update(|cx| close_handle(handle, cx));
                        if !closed {
                            state.borrow_mut().gate.closed(handle);
                        }
                    } else {
                        // The parent may have supplied updated state while the
                        // platform opened the window; give the view one repaint.
                        let handle = handle.downcast::<V>().expect("popup view type");
                        let _ = handle.update(cx, |_, _, cx| cx.notify());
                    }
                }
                Err(err) => {
                    let mut state = state.borrow_mut();
                    if state.gate.failed() {
                        eprintln!("{label} popup creation failed: {err}");
                        state.error = Some(format!("Cannot open {label}: {err}"));
                    }
                    drop(state);
                    let _ = owner.update(cx, |_, cx| cx.notify());
                }
            }
        })
        .detach();
    }
}

#[cfg(all(test, feature = "visual-capture"))]
mod tests {
    use super::*;
    use gpui::{
        AppContext, HeadlessAppContext, InteractiveElement, IntoElement, MouseButton,
        MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, PlatformInput, Styled,
        WindowHandle, div, rgb,
    };
    use std::sync::Arc;

    struct Child;
    impl Render for Child {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().bg(rgb(0x343434)).child("Popup")
        }
    }

    /// The same parent-owned popup lifecycle as Panel's widget dispatch,
    /// with real GPUI window operations and pointer events, no services.
    struct Parent {
        a: PointerPopup,
        b: PointerPopup,
    }
    impl Parent {
        fn new(window: &Window, cx: &mut Context<Self>) -> Self {
            Self {
                a: PointerPopup::new(window, cx, "A"),
                b: PointerPopup::new(window, cx, "B"),
            }
        }
        fn toggle_a(&self, window: &mut Window, cx: &mut Context<Self>) {
            self.b.dismiss(cx);
            self.a
                .toggle(anchored_options(window, px(64.), 128., 80.), cx, |_, cx| {
                    cx.new(|_| Child)
                });
        }
        fn toggle_b(&self, window: &mut Window, cx: &mut Context<Self>) {
            self.a.dismiss(cx);
            self.b.toggle(
                anchored_options(window, px(144.), 128., 80.),
                cx,
                |_, cx| cx.new(|_| Child),
            );
        }
    }
    impl Render for Parent {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .flex()
                .bg(rgb(0x222222))
                .child(
                    div()
                        .id("widget-a")
                        .w(px(80.))
                        .h(px(40.))
                        .bg(rgb(if self.a.visible_handle().is_some() {
                            0x4477aa
                        } else {
                            0x555555
                        }))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|parent, _, window, cx| parent.toggle_a(window, cx)),
                        )
                        .child("A"),
                )
                .child(
                    div()
                        .id("widget-b")
                        .w(px(80.))
                        .h(px(40.))
                        .bg(rgb(if self.b.visible_handle().is_some() {
                            0x4477aa
                        } else {
                            0x555555
                        }))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|parent, _, window, cx| parent.toggle_b(window, cx)),
                        )
                        .child("B"),
                )
        }
    }
    fn settle<T: Render + 'static>(app: &mut HeadlessAppContext, parent: WindowHandle<T>) {
        app.run_until_parked();
        app.update_window(parent.into(), |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        app.run_until_parked();
    }
    fn click<T: Render + 'static>(app: &mut HeadlessAppContext, parent: WindowHandle<T>, x: f32) {
        let position = point(px(x), px(20.));
        let events = [
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                modifiers: Default::default(),
                pressed_button: None,
            }),
            PlatformInput::MouseDown(MouseDownEvent {
                position,
                button: MouseButton::Left,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }),
            PlatformInput::MouseUp(MouseUpEvent {
                position,
                button: MouseButton::Left,
                modifiers: Default::default(),
                click_count: 1,
            }),
        ];
        for event in events {
            app.update_window(parent.into(), |_, window, cx| {
                window.dispatch_event(event, cx)
            })
            .unwrap();
        }
        settle(app, parent);
    }
    fn assert_state(app: &mut HeadlessAppContext, parent: WindowHandle<Parent>, a: bool, b: bool) {
        app.update(|cx| {
            let (a_open, b_open, a_idle, b_idle) = parent
                .update(cx, |view, _, _| {
                    (
                        view.a.visible_handle().is_some(),
                        view.b.visible_handle().is_some(),
                        view.a.is_idle(),
                        view.b.is_idle(),
                    )
                })
                .unwrap();
            assert_eq!((a_open, b_open, a_idle, b_idle), (a, b, !a, !b));
            assert_eq!(cx.windows().len(), 1 + usize::from(a) + usize::from(b));
        });
    }
    #[test]
    fn actual_widget_toggle_switch_external_close_and_parent_retirement() {
        let mut app = HeadlessAppContext::with_platform(
            gpui_platform::current_text_system(),
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );
        let parent = app
            .open_window(size(px(240.), px(60.)), |window, cx| {
                cx.new(|cx| Parent::new(window, cx))
            })
            .unwrap();
        settle(&mut app, parent);
        assert_state(&mut app, parent, false, false);
        for _ in 0..3 {
            click(&mut app, parent, 40.);
            assert_state(&mut app, parent, true, false);
            click(&mut app, parent, 40.);
            assert_state(&mut app, parent, false, false);
        }
        click(&mut app, parent, 40.);
        assert_state(&mut app, parent, true, false);
        click(&mut app, parent, 120.);
        assert_state(&mut app, parent, false, true);
        click(&mut app, parent, 40.);
        assert_state(&mut app, parent, true, false);
        let child = app.update(|cx| {
            parent
                .update(cx, |view, _, _| view.a.visible_handle().unwrap())
                .unwrap()
        });
        app.update(|cx| assert!(close_handle(child, cx)));
        settle(&mut app, parent);
        assert_state(&mut app, parent, false, false);
        click(&mut app, parent, 120.);
        assert_state(&mut app, parent, false, true);
        app.update(|cx| assert!(close_handle(parent.into(), cx)));
        app.run_until_parked();
        app.update(|cx| assert!(cx.windows().is_empty()));
    }
    #[test]
    fn actual_late_cancelled_sibling_cannot_close_current_widget() {
        let mut app = HeadlessAppContext::with_platform(
            gpui_platform::current_text_system(),
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );
        let parent = app
            .open_window(size(px(240.), px(60.)), |window, cx| {
                cx.new(|cx| Parent::new(window, cx))
            })
            .unwrap();
        // A's open completion has not yet been delivered to its owner.
        // Switching to B must cancel A; closing the late A handle must
        // neither reenter the parent nor clear B's distinct popup gate.
        app.update(|cx| {
            parent
                .update(cx, |view, window, cx| {
                    view.toggle_a(window, cx);
                    view.toggle_b(window, cx);
                })
                .unwrap();
        });
        settle(&mut app, parent);
        assert_state(&mut app, parent, false, true);
        click(&mut app, parent, 40.);
        assert_state(&mut app, parent, true, false);
        app.update(|cx| assert!(close_handle(parent.into(), cx)));
        app.run_until_parked();
        app.update(|cx| assert!(cx.windows().is_empty()));
    }
    struct Nested {
        popup: PointerPopup,
        depth: usize,
    }
    impl Nested {
        fn new(window: &Window, cx: &mut Context<Self>, depth: usize) -> Self {
            Self {
                popup: PointerPopup::new(window, cx, "nested"),
                depth,
            }
        }
    }
    impl Render for Nested {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let depth = self.depth;
            div().size_full().bg(rgb(0x555555)).child(
                div()
                    .id("open-descendant")
                    .w(px(80.))
                    .h(px(40.))
                    .child("Open")
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(move |view, _, window, cx| {
                            if depth < 2 {
                                view.popup.toggle(
                                    anchored_options(window, px(64.), 128., 80.),
                                    cx,
                                    move |window, cx| {
                                        cx.new(|cx| Nested::new(window, cx, depth + 1))
                                    },
                                );
                            }
                        }),
                    ),
            )
        }
    }
    #[test]
    fn actual_nested_popup_parent_retirement_delivers_descendant_cleanup() {
        let mut app = HeadlessAppContext::with_platform(
            gpui_platform::current_text_system(),
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );
        let parent = app
            .open_window(size(px(240.), px(60.)), |window, cx| {
                cx.new(|cx| Nested::new(window, cx, 0))
            })
            .unwrap();
        settle(&mut app, parent);
        click(&mut app, parent, 40.);
        let child = app.update(|cx| {
            parent
                .update(cx, |view, _, _| {
                    view.popup
                        .visible_handle()
                        .unwrap()
                        .downcast::<Nested>()
                        .unwrap()
                })
                .unwrap()
        });
        click(&mut app, child, 40.);
        app.update(|cx| assert_eq!(cx.windows().len(), 3));
        app.update(|cx| assert!(close_handle(parent.into(), cx)));
        app.run_until_parked();
        app.update(|cx| {
            assert!(
                cx.windows().is_empty(),
                "retired parent left a nested window"
            )
        });
    }
    #[test]
    fn top_popup_fits_display_without_flipped_resize_flag() {
        let mut app = HeadlessAppContext::with_platform(
            gpui_platform::current_text_system(),
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );
        let parent = app
            .open_window(size(px(1920.), px(32.)), |_, cx| cx.new(|_| Child))
            .unwrap();
        app.update_window(parent.into(), |_, window, cx| {
            // Headless platform reports the actual fixture display 1920x1080.
            // 32 panel +6 gap +6 bottom margin fits a measured long popup.
            assert_eq!(fit_popup_height(window, cx, 2000.), 1036.);
            let options = anchored_left_options(window, px(49.), 168., 36.);
            let WindowKind::AnchoredPopup(popup) = options.kind else {
                panic!("not a popup");
            };
            assert_eq!(
                popup.constraint_adjustment,
                PopupConstraintAdjustment::SLIDE_X | PopupConstraintAdjustment::FLIP_Y
            );
            assert!(
                !popup
                    .constraint_adjustment
                    .contains(PopupConstraintAdjustment::RESIZE_Y)
            );
        })
        .unwrap();
    }

    #[test]
    fn actual_parent_close_cancels_late_open() {
        let mut app = HeadlessAppContext::with_platform(
            gpui_platform::current_text_system(),
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );
        let parent = app
            .open_window(size(px(240.), px(60.)), |window, cx| {
                cx.new(|cx| Parent::new(window, cx))
            })
            .unwrap();
        app.update(|cx| {
            parent
                .update(cx, |view, window, cx| view.toggle_a(window, cx))
                .unwrap();
            assert!(close_handle(parent.into(), cx));
        });
        app.run_until_parked();
        app.update(|cx| assert!(cx.windows().is_empty()));
    }
}

#[cfg(all(test, feature = "visual-capture"))]
pub(crate) mod layout_test_helpers {
    use gpui::{
        App, HeadlessAppContext, Pixels, PlatformInput, Point, Render, ScrollDelta, ScrollEvent,
        ScrollHandle, ScrollSource, TouchPhase, WindowHandle, point, px,
    };
    use lawn_toolkit::ui::theme::Theme;
    use std::sync::Arc;

    pub fn context() -> HeadlessAppContext {
        let mut app = HeadlessAppContext::with_platform(
            gpui_platform::current_text_system(),
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );
        app.update(|app: &mut App| {
            lawn_toolkit::ui::init(app);
            let mut theme = Theme::light();
            theme.font_family = "Noto Sans".into();
            Theme::set_current(theme, app);
        });
        app
    }

    pub fn scroll_to_bottom<V: Render + 'static>(
        app: &mut HeadlessAppContext,
        handle: WindowHandle<V>,
        scale: f32,
        position: Point<Pixels>,
        scroll: impl Fn(&V) -> ScrollHandle,
    ) {
        app.simulate_window_scale_factor_change(handle.into(), scale);
        app.run_until_parked();
        app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))
            .unwrap();
        let scroll = app.update(|app| handle.update(app, |v, _, _| scroll(v)).unwrap());
        let max = scroll.max_offset().y;
        assert!(
            max > px(0.),
            "test uses an actually overflowed content region"
        );
        app.update_window(handle.into(), |_, w, cx| {
            w.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position,
                    delta: ScrollDelta::Pixels(point(px(0.), -max - px(100.))),
                    modifiers: Default::default(),
                    touch_phase: TouchPhase::Moved,
                    source: ScrollSource::Pointer,
                }),
                cx,
            );
        })
        .unwrap();
        app.run_until_parked();
        app.update_window(handle.into(), |_, w, cx| w.draw(cx).clear(cx))
            .unwrap();
        assert!(
            (scroll.offset().y + scroll.max_offset().y).abs() <= px(1.),
            "actual scrolling did not reach bottom: {:?} {:?}",
            scroll.offset(),
            scroll.max_offset()
        );
        let pixels = app.capture_screenshot(handle.into()).unwrap();
        assert!(pixels.pixels().any(|pixel| pixel.0[3] != 0));
    }
}

// SPDX-License-Identifier: MIT
//! Reusable pointer-only, parent-anchored native popup lifecycle. No keyboard
//! focus or grab, no guessed compositor-global window coordinates.
use gpui::{
    AnyWindowHandle, App, Bounds, Context, Entity, Pixels, Render, Subscription, Window,
    WindowOptions, point,
    popup::{PopupAnchor, PopupConstraintAdjustment, PopupGravity},
    px, size,
};
use lawn_panel::calendar_model::{PopupAction, PopupGate};
use lawn_toolkit::ui::popup_host::native_popup_options;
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

/// Panel supplies source logical geometry; Toolkit is the sole native window
/// options constructor. Compositor position/serial/ack and the asynchronous
/// PointerPopup controller below stay on the actual GPUI-owned connection.
fn top_options(
    window: &Window,
    edge: Pixels,
    width: f32,
    height: f32,
    offset: Pixels,
    anchor: PopupAnchor,
    gravity: PopupGravity,
) -> WindowOptions {
    let viewport = window.viewport_size();
    let x = edge.max(px(0.)).min((viewport.width - px(1.)).max(px(0.)));
    native_popup_options(
        window.window_handle(),
        Bounds {
            origin: point(x, px(0.)),
            size: size(px(1.), viewport.height.max(px(1.))),
        },
        size(px(width), px(height)),
        anchor,
        gravity,
        // Keep original flip/slide behavior. Lawn's earlier positioner can
        // score a reversed flipped+resized range as visible and produce a
        // 1px popup. Measured workarea cap and scrolling own vertical fitting.
        PopupConstraintAdjustment::SLIDE_X | PopupConstraintAdjustment::FLIP_Y,
        point(px(0.), offset),
        false,
        false,
    )
}

pub fn anchored_options(
    window: &Window,
    right_edge: Pixels,
    width: f32,
    height: f32,
) -> WindowOptions {
    anchored_options_with_offset(
        window,
        right_edge,
        width,
        height,
        px(lawn_panel::bar::POPUP_GAP),
    )
}

/// Notification Center differs only in its workarea-relative offset. Do not
/// restyle or reparent the native role to emulate the original full-height card.
pub fn anchored_options_with_offset(
    window: &Window,
    right_edge: Pixels,
    width: f32,
    height: f32,
    offset: Pixels,
) -> WindowOptions {
    top_options(
        window,
        right_edge,
        width,
        height,
        offset,
        PopupAnchor::BottomRight,
        PopupGravity::BottomLeft,
    )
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
    top_options(
        window,
        x,
        width,
        height,
        margin,
        PopupAnchor::BottomLeft,
        PopupGravity::BottomRight,
    )
}

/// Both native application and SNI menus use the same source row overlap
/// and real parent popup window. Their service revision and lease ownership
/// remain in the respective views, not this geometry helper.
#[cfg(any(
    feature = "tray",
    all(feature = "native-protocols", feature = "desktop"),
    all(test, feature = "visual-capture"),
))]
pub fn submenu_options(
    window: &Window,
    row: Bounds<Pixels>,
    width: f32,
    height: f32,
) -> WindowOptions {
    use lawn_toolkit::ui::menu::{CONTENT_MARGIN, ROW_HEIGHT};
    let overlap = px(2.);
    native_popup_options(
        window.window_handle(),
        Bounds {
            origin: point(overlap, row.origin.y - px(CONTENT_MARGIN)),
            size: size(
                (window.viewport_size().width - overlap * 2.).max(px(1.)),
                px(ROW_HEIGHT),
            ),
        },
        size(px(width), px(height)),
        PopupAnchor::TopRight,
        PopupGravity::BottomRight,
        PopupConstraintAdjustment::FLIP_X
            | PopupConstraintAdjustment::SLIDE_X
            | PopupConstraintAdjustment::SLIDE_Y,
        point(px(0.), px(0.)),
        false,
        false,
    )
}
/// A second click on the *same* desired widget cancels a queued open as
/// well as an opening/open surface. Hover/remote prepare must use their
/// separate idempotent path; an old closed surface's recorded key is not live.
#[cfg(feature = "desktop")]
pub(crate) fn repeated_request<K: PartialEq>(
    requested: &K,
    active: Option<&K>,
    waiting: Option<&K>,
    surface_idle: bool,
) -> bool {
    waiting == Some(requested) || (!surface_idle && active == Some(requested))
}

// A prepared title (hover or a remote lazy-menu request) does not count as
// a pointer release. Preserve click intent through a compatible revision so
// only the second explicit click cancels an unconsumed queued title.
#[cfg(any(
    all(feature = "native-protocols", feature = "desktop"),
    all(test, feature = "visual-capture")
))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MenuIntent {
    pub(crate) key: (u32, i32),
    explicit_click: bool,
}
#[cfg(any(
    all(feature = "native-protocols", feature = "desktop"),
    all(test, feature = "visual-capture")
))]
impl MenuIntent {
    pub(crate) fn new(key: (u32, i32), explicit_click: bool) -> Self {
        Self {
            key,
            explicit_click,
        }
    }
    pub(crate) fn confirm(&mut self, key: (u32, i32), explicit_click: bool) -> bool {
        if self.key != key {
            return false;
        }
        self.explicit_click |= explicit_click;
        true
    }
    pub(crate) fn explicit_key(&self) -> Option<&(u32, i32)> {
        self.explicit_click.then_some(&self.key)
    }
    /// Visible titles toggle regardless of origin. An unconsumed async
    /// opening still waits for its first explicit release.
    pub(crate) fn toggle_key(&self, visible: bool) -> Option<&(u32, i32)> {
        if visible {
            Some(&self.key)
        } else {
            self.explicit_key()
        }
    }
    pub(crate) fn with_revision(self, revision: u32) -> Self {
        Self {
            key: (revision, self.key.1),
            ..self
        }
    }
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
        WindowHandle, WindowKind, div, rgb,
    };
    use std::{cell::Cell, sync::Arc};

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
        a_calls: Cell<usize>,
    }
    impl Parent {
        fn new(window: &Window, cx: &mut Context<Self>) -> Self {
            Self {
                a: PointerPopup::new(window, cx, "A"),
                b: PointerPopup::new(window, cx, "B"),
                a_calls: Cell::new(0),
            }
        }
        fn toggle_a(&self, window: &mut Window, cx: &mut Context<Self>) {
            self.a_calls.set(self.a_calls.get() + 1);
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
    fn repeated_widget_click_cancels_pending_but_not_unrelated_or_retired_key() {
        assert!(repeated_request(&2, Some(&1), Some(&2), false));
        assert!(repeated_request(&2, None, Some(&2), true));
        assert!(repeated_request(&2, Some(&2), None, false));
        assert!(!repeated_request(&2, Some(&2), None, true));
        assert!(!repeated_request(&2, Some(&1), Some(&3), false));
        assert!(!repeated_request(&(5, 9), None, Some(&(4, 9)), true));
    }

    #[test]
    fn prepared_title_first_click_confirms_and_revision_keeps_intent() {
        let key = (4, 9);
        let mut intent = MenuIntent::new(key, false);
        assert!(intent.confirm(key, false)); // repeated remote or hover preparation
        assert!(!repeated_request(&key, None, intent.explicit_key(), true));
        assert!(intent.confirm(key, true)); // first real pointer release
        assert!(repeated_request(&key, None, intent.explicit_key(), true));
        assert!(intent.confirm(key, false)); // repeated hover must not erase release
        assert!(!intent.confirm((4, 8), true));
        let current = intent.with_revision(5);
        assert!(!repeated_request(&key, None, current.explicit_key(), true));
        assert!(repeated_request(
            &(5, 9),
            None,
            current.explicit_key(),
            true
        ));
        let prepared = MenuIntent::new(key, false).with_revision(5);
        assert!(!repeated_request(
            &(5, 9),
            None,
            prepared.explicit_key(),
            true
        ));
        assert!(!repeated_request(
            &(5, 9),
            prepared.toggle_key(false),
            None,
            false
        ));
        assert!(repeated_request(
            &(5, 9),
            prepared.toggle_key(true),
            None,
            false
        ));
        let mut opening = prepared;
        assert!(opening.confirm((5, 9), true));
        assert!(repeated_request(
            &(5, 9),
            opening.toggle_key(false),
            None,
            false
        ));
    }

    struct PreparedTitle {
        popup: PointerPopup,
        pending: Option<MenuIntent>,
        active: Option<MenuIntent>,
        releases: usize,
        consume_on_down: bool,
    }
    impl PreparedTitle {
        const KEY: (u32, i32) = (4, 9);
        fn click(&mut self, cx: &mut Context<Self>) {
            self.releases += 1;
            if repeated_request(
                &Self::KEY,
                self.active
                    .as_ref()
                    .and_then(|intent| intent.toggle_key(self.popup.visible_handle().is_some())),
                self.pending.as_ref().and_then(MenuIntent::explicit_key),
                self.popup.is_idle(),
            ) {
                self.pending = None;
                self.active = None;
                self.popup.dismiss(cx);
            } else if let Some(intent) = self.pending.as_mut() {
                assert!(intent.confirm(Self::KEY, true));
            } else if let Some(intent) = self.active.as_mut() {
                assert!(!self.popup.is_idle());
                assert!(intent.confirm(Self::KEY, true));
            } else {
                self.pending = Some(MenuIntent::new(Self::KEY, true));
            }
            cx.notify();
        }
        fn consume(&mut self, window: &Window, cx: &mut Context<Self>) {
            if let Some(intent) = self.pending.take() {
                self.active = Some(intent);
                self.popup
                    .toggle(anchored_options(window, px(64.), 128., 80.), cx, |_, cx| {
                        cx.new(|_| Child)
                    });
            }
        }
    }
    impl Render for PreparedTitle {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("prepared-title")
                .size_full()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|view, _, window, cx| {
                        if view.consume_on_down {
                            view.consume_on_down = false;
                            view.consume(window, cx);
                            assert!(!view.popup.is_idle());
                            assert!(view.popup.visible_handle().is_none());
                        }
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|view, _, _, cx| view.click(cx)),
                )
                .child("Title")
        }
    }
    #[test]
    fn actual_prepared_title_click_confirms_then_cancels_only_second_release() {
        let mut app = HeadlessAppContext::with_platform(
            gpui_platform::current_text_system(),
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );
        let parent = app
            .open_window(size(px(240.), px(60.)), |window, cx| {
                cx.new(|cx| PreparedTitle {
                    popup: PointerPopup::new(window, cx, "prepared"),
                    pending: Some(MenuIntent::new(PreparedTitle::KEY, false)),
                    active: None,
                    releases: 0,
                    consume_on_down: false,
                })
            })
            .unwrap();
        settle(&mut app, parent);
        click(&mut app, parent, 40.);
        app.update(|cx| {
            parent
                .update(cx, |view, window, cx| {
                    assert_eq!(
                        view.pending.unwrap().explicit_key(),
                        Some(&PreparedTitle::KEY)
                    );
                    assert_eq!(view.releases, 1);
                    view.consume(window, cx);
                })
                .unwrap();
        });
        settle(&mut app, parent);
        app.update(|cx| {
            assert_eq!(cx.windows().len(), 2);
            parent
                .update(cx, |view, _, _| {
                    assert!(view.popup.visible_handle().is_some())
                })
                .unwrap();
        });
        click(&mut app, parent, 40.);
        app.update(|cx| {
            assert_eq!(cx.windows().len(), 1);
            parent
                .update(cx, |view, _, _| {
                    assert!(view.popup.is_idle());
                    // A separate hover/remote prepare before the next measured frame.
                    view.pending = Some(MenuIntent::new(PreparedTitle::KEY, false));
                })
                .unwrap();
        });
        click(&mut app, parent, 40.);
        app.update(|cx| {
            parent
                .update(cx, |view, _, _| {
                    assert!(
                        view.pending
                            .as_mut()
                            .unwrap()
                            .confirm(PreparedTitle::KEY, false)
                    );
                    assert_eq!(
                        view.pending.unwrap().explicit_key(),
                        Some(&PreparedTitle::KEY)
                    );
                })
                .unwrap();
        });
        click(&mut app, parent, 40.);
        app.update(|cx| {
            parent
                .update(cx, |view, window, cx| {
                    assert!(view.pending.is_none());
                    assert_eq!(view.releases, 4);
                    view.consume(window, cx);
                })
                .unwrap();
        });
        settle(&mut app, parent);
        app.update(|cx| {
            assert_eq!(cx.windows().len(), 1);
            parent
                .update(cx, |view, _, _| {
                    view.pending = Some(MenuIntent::new(PreparedTitle::KEY, false));
                    view.consume_on_down = true;
                })
                .unwrap();
        });
        // Begin an async role during mouse-down and deliver the first
        // explicit release before its task is parked/open accepted.
        let position = point(px(40.), px(20.));
        app.update_window(parent.into(), |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position,
                    button: MouseButton::Left,
                    modifiers: Default::default(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position,
                    button: MouseButton::Left,
                    modifiers: Default::default(),
                    click_count: 1,
                }),
                cx,
            );
        })
        .unwrap();
        settle(&mut app, parent);
        app.update(|cx| {
            assert_eq!(cx.windows().len(), 2);
            parent
                .update(cx, |view, _, _| {
                    assert_eq!(
                        view.active.unwrap().explicit_key(),
                        Some(&PreparedTitle::KEY)
                    );
                    assert_eq!(view.releases, 5);
                })
                .unwrap();
        });
        click(&mut app, parent, 40.);
        app.update(|cx| {
            assert_eq!(cx.windows().len(), 1);
            assert!(close_handle(parent.into(), cx));
        });
        app.run_until_parked();
        app.update(|cx| assert!(cx.windows().is_empty()));
    }

    #[test]
    fn actual_rapid_double_click_cancels_before_open_completion() {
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
        let position = point(px(40.), px(20.));
        // Deliver both actual GPUI pointer click sequences before parking the
        // executor. The asynchronous open can only be accepted or cancelled
        // through the same production gate.
        app.update_window(parent.into(), |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position,
                    modifiers: Default::default(),
                    pressed_button: None,
                }),
                cx,
            );
            for click_count in [1, 2] {
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        position,
                        button: MouseButton::Left,
                        modifiers: Default::default(),
                        click_count,
                        first_mouse: false,
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        position,
                        button: MouseButton::Left,
                        modifiers: Default::default(),
                        click_count,
                    }),
                    cx,
                );
            }
        })
        .unwrap();
        settle(&mut app, parent);
        assert_state(&mut app, parent, false, false);
        app.update(|cx| {
            assert_eq!(
                parent.update(cx, |view, _, _| view.a_calls.get()).unwrap(),
                2,
                "both real pointer releases must reach the widget"
            );
        });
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
                                let options = if depth == 0 {
                                    anchored_options(window, px(64.), 128., 80.)
                                } else {
                                    submenu_options(
                                        window,
                                        Bounds {
                                            origin: point(px(0.), px(0.)),
                                            size: size(px(80.), px(40.)),
                                        },
                                        128.,
                                        80.,
                                    )
                                };
                                view.popup.toggle(options, cx, move |window, cx| {
                                    cx.new(|cx| Nested::new(window, cx, depth + 1))
                                });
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
        let grandchild = app.update(|cx| {
            assert_eq!(cx.windows().len(), 3);
            child
                .update(cx, |view, _, _| view.popup.visible_handle().unwrap())
                .unwrap()
        });
        app.update(|cx| assert!(close_handle(grandchild, cx)));
        settle(&mut app, child);
        app.update(|cx| {
            assert_eq!(cx.windows().len(), 2);
            assert!(child.update(cx, |view, _, _| view.popup.is_idle()).unwrap());
            assert_eq!(
                parent
                    .update(cx, |view, _, _| view.popup.visible_handle())
                    .unwrap(),
                Some(AnyWindowHandle::from(child))
            );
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
    fn shared_factory_preserves_all_native_parent_geometry_and_flags_at_scales() {
        use gpui::{WindowBackgroundAppearance, WindowBounds};
        use lawn_toolkit::ui::menu::{CONTENT_MARGIN, ROW_HEIGHT};
        let mut app = HeadlessAppContext::with_platform(
            gpui_platform::current_text_system(),
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );
        let parent = app
            .open_window(size(px(1920.), px(32.)), |_, cx| cx.new(|_| Child))
            .unwrap();
        for scale in [1., 1.5, 2.] {
            app.simulate_window_scale_factor_change(parent.into(), scale);
            app.run_until_parked();
            app.update_window(parent.into(), |_, window, cx| {
                assert_eq!(window.scale_factor(), scale);
                let viewport = window.viewport_size();
                let gap = px(lawn_panel::bar::POPUP_GAP);
                let top_flags =
                    PopupConstraintAdjustment::SLIDE_X | PopupConstraintAdjustment::FLIP_Y;
                let right = (viewport.width - px(1.)).max(px(0.));
                let left = (viewport.width - px(168.) - gap).max(gap).min(right);
                let row = Bounds {
                    origin: point(px(11.), px(48.)),
                    size: size(px(120.), px(26.)),
                };
                let cases = [
                    (
                        anchored_options(window, px(9999.), 328., 360.),
                        Bounds {
                            origin: point(right, px(0.)),
                            size: size(px(1.), viewport.height.max(px(1.))),
                        },
                        size(px(328.), px(360.)),
                        PopupAnchor::BottomRight,
                        PopupGravity::BottomLeft,
                        top_flags,
                        point(px(0.), gap),
                    ),
                    (
                        anchored_left_options(window, px(9999.), 168., 36.),
                        Bounds {
                            origin: point(left, px(0.)),
                            size: size(px(1.), viewport.height.max(px(1.))),
                        },
                        size(px(168.), px(36.)),
                        PopupAnchor::BottomLeft,
                        PopupGravity::BottomRight,
                        top_flags,
                        point(px(0.), gap),
                    ),
                    (
                        anchored_options_with_offset(window, px(9999.), 404., 480., px(19.)),
                        Bounds {
                            origin: point(right, px(0.)),
                            size: size(px(1.), viewport.height.max(px(1.))),
                        },
                        size(px(404.), px(480.)),
                        PopupAnchor::BottomRight,
                        PopupGravity::BottomLeft,
                        top_flags,
                        point(px(0.), px(19.)),
                    ),
                    (
                        submenu_options(window, row, 210., 108.),
                        Bounds {
                            origin: point(px(2.), row.origin.y - px(CONTENT_MARGIN)),
                            size: size((viewport.width - px(4.)).max(px(1.)), px(ROW_HEIGHT)),
                        },
                        size(px(210.), px(108.)),
                        PopupAnchor::TopRight,
                        PopupGravity::BottomRight,
                        PopupConstraintAdjustment::FLIP_X
                            | PopupConstraintAdjustment::SLIDE_X
                            | PopupConstraintAdjustment::SLIDE_Y,
                        point(px(0.), px(0.)),
                    ),
                ];
                for (options, rect, dimensions, anchor, gravity, flags, offset) in cases {
                    assert_eq!(
                        options.window_bounds,
                        Some(WindowBounds::Windowed(Bounds {
                            origin: point(px(0.), px(0.)),
                            size: dimensions
                        }))
                    );
                    assert_eq!(
                        options.window_background,
                        WindowBackgroundAppearance::Transparent
                    );
                    assert!(options.titlebar.is_none());
                    assert!(!options.focus && !options.is_resizable && !options.is_minimizable);
                    let WindowKind::AnchoredPopup(popup) = options.kind else {
                        panic!("not a native popup")
                    };
                    assert_eq!(popup.parent, window.window_handle());
                    assert_eq!(popup.anchor_rect, rect);
                    assert_eq!(popup.anchor, anchor);
                    assert_eq!(popup.gravity, gravity);
                    assert_eq!(popup.constraint_adjustment, flags);
                    assert_eq!(popup.offset, offset);
                    assert!(!popup.grab);
                }
                // Logical 1920x1080 fixture's visible workarea is read rather
                // than guessed global coordinates. Never emit ResizeY.
                assert!(fit_popup_height(window, cx, 2000.) > 0.);
            })
            .unwrap();
        }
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

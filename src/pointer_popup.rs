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
        close_handle(handle, cx);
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
                    let _ = owner.update(cx, |_, cx| cx.notify());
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

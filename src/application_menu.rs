// SPDX-FileCopyrightText: 2026 Reion Wong <reionwong@gmail.com>
// SPDX-License-Identifier: BSD-3-Clause
//! Native Panel consumer of the compositor's revisioned application menu.
//! Geometry and row semantics follow Cutefish b9331fe menu_popup.cpp and
//! Lawn Toolkit's port of ui/menu.cpp. The generic Toolkit Menu renders into
//! its own beyond-window host and exposes Fn() actions, not a native popup
//! Window/press token. Reuse its labels, theme, icons and metrics here, while
//! the actual layer-anchored popup remains the source of the input serial.
use crate::pointer_popup::{PointerPopup, anchored_left_options};
use gpui::{
    AnyElement, AnyWindowHandle, App, Bounds, Context, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, Render, Role, StatefulInteractiveElement, Styled,
    Subscription, Window, WindowKind, canvas, div, point,
    popup::{PopupAnchor, PopupConstraintAdjustment, PopupGravity},
    px, size,
};
use lawn_panel::{
    Palette,
    compositor_protocols::{MenuItem, MenuSnapshot, PanelActions},
};
use lawn_toolkit::ui::{
    color_id::ColorId,
    color_provider::ColorProvider,
    geometry::Color,
    icon::{Icon, theme_icon, theme_icon_path},
    label::Label,
    menu::{CONTENT_MARGIN, ROW_HEIGHT, SEPARATOR_HEIGHT},
    theme::Theme,
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};

const MIN_ROW: f32 = 158.;
const ROW_PAD: f32 = 8.;
const LABEL_PAD: f32 = 4.;
const CHECK_COLUMN: f32 = 19.;
const ICON_SIZE: f32 = 22.;
const ARROW_SIZE: f32 = 20.;
const ITEM_SPACING: f32 = 10.;
const SHORTCUT_SPACING: f32 = 26.;
const SUBMENU_OVERLAP: f32 = 2.;
const SCREEN_MARGIN: f32 = 6.;

/// Source mnemonic rules: '_' is a marker; '__' is one literal underscore.
pub fn plain_label(label: &str) -> String {
    let mut result = String::with_capacity(label.len());
    let mut chars = label.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '_' {
            result.push(ch);
        } else if chars.peek() == Some(&'_') {
            chars.next();
            result.push('_');
        }
    }
    result
}

/// Never run an app-supplied icon path through a trusted shell process. The
/// wire field is a freedesktop theme icon NAME, not a path or URI.
fn safe_icon(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}
fn has_icon(row: &MenuItem, window: &Window, cx: &App) -> bool {
    safe_icon(&row.icon_name)
        && theme_icon_path(
            &Theme::current(cx).icon_theme,
            &row.icon_name,
            ICON_SIZE as i32,
            f64::from(window.scale_factor()),
        )
        .is_some()
}
fn checked(row: &MenuItem) -> bool {
    row.toggle != 0 && row.toggle_state == 1
}

fn rows(snapshot: &MenuSnapshot, root: i32) -> Vec<&MenuItem> {
    let mut result: Vec<&MenuItem> = Vec::new();
    for row in snapshot.children(root) {
        if row.separator() && result.last().is_none_or(|previous| previous.separator()) {
            continue;
        }
        result.push(row);
    }
    if result.last().is_some_and(|row| row.separator()) {
        result.pop();
    }
    result
}

fn valid_root(snapshot: &MenuSnapshot, root: i32) -> bool {
    if !snapshot.has_menu || snapshot.limited {
        return false;
    }
    let Some(item) = snapshot.item(root) else {
        return false;
    };
    let mut current = item;
    for _ in 0..32 {
        if !current.enabled() || !current.visible() || current.separator() || !current.submenu() {
            return false;
        }
        if current.parent == 0 {
            return true;
        }
        let Some(parent) = snapshot.item(current.parent) else {
            return false;
        };
        current = parent;
    }
    false
}
fn direct_row(snapshot: &MenuSnapshot, root: i32, id: i32) -> Option<&MenuItem> {
    if !valid_root(snapshot, root) {
        return None;
    }
    snapshot
        .item(id)
        .filter(|row| row.parent == root && row.enabled() && row.visible() && !row.separator())
}
/// A rendered row belongs to the snapshot used to build its hit tree.
/// A same-id replacement in a newer revision is not the action the user
/// saw, even if the open top-level menu itself remains compatible.
fn displayed_row(
    snapshot: &MenuSnapshot,
    root: i32,
    id: i32,
    displayed_revision: u32,
) -> Option<&MenuItem> {
    if snapshot.revision != displayed_revision {
        return None;
    }
    direct_row(snapshot, root, id)
}
fn in_branch(snapshot: &MenuSnapshot, top: i32, id: i32) -> bool {
    let mut current = id;
    for _ in 0..32 {
        if current == top {
            return true;
        }
        let Some(row) = snapshot.item(current) else {
            return false;
        };
        if row.parent == 0 {
            return false;
        }
        current = row.parent;
    }
    false
}

/// v1 has no distinct focused-window/model identity token. Do not transfer an
/// open menu across title/top-level identity changes, identical-content new
/// revisions (potential focus switch), or updates to another branch. Only a
/// changed subtree of the still-visible enabled top-level root is retained.
/// For activation the compositor independently checks exact current revision,
/// focused model, live item, and actual post-snapshot native press.
pub(crate) fn compatible_revision(old: &MenuSnapshot, new: &MenuSnapshot, root: i32) -> bool {
    if !valid_root(new, root)
        || new.item(root).is_none_or(|r| r.parent != 0)
        || old.title != new.title
        || new.revision < old.revision
    {
        return false;
    }
    if new.revision == old.revision {
        return old == new;
    }
    if old.items == new.items {
        return false;
    }
    let old_root = old.item(root);
    let new_root = new.item(root);
    // children_loaded may change after about-to-show; identity, position,
    // role, label and all other flags must still match.
    let same_root = old_root.zip(new_root).is_some_and(|(a, b)| {
        a.id == b.id
            && a.parent == b.parent
            && a.position == b.position
            && a.label == b.label
            && a.role == b.role
            && a.flags & !16 == b.flags & !16
            && a.icon_name == b.icon_name
            && a.shortcut == b.shortcut
            && a.toggle == b.toggle
            && a.toggle_state == b.toggle_state
    });
    if !same_root {
        return false;
    }
    let outside = |snapshot: &MenuSnapshot| {
        snapshot
            .items
            .iter()
            .filter(|item| !in_branch(snapshot, root, item.id))
            .map(|item| (item.id, item.clone()))
            .collect::<BTreeMap<_, _>>()
    };
    outside(old) == outside(new)
}

fn label(text: &str) -> Label {
    let mut label = Label::new(text);
    label.set_vertically_centered(true);
    label
}
fn colored_label(text: &str, color: Color) -> Label {
    let mut label = label(text);
    label.set_color(Some(color.into()));
    label
}
fn glyph(name: &str, size: f32, color: Color, cx: &App) -> AnyElement {
    let mut icon = Icon::new(name, f64::from(size));
    icon.set_color(Some(color.into()));
    icon.element(cx)
}

/// Exact native-shaped source menu geometry, clamped to the popup output.
/// Lazy children get one disabled loading row, never an invented action.
pub fn popup_size(snapshot: &MenuSnapshot, root: i32, window: &Window, cx: &App) -> (f32, f32) {
    let rows = rows(snapshot, root);
    let check = rows.iter().any(|r| checked(r));
    let mut width = MIN_ROW;
    let mut height = 0.;
    for row in rows {
        if row.separator() {
            height += SEPARATOR_HEIGHT;
            continue;
        }
        height += ROW_HEIGHT;
        let mut item_width = if check { CHECK_COLUMN } else { LABEL_PAD };
        if has_icon(row, window, cx) {
            item_width += ICON_SIZE + ITEM_SPACING;
        }
        item_width += label(&plain_label(&row.label)).size_hint(window, cx).width as f32;
        if !row.shortcut.is_empty() {
            item_width +=
                SHORTCUT_SPACING + label(&row.shortcut).size_hint(window, cx).width as f32;
        }
        if row.submenu() {
            item_width += ARROW_SIZE + ITEM_SPACING;
        }
        width = width.max(item_width.ceil() + 2. * ROW_PAD);
    }
    if snapshot.item(root).is_some_and(|r| !r.children_loaded()) {
        height = height.max(ROW_HEIGHT);
    }
    let mut width = width + 2. * CONTENT_MARGIN;
    let mut height = height + 2. * CONTENT_MARGIN;
    if let Some(display) = window.display(cx) {
        let bounds = display.bounds();
        width = width.min((f32::from(bounds.size.width) - 2. * SCREEN_MARGIN).max(1.));
        height = crate::pointer_popup::fit_popup_height(window, cx, height);
    }
    (width.ceil(), height.ceil())
}

struct MenuChain {
    snapshot: MenuSnapshot,
    top: i32,
    window: AnyWindowHandle,
    valid: bool,
}
type Chain = Rc<RefCell<MenuChain>>;

pub struct ApplicationMenuView {
    actions: PanelActions,
    chain: Chain,
    root: i32,
    palette: Palette,
    lease: Rc<Cell<bool>>,
    child: PointerPopup,
    desired_child: Option<i32>,
    opened_child: Option<(i32, Rc<Cell<bool>>)>,
    hovered: Option<i32>,
    row_bounds: Rc<RefCell<BTreeMap<i32, Bounds<Pixels>>>>,
    _release: Subscription,
}

impl ApplicationMenuView {
    /// Top-level open request is made by the Panel before constructing its
    /// PointerPopup. Children are opened by this view with the same actions.
    pub fn new(
        actions: PanelActions,
        snapshot: MenuSnapshot,
        root: i32,
        palette: Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let valid =
            valid_root(&snapshot, root) && snapshot.item(root).is_some_and(|r| r.parent == 0);
        let chain = Rc::new(RefCell::new(MenuChain {
            snapshot,
            top: root,
            window: window.window_handle(),
            valid,
        }));
        Self::from_chain(
            actions,
            chain,
            root,
            palette,
            Rc::new(Cell::new(true)),
            window,
            cx,
        )
    }

    fn from_chain(
        actions: PanelActions,
        chain: Chain,
        root: i32,
        palette: Palette,
        lease: Rc<Cell<bool>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let release = cx.on_release(|view, _| {
            if view.lease.replace(false) {
                let chain = view.chain.borrow();
                if chain.valid {
                    view.actions.close(chain.snapshot.revision, view.root);
                }
            }
        });
        Self {
            actions,
            chain,
            root,
            palette,
            lease,
            child: PointerPopup::new(window, cx, "application submenu"),
            desired_child: None,
            opened_child: None,
            hovered: None,
            row_bounds: Rc::new(RefCell::new(BTreeMap::new())),
            _release: release,
        }
    }

    /// Parent calls after each complete wire snapshot. Invalid focus/secure
    /// state closes the whole chain, including pending native children.
    pub fn update_snapshot(
        &mut self,
        snapshot: Option<MenuSnapshot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let valid = {
            let mut chain = self.chain.borrow_mut();
            if let Some(next) = snapshot
                .filter(|next| chain.valid && compatible_revision(&chain.snapshot, next, chain.top))
            {
                chain.snapshot = next;
                true
            } else {
                chain.valid = false;
                false
            }
        };
        if !valid {
            self.close_child(cx);
            window.remove_window();
            return false;
        }
        self.refresh_from_chain(window, cx)
    }

    fn refresh_from_chain(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let snapshot = self.chain.borrow().snapshot.clone();
        if !self.lease.get() || !valid_root(&snapshot, self.root) {
            self.close_child(cx);
            window.remove_window();
            return false;
        }
        if self
            .desired_child
            .is_some_and(|id| direct_row(&snapshot, self.root, id).is_none_or(|r| !r.submenu()))
        {
            self.desired_child = None;
            self.close_child(cx);
        }
        if let Some(handle) = self
            .child
            .visible_handle()
            .and_then(|h| h.downcast::<Self>())
        {
            let _ = handle.update(cx, |child, window, cx| {
                child.refresh_from_chain(window, cx);
            });
        }
        let (width, height) = popup_size(&snapshot, self.root, window, cx);
        if window.viewport_size() != size(px(width), px(height)) {
            window.resize(size(px(width), px(height)));
        }
        cx.notify();
        true
    }

    pub fn set_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        if self.palette != palette {
            self.palette = palette;
            if let Some(handle) = self
                .child
                .visible_handle()
                .and_then(|h| h.downcast::<Self>())
            {
                let _ = handle.update(cx, |child, _, cx| child.set_palette(palette, cx));
            }
            cx.notify();
        }
    }

    fn close_child(&mut self, cx: &mut Context<Self>) {
        if let Some((id, lease)) = self.opened_child.take()
            && lease.replace(false)
        {
            let chain = self.chain.borrow();
            if chain.valid {
                self.actions.close(chain.snapshot.revision, id);
            }
        }
        self.child.dismiss(cx);
    }

    fn clear_hover(&mut self, cx: &mut Context<Self>) {
        if self.hovered.take().is_some() || self.desired_child.is_some() {
            self.desired_child = None;
            self.close_child(cx);
            cx.notify();
        }
    }
    fn hover_row(
        &mut self,
        id: i32,
        displayed_revision: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.lease.get()
            || !self.chain.borrow().valid
            || self.chain.borrow().snapshot.revision != displayed_revision
        {
            return;
        }
        let desired = {
            let chain = self.chain.borrow();
            displayed_row(&chain.snapshot, self.root, id, displayed_revision)
                .filter(|r| r.submenu())
                .map(|r| r.id)
        };
        if self.hovered != Some(id) || self.desired_child != desired {
            self.hovered = Some(id);
            if self.desired_child != desired {
                self.close_child(cx);
                self.desired_child = desired;
            }
            cx.notify();
        }
        self.open_desired_child(window, cx);
    }

    fn open_desired_child(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // PointerPopup owns the one-at-a-time asynchronous native lifecycle:
        // wait for a cancelled or closing old child before making another.
        if !self.child.is_idle() {
            return;
        }
        // If a previously opened surface closed itself, balance it and clear.
        if let Some((id, lease)) = self.opened_child.take()
            && lease.replace(false)
        {
            let chain = self.chain.borrow();
            if chain.valid {
                self.actions.close(chain.snapshot.revision, id);
            }
        }
        let Some(id) = self.desired_child else {
            return;
        };
        let Some(row) = self.row_bounds.borrow().get(&id).copied() else {
            return;
        };
        let (width, height, revision) = {
            let chain = self.chain.borrow();
            if !chain.valid
                || direct_row(&chain.snapshot, self.root, id).is_none_or(|r| !r.submenu())
            {
                return;
            }
            let (w, h) = popup_size(&chain.snapshot, id, window, cx);
            (w, h, chain.snapshot.revision)
        };
        if !self.actions.open(revision, id) {
            self.desired_child = None;
            return;
        }
        let overlap = px(SUBMENU_OVERLAP);
        let mut options = anchored_left_options(window, px(0.), width, height);
        if let WindowKind::AnchoredPopup(popup) = &mut options.kind {
            popup.anchor_rect = Bounds {
                origin: point(overlap, row.origin.y - px(CONTENT_MARGIN)),
                size: size(
                    (window.viewport_size().width - overlap * 2.).max(px(1.)),
                    px(ROW_HEIGHT),
                ),
            };
            popup.anchor = PopupAnchor::TopRight;
            popup.gravity = PopupGravity::BottomRight;
            popup.offset = point(px(0.), px(0.));
            popup.constraint_adjustment = PopupConstraintAdjustment::FLIP_X
                | PopupConstraintAdjustment::SLIDE_X
                | PopupConstraintAdjustment::SLIDE_Y
                | PopupConstraintAdjustment::RESIZE_Y;
        }
        let lease = Rc::new(Cell::new(true));
        self.opened_child = Some((id, lease.clone()));
        let actions = self.actions.clone();
        let chain = self.chain.clone();
        let palette = self.palette;
        self.child.toggle(options, cx, move |window, cx| {
            use gpui::AppContext;
            cx.new(|cx| Self::from_chain(actions, chain, id, palette, lease, window, cx))
        });
    }

    fn choose(
        &mut self,
        id: i32,
        displayed_revision: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (revision, submenu, top_window) = {
            let chain = self.chain.borrow();
            if !self.lease.get() || !chain.valid {
                return;
            }
            let Some(row) = displayed_row(&chain.snapshot, self.root, id, displayed_revision)
            else {
                return;
            };
            (displayed_revision, row.submenu(), chain.window)
        };
        if submenu {
            self.hover_row(id, displayed_revision, window, cx);
            return;
        }
        // Only the actual left-button release over a current leaf reaches here.
        // No keyboard shortcut, accessibility synthesized click or guessed serial.
        if self.actions.activate(revision, id, window) {
            self.actions.close(revision, self.chain.borrow().top);
            self.chain.borrow_mut().valid = false;
            window.remove_window();
            if top_window.window_id() != window.window_handle().window_id() {
                let _ = top_window.update(cx, |_, window, _| window.remove_window());
            }
        }
    }

    fn row(
        &self,
        row: &MenuItem,
        check: bool,
        displayed_revision: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
        colors: &ColorProvider,
    ) -> AnyElement {
        let theme = colors.theme();
        let active =
            row.enabled() && (self.hovered == Some(row.id) || self.desired_child == Some(row.id));
        let ink = colors.get(if !row.enabled() {
            ColorId::MenuDisabledText
        } else if active {
            ColorId::HighlightedText
        } else {
            ColorId::Text
        });
        let mut lead = div()
            .w(px(if check { CHECK_COLUMN } else { LABEL_PAD }))
            .flex_none()
            .flex()
            .items_center();
        if checked(row) {
            lead = lead.child(glyph("check", 12., ink, cx));
        }
        let text = plain_label(&row.label);
        let semantic = if row.toggle != 0 && row.toggle_state != 0 && row.toggle_state != 1 {
            format!("{text}, mixed")
        } else {
            text.clone()
        };
        let id = row.id;
        let bounds = self.row_bounds.clone();
        let mut item = div()
            .relative()
            .id(("native-app-menu", id as u64))
            .role(Role::MenuItem)
            .aria_disabled(!row.enabled())
            .aria_label(semantic)
            .w_full()
            .h(px(ROW_HEIGHT))
            .flex_none()
            .px(px(ROW_PAD))
            .flex()
            .items_center()
            .rounded(px((theme.window_radius as f32 - CONTENT_MARGIN).max(0.)));
        if active {
            item = item.bg(gpui::Rgba::from(colors.get(ColorId::MenuHighlight)));
        }
        item = item.child(lead);
        if has_icon(row, window, cx) {
            item = item.child(div().mr(px(ITEM_SPACING)).child(theme_icon(
                &row.icon_name,
                f64::from(ICON_SIZE),
                window,
                cx,
            )));
        }
        item = item.child(
            colored_label(&text, ink)
                .element(window, cx)
                .flex_1()
                .h_full()
                .overflow_hidden(),
        );
        if !row.shortcut.is_empty() {
            let shortcut = if active || !row.enabled() {
                ink
            } else {
                colors.get(ColorId::MenuShortcutText)
            };
            item = item.child(
                div()
                    .ml(px(SHORTCUT_SPACING))
                    .flex_none()
                    .child(colored_label(&row.shortcut, shortcut).element(window, cx)),
            );
        }
        if row.submenu() {
            let arrow = colors.get(if active {
                ColorId::HighlightedText
            } else if row.enabled() {
                ColorId::MenuArrow
            } else {
                ColorId::MenuArrowDisabled
            });
            item = item.child(div().ml(px(ITEM_SPACING)).flex_none().child(glyph(
                "angle-right",
                ARROW_SIZE,
                arrow,
                cx,
            )));
        }
        item.child(
            canvas(
                move |b, _, _| {
                    bounds.borrow_mut().insert(id, b);
                },
                |_, (), _, _| {},
            )
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .size_full(),
        )
        .on_mouse_move(cx.listener(move |view, _, window, cx| {
            view.hover_row(id, displayed_revision, window, cx)
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |view, _, window, cx| {
                view.choose(id, displayed_revision, window, cx);
                cx.stop_propagation();
            }),
        )
        .into_any_element()
    }
}

impl Render for ApplicationMenuView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snapshot = self.chain.borrow().snapshot.clone();
        if !self.chain.borrow().valid || !self.lease.get() {
            return div().size_full().into_any_element();
        }
        // Native asynchronous failure/close notifies this parent; schedule the
        // desired next child after render rather than opening a window in layout.
        if self.child.is_idle() && self.desired_child.is_some() {
            if self.opened_child.is_some() {
                self.desired_child = None;
                self.close_child(cx);
            } else {
                cx.defer_in(window, |view, window, cx| {
                    view.open_desired_child(window, cx)
                });
            }
        }
        self.row_bounds.borrow_mut().clear();
        let colors =
            ColorProvider::for_mode(Theme::current(cx), self.palette == Palette::Dark, &[]);
        let theme = colors.theme();
        let filtered = rows(&snapshot, self.root);
        let check = filtered.iter().any(|r| checked(r));
        let mut list = div().w_full().flex().flex_col();
        for row in filtered {
            if row.separator() {
                let hair = 1. / window.scale_factor().max(1.);
                list = list.child(
                    div()
                        .id(("menu-separator", row.id as u64))
                        .on_mouse_move(cx.listener(|view, _, _, cx| view.clear_hover(cx)))
                        .h(px(SEPARATOR_HEIGHT))
                        .flex_none()
                        .px(px(theme.large_spacing as f32))
                        .flex()
                        .flex_col()
                        .justify_center()
                        .child(
                            div()
                                .h(px(hair))
                                .bg(gpui::Rgba::from(colors.get(ColorId::MenuSeparator))),
                        ),
                );
            } else {
                list = list.child(self.row(row, check, snapshot.revision, window, cx, &colors));
            }
        }
        if snapshot
            .item(self.root)
            .is_some_and(|r| !r.children_loaded())
        {
            list = list.child(
                div()
                    .h(px(ROW_HEIGHT))
                    .px(px(ROW_PAD))
                    .flex()
                    .items_center()
                    .child(
                        colored_label("Loading…", colors.get(ColorId::MenuDisabledText))
                            .element(window, cx),
                    ),
            );
        }
        div()
            .id("application-menu-surface")
            .on_hover(cx.listener(|view, hovered, _, cx| {
                if !*hovered && view.opened_child.is_none() {
                    view.clear_hover(cx);
                }
            }))
            .role(Role::Menu)
            .size_full()
            .rounded(px(theme.window_radius as f32))
            .bg(gpui::Rgba::from(theme.second_background))
            .p(px(CONTENT_MARGIN))
            .overflow_hidden()
            .child(
                div()
                    .id("application-menu-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .child(list),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(id: i32, parent: i32, position: u32, label: &str, flags: u32) -> MenuItem {
        MenuItem {
            id,
            parent,
            position,
            label: label.into(),
            icon_name: String::new(),
            shortcut: String::new(),
            flags,
            role: 0,
            toggle: 0,
            toggle_state: 0,
        }
    }
    fn snapshot() -> MenuSnapshot {
        MenuSnapshot {
            revision: 1,
            title: "Calculator".into(),
            has_menu: true,
            limited: false,
            items: vec![
                row(1, 0, 0, "_File", 11),
                row(2, 0, 1, "Edit", 27),
                row(3, 1, 0, "", 6),
                row(4, 1, 1, "One", 3),
                row(5, 1, 2, "", 6),
                row(6, 1, 3, "", 6),
                row(7, 1, 4, "Hidden", 1),
                row(8, 1, 5, "Two", 2),
                row(9, 1, 6, "", 6),
            ],
        }
    }
    #[test]
    fn source_mnemonic_separator_and_native_theme_name() {
        assert_eq!(plain_label("_File__name_"), "File_name");
        assert_eq!(plain_label("_Файл"), "Файл");
        let source = snapshot();
        assert_eq!(
            rows(&source, 1).iter().map(|r| r.id).collect::<Vec<_>>(),
            vec![4, 5, 8]
        );
        assert!(direct_row(&source, 1, 8).is_none());
        for invalid in [
            "/etc/passwd",
            "../icon",
            "file://secret",
            "..",
            "foo/bar",
            "foo\\bar",
        ] {
            assert!(!safe_icon(invalid));
        }
        assert!(safe_icon("document-open-symbolic"));
    }
    #[test]
    fn displayed_leaf_revision_does_not_inherit_replaced_same_id_action() {
        let old = snapshot();
        assert_eq!(
            displayed_row(&old, 1, 4, old.revision).unwrap().label,
            "One"
        );
        let mut current = old.clone();
        current.revision = old.revision + 1;
        current
            .items
            .iter_mut()
            .find(|item| item.id == 4)
            .unwrap()
            .label = "Completely different action".into();
        // An open menu can retain its compatible root, but a click on the
        // old hit tree must not invoke the replacement item under its new revision.
        assert!(compatible_revision(&old, &current, 1));
        assert!(displayed_row(&current, 1, 4, old.revision).is_none());
        assert_eq!(
            displayed_row(&current, 1, 4, current.revision)
                .unwrap()
                .label,
            "Completely different action"
        );
        assert!(displayed_row(&current, 1, 8, current.revision).is_none());
    }
    #[test]
    fn revision_refuses_focus_changed_or_unrelated_menu_but_accepts_own_lazy_rows() {
        let source = snapshot();
        let mut next = source.clone();
        next.revision = 2;
        assert!(!compatible_revision(&source, &next, 1)); // identical new revision is not continuity
        next.items[0].flags |= 16;
        next.items.push(row(10, 1, 7, "Recent file", 3));
        assert!(compatible_revision(&source, &next, 1));
        next.title = "Other".into();
        assert!(!compatible_revision(&source, &next, 1));
        next.title = source.title.clone();
        next.items[1].label = "Different".into();
        assert!(!compatible_revision(&source, &next, 1));
        next.items[1].label = source.items[1].label.clone();
        next.items[0].flags &= !1;
        assert!(!compatible_revision(&source, &next, 1));
    }
}

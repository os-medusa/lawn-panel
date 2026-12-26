// SPDX-FileCopyrightText: 2026 Reion Wong <reionwong@gmail.com>
// SPDX-License-Identifier: BSD-3-Clause
//! Native SNI DBusMenu presentation using Toolkit source metrics and theme.
//! The existing worker owns D-Bus identity and actions; this view never guesses
//! an icon, submenu, toggle type, action or service owner.
use crate::{
    control::LiveState,
    pointer_popup::{PointerPopup, anchored_left_options},
};
use gpui::{
    AnyElement, AnyWindowHandle, App, Bounds, Context, Entity, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, Render, Role, StatefulInteractiveElement, Styled,
    Subscription, Window, WindowKind, canvas, div, point,
    popup::{PopupAnchor, PopupConstraintAdjustment, PopupGravity},
    px, size,
};
use lawn_panel::{
    Palette,
    tray::{self, Menu, MenuEntry},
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
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

const MIN_ROW: f32 = 158.;
const ROW_PAD: f32 = 8.;
const LABEL_PAD: f32 = 4.;
const CHECK_COLUMN: f32 = 19.;
const ARROW_SIZE: f32 = 20.;
const ICON_SIZE: f32 = 22.;
const ITEM_SPACING: f32 = 10.;
const SUBMENU_OVERLAP: f32 = 2.;
const SCREEN_MARGIN: f32 = 6.;

fn plain_label(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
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
fn label(text: &str) -> Label {
    let mut l = Label::new(text);
    l.set_vertically_centered(true);
    l
}
fn colored_label(text: &str, color: Color) -> Label {
    let mut l = label(text);
    l.set_color(Some(color.into()));
    l
}
fn glyph(name: &str, side: f32, color: Color, cx: &App) -> AnyElement {
    let mut icon = Icon::new(name, f64::from(side));
    icon.set_color(Some(color.into()));
    icon.element(cx)
}
/// Only a genuine, safe theme icon name, never an app-provided filesystem path.
fn safe_icon(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}
fn has_icon(row: &MenuEntry, window: &Window, cx: &App) -> bool {
    safe_icon(&row.icon_name)
        && theme_icon_path(
            &Theme::current(cx).icon_theme,
            &row.icon_name,
            ICON_SIZE as i32,
            f64::from(window.scale_factor()),
        )
        .is_some()
}
fn submenu(row: &MenuEntry) -> bool {
    row.has_submenu || !row.children.is_empty()
}
fn toggle(row: &MenuEntry) -> bool {
    matches!(row.toggle_type.as_str(), "checkmark" | "radio")
}
/// Traverse only actual visible enabled ancestor rows. A hostile or stale
/// submenu cannot be reached by a flat descendant ID.
fn branch<'a>(menu: &'a Menu, path: &[i32]) -> Option<&'a [MenuEntry]> {
    let mut rows = menu.entries.as_slice();
    for id in path {
        let row = rows
            .iter()
            .find(|r| r.id == *id && r.visible && r.enabled && !r.separator && submenu(r))?;
        rows = &row.children;
    }
    Some(rows)
}
/// Only the requested submenu's child list may change after AboutToShow.
fn changed_only_in_branch(old: &Menu, next: &Menu, path: &[i32]) -> bool {
    if old.item != next.item
        || old.path != next.path
        || next.generation <= old.generation
        || path.is_empty()
    {
        return false;
    }
    fn same_except(old: &[MenuEntry], next: &[MenuEntry], path: &[i32]) -> bool {
        let Some((&id, tail)) = path.split_first() else {
            return false;
        };
        if old.len() != next.len() {
            return false;
        }
        let mut found = false;
        for (a, b) in old.iter().zip(next) {
            if a.id != id {
                if a != b {
                    return false;
                }
                continue;
            }
            if !a.visible || !a.enabled || a.separator || !submenu(a) || a.id != b.id {
                return false;
            }
            let mut a_header = a.clone();
            a_header.children.clear();
            let mut b_header = b.clone();
            b_header.children.clear();
            if a_header != b_header {
                return false;
            }
            if !tail.is_empty() && !same_except(&a.children, &b.children, tail) {
                return false;
            }
            found = true;
        }
        found
    }
    same_except(&old.entries, &next.entries, path)
}
fn rows(entries: &[MenuEntry]) -> Vec<&MenuEntry> {
    let mut result: Vec<&MenuEntry> = vec![];
    for row in entries.iter().filter(|r| r.visible) {
        if row.separator && result.last().is_none_or(|previous| previous.separator) {
            continue;
        }
        result.push(row);
    }
    if result.last().is_some_and(|r| r.separator) {
        result.pop();
    }
    result
}
fn direct_row<'a>(menu: &'a Menu, path: &[i32], id: i32) -> Option<&'a MenuEntry> {
    branch(menu, path)?
        .iter()
        .find(|r| r.id == id && r.visible && r.enabled && !r.separator)
}
fn menu_size(entries: Option<&[MenuEntry]>, window: &Window, cx: &App) -> (f32, f32) {
    let filtered = rows(entries.unwrap_or_default());
    let check = filtered.iter().any(|r| toggle(r));
    let mut width = MIN_ROW;
    let mut height = 0.;
    for row in filtered {
        if row.separator {
            height += SEPARATOR_HEIGHT;
            continue;
        }
        height += ROW_HEIGHT;
        let mut item_width = if check { CHECK_COLUMN } else { LABEL_PAD };
        if has_icon(row, window, cx) {
            item_width += ICON_SIZE + ITEM_SPACING;
        }
        item_width += label(&plain_label(&row.label)).size_hint(window, cx).width as f32;
        if submenu(row) {
            item_width += ARROW_SIZE + ITEM_SPACING;
        }
        width = width.max(item_width.ceil() + 2. * ROW_PAD);
    }
    if height == 0. {
        height = ROW_HEIGHT;
    }
    width += 2. * CONTENT_MARGIN;
    height += 2. * CONTENT_MARGIN;
    if let Some(display) = window.display(cx) {
        let bounds = display.bounds();
        width = width.min((f32::from(bounds.size.width) - 2. * SCREEN_MARGIN).max(1.));
        height = crate::pointer_popup::fit_popup_height(window, cx, height);
    }
    (width.ceil(), height.ceil())
}
/// Initial size can be computed from a completed Menu or one loading row.
/// The root automatically resizes to a newly received actual tree.
pub fn popup_size(menu: Option<&Menu>, window: &Window, cx: &App) -> (f32, f32) {
    menu_size(menu.map(|m| m.entries.as_slice()), window, cx)
}

struct Chain {
    item: tray::ItemId,
    menu_path: String,
    snapshot: Option<Menu>,
    pending: Option<(Vec<i32>, u64)>,
    root: AnyWindowHandle,
    valid: bool,
}
type Shared = Rc<RefCell<Chain>>;

pub struct TrayMenuView {
    state: Entity<LiveState>,
    chain: Shared,
    path: Vec<i32>,
    palette: Palette,
    child: PointerPopup,
    desired: Option<i32>,
    opened: Option<i32>,
    hovered: Option<i32>,
    requested_size: Option<(f32, f32)>,
    row_bounds: Rc<RefCell<BTreeMap<i32, Bounds<Pixels>>>>,
    _observe: Subscription,
    _release: Subscription,
}
impl TrayMenuView {
    pub fn new(
        state: Entity<LiveState>,
        item: tray::ItemId,
        palette: Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let menu_path = state
            .read(cx)
            .tray
            .items
            .iter()
            .find(|r| r.id == item)
            .and_then(|r| r.menu_path.clone());
        let chain = Rc::new(RefCell::new(Chain {
            item,
            menu_path: menu_path.clone().unwrap_or_default(),
            snapshot: None,
            pending: None,
            root: window.window_handle(),
            valid: menu_path.is_some(),
        }));
        Self::from_chain(state, chain, vec![], palette, window, cx)
    }
    fn from_chain(
        state: Entity<LiveState>,
        chain: Shared,
        path: Vec<i32>,
        palette: Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let observe = cx.observe(&state, |_, _, cx| cx.notify());
        let release = cx.on_release(|view, cx| {
            if !view.path.is_empty() {
                return;
            }
            let mut chain = view.chain.borrow_mut();
            if !chain.valid {
                return;
            }
            chain.valid = false;
            // A release from an obsolete popup never closes an identifiable
            // different menu. Pending root close is handled by the Panel gate.
            if let Some(snapshot) = &chain.snapshot {
                view.state.update(cx, |state, cx| {
                    if current_matches(&state.tray, &chain)
                        && state.tray.menu.as_ref() == Some(snapshot)
                    {
                        state.tray_request(
                            tray::Command::CloseMenuGeneration {
                                generation: snapshot.generation,
                            },
                            cx,
                        );
                    }
                });
            }
        });
        Self {
            state,
            chain,
            path,
            palette,
            child: PointerPopup::new(window, cx, "status submenu"),
            desired: None,
            opened: None,
            hovered: None,
            requested_size: None,
            row_bounds: Rc::new(RefCell::new(BTreeMap::new())),
            _observe: observe,
            _release: release,
        }
    }
    pub fn set_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        if self.palette != palette {
            self.palette = palette;
            if let Some(h) = self
                .child
                .visible_handle()
                .and_then(|h| h.downcast::<Self>())
            {
                let _ = h.update(cx, |child, _, cx| child.set_palette(palette, cx));
            }
            cx.notify();
        }
    }
    fn close_child(&mut self, cx: &mut Context<Self>) {
        self.opened = None;
        self.child.dismiss(cx);
    }
    fn close_chain(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let root = {
            let mut chain = self.chain.borrow_mut();
            chain.valid = false;
            chain.root
        };
        self.close_child(cx);
        window.remove_window();
        if root.window_id() != window.window_handle().window_id() {
            let _ = root.update(cx, |_, w, _| w.remove_window());
        }
    }
    fn reconcile(&mut self, cx: &App) -> bool {
        let state = &self.state.read(cx).tray;
        let mut chain = self.chain.borrow_mut();
        if !chain.valid || !current_matches(state, &chain) {
            chain.valid = false;
            return false;
        }
        let current = state
            .menu
            .as_ref()
            .filter(|m| m.item == chain.item && m.path == chain.menu_path);
        match (&chain.snapshot, current) {
            (None, Some(next)) => chain.snapshot = Some(next.clone()),
            (Some(previous), Some(next)) if previous == next => {}
            (Some(previous), Some(next))
                if chain.pending.as_ref().is_some_and(|(path, generation)| {
                    *generation == previous.generation
                        && changed_only_in_branch(previous, next, path)
                }) =>
            {
                chain.snapshot = Some(next.clone());
                chain.pending = None;
            }
            (Some(_), _) => {
                chain.valid = false;
                return false;
            }
            (None, None) => {}
        }
        chain
            .snapshot
            .as_ref()
            .is_none_or(|m| branch(m, &self.path).is_some())
    }
    fn clear_hover(&mut self, cx: &mut Context<Self>) {
        if self.hovered.take().is_some() || self.desired.take().is_some() {
            self.desired = None;
            self.close_child(cx);
            cx.notify();
        }
    }
    fn hover_row(&mut self, id: i32, window: &mut Window, cx: &mut Context<Self>) {
        if !self.reconcile(cx) {
            self.close_chain(window, cx);
            return;
        }
        let desired = {
            let chain = self.chain.borrow();
            chain
                .snapshot
                .as_ref()
                .and_then(|m| direct_row(m, &self.path, id))
                .filter(|r| submenu(r))
                .map(|r| r.id)
        };
        if self.hovered != Some(id) || self.desired != desired {
            self.hovered = Some(id);
            if self.desired != desired {
                self.close_child(cx);
                self.desired = desired;
            }
            cx.notify();
        }
        self.open_child(window, cx);
    }
    fn open_child(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.child.is_idle() || !self.reconcile(cx) {
            return;
        }
        self.opened = None;
        let Some(id) = self.desired else { return };
        let Some(row) = self.row_bounds.borrow().get(&id).copied() else {
            return;
        };
        let (width, height) = {
            let chain = self.chain.borrow();
            let Some(entry) = chain
                .snapshot
                .as_ref()
                .and_then(|m| direct_row(m, &self.path, id))
                .filter(|r| submenu(r))
            else {
                return;
            };
            menu_size(Some(&entry.children), window, cx)
        };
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
        let mut path = self.path.clone();
        path.push(id);
        let request = {
            let mut chain = self.chain.borrow_mut();
            let generation = chain.snapshot.as_ref().unwrap().generation;
            let pending = (path.clone(), generation);
            if chain.pending.as_ref() == Some(&pending) {
                None
            } else {
                chain.pending = Some(pending);
                Some((chain.item.clone(), generation))
            }
        };
        if let Some((item, generation)) = request {
            self.state.update(cx, |state, cx| {
                state.tray_request(
                    tray::Command::OpenSubmenu {
                        id: item,
                        item_id: id,
                        generation,
                    },
                    cx,
                );
            });
        }
        self.opened = Some(id);
        let state = self.state.clone();
        let chain = self.chain.clone();
        let palette = self.palette;
        self.child.toggle(options, cx, move |window, cx| {
            use gpui::AppContext;
            cx.new(|cx| Self::from_chain(state, chain, path, palette, window, cx))
        });
    }
    fn choose(
        &mut self,
        id: i32,
        displayed_generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.reconcile(cx) {
            self.close_chain(window, cx);
            return;
        }
        let choice = {
            let chain = self.chain.borrow();
            chain.snapshot.as_ref().and_then(|m| {
                direct_row(m, &self.path, id)
                    .map(|r| (!submenu(r), chain.item.clone(), m.generation))
            })
        };
        let Some((leaf, item, generation)) = choice else {
            return;
        };
        if generation != displayed_generation {
            return;
        }
        if !leaf {
            self.hover_row(id, window, cx);
            return;
        }
        // Recheck exact menu and menu object immediately before enqueuing.
        // The worker owns final D-Bus owner/path and revision revalidation. A
        // DBusMenu Event has no revision parameter, so not atomic with a malicious server.
        let sent = self.state.update(cx, |state, cx| {
            let chain = self.chain.borrow();
            if current_matches(&state.tray, &chain)
                && state.tray.menu.as_ref() == chain.snapshot.as_ref()
            {
                state.tray_request(
                    tray::Command::MenuEvent {
                        id: item,
                        item_id: id,
                        generation,
                    },
                    cx,
                );
                true
            } else {
                false
            }
        });
        if sent {
            self.close_chain(window, cx);
        }
    }
    fn row(
        &self,
        row: &MenuEntry,
        generation: u64,
        check: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
        colors: &ColorProvider,
    ) -> AnyElement {
        let theme = colors.theme();
        let active = row.enabled && (self.hovered == Some(row.id) || self.desired == Some(row.id));
        let ink = colors.get(if !row.enabled {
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
        if toggle(row) {
            match (row.toggle_type.as_str(), row.toggle_state) {
                ("radio", Some(1)) => {
                    lead = lead.child(
                        div()
                            .w(px(8.))
                            .h(px(8.))
                            .rounded(px(4.))
                            .bg(gpui::Rgba::from(ink)),
                    )
                }
                ("checkmark", Some(1)) => lead = lead.child(glyph("check", 12., ink, cx)),
                (_, Some(-1)) => {
                    lead = lead.child(div().w(px(10.)).h(px(1.)).bg(gpui::Rgba::from(ink)))
                }
                _ => {}
            }
        }
        let text = plain_label(&row.label);
        let semantic = match row.toggle_state.filter(|_| toggle(row)) {
            Some(1) => format!("{text}, checked"),
            Some(0) => format!("{text}, unchecked"),
            Some(_) => format!("{text}, mixed"),
            None => text.clone(),
        };
        let id = row.id;
        let bounds = self.row_bounds.clone();
        let mut item = div()
            .relative()
            .id(("sni-menu", id as u64))
            .role(Role::MenuItem)
            .aria_disabled(!row.enabled)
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
        if has_icon(row, _window, cx) {
            item = item.child(div().mr(px(ITEM_SPACING)).child(theme_icon(
                &row.icon_name,
                f64::from(ICON_SIZE),
                _window,
                cx,
            )));
        }
        item = item.child(
            colored_label(&text, ink)
                .element(_window, cx)
                .flex_1()
                .h_full()
                .overflow_hidden(),
        );
        if submenu(row) {
            let arrow = colors.get(if active {
                ColorId::HighlightedText
            } else if row.enabled {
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
            if view
                .chain
                .borrow()
                .snapshot
                .as_ref()
                .is_some_and(|m| m.generation == generation)
            {
                view.hover_row(id, window, cx);
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |view, _, window, cx| {
                view.choose(id, generation, window, cx);
                cx.stop_propagation();
            }),
        )
        .into_any_element()
    }
}
fn current_matches(snapshot: &tray::Snapshot, chain: &Chain) -> bool {
    matches!(snapshot.availability, tray::Availability::Ready)
        && snapshot
            .items
            .iter()
            .any(|r| r.id == chain.item && r.menu_path.as_ref() == Some(&chain.menu_path))
}
impl Render for TrayMenuView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.reconcile(cx) {
            cx.defer_in(window, |view, window, cx| view.close_chain(window, cx));
            return div().size_full().into_any_element();
        }
        if self.child.is_idle() && self.desired.is_some() {
            if self.opened.is_some() {
                self.desired = None;
                self.close_child(cx);
            } else {
                cx.defer_in(window, |view, window, cx| view.open_child(window, cx));
            }
        }
        let menu = self.chain.borrow().snapshot.clone();
        let branch = menu.as_ref().and_then(|m| branch(m, &self.path));
        let (w, h) = menu_size(branch, window, cx);
        if self.requested_size.replace((w, h)) != Some((w, h))
            && window.viewport_size() != size(px(w), px(h))
        {
            // A compositor may configure a smaller available extent. Scroll
            // that viewport rather than re-requesting the same size each frame.
            cx.defer_in(window, move |_, window, _| {
                window.resize(size(px(w), px(h)))
            });
        }
        self.row_bounds.borrow_mut().clear();
        let colors =
            ColorProvider::for_mode(Theme::current(cx), self.palette == Palette::Dark, &[]);
        let theme = colors.theme();
        let filtered = rows(branch.unwrap_or_default());
        let check = filtered.iter().any(|r| toggle(r));
        let mut list = div().w_full().flex().flex_col();
        if filtered.is_empty() {
            let text = if menu.is_some() {
                self.state
                    .read(cx)
                    .tray
                    .error
                    .clone()
                    .unwrap_or_else(|| "No menu items".to_owned())
            } else {
                self.state
                    .read(cx)
                    .tray
                    .error
                    .clone()
                    .unwrap_or_else(|| "Loading…".into())
            };
            list = list.child(
                div()
                    .h(px(ROW_HEIGHT))
                    .px(px(ROW_PAD))
                    .flex()
                    .items_center()
                    .child(
                        colored_label(&text, colors.get(ColorId::MenuDisabledText))
                            .element(window, cx)
                            .overflow_hidden(),
                    ),
            );
        }
        for row in filtered {
            if row.separator {
                let hair = 1. / window.scale_factor().max(1.);
                list = list.child(
                    div()
                        .id(("sni-separator", row.id as u64))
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
                list = list.child(self.row(
                    row,
                    menu.as_ref().unwrap().generation,
                    check,
                    window,
                    cx,
                    &colors,
                ));
            }
        }
        div()
            .id("sni-menu-surface")
            .role(Role::Menu)
            .size_full()
            .on_hover(cx.listener(|view, hovered, _, cx| {
                if !*hovered && view.opened.is_none() {
                    view.clear_hover(cx);
                }
            }))
            .rounded(px(theme.window_radius as f32))
            .bg(gpui::Rgba::from(theme.second_background))
            .p(px(CONTENT_MARGIN))
            .overflow_hidden()
            .child(
                div()
                    .id("sni-menu-scroll")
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
    fn row(id: i32, visible: bool, enabled: bool, separator: bool) -> MenuEntry {
        MenuEntry {
            id,
            label: format!("_{id}"),
            visible,
            enabled,
            separator,
            toggle_state: None,
            icon_name: String::new(),
            toggle_type: String::new(),
            has_submenu: false,
            children: vec![],
        }
    }
    fn menu() -> Menu {
        let mut nested = row(4, true, true, false);
        nested.children = vec![row(10, true, true, false), row(11, true, false, false)];
        let mut disabled = row(6, true, false, false);
        disabled.children = vec![row(12, true, true, false)];
        Menu {
            item: tray::ItemId {
                owner: ":1.1".into(),
                path: "/Test".into(),
            },
            path: "/Menu".into(),
            revision: 1,
            generation: 1,
            entries: vec![
                row(1, true, true, true),
                row(2, true, true, false),
                row(3, false, true, false),
                nested,
                row(5, true, true, true),
                disabled,
                row(7, true, true, true),
            ],
        }
    }
    #[test]
    fn mnemonic_separator_and_disabled_ancestry() {
        assert_eq!(plain_label("_Open__file_"), "Open_file");
        let m = menu();
        assert_eq!(
            rows(&m.entries).iter().map(|r| r.id).collect::<Vec<_>>(),
            vec![2, 4, 5, 6]
        );
        assert!(direct_row(&m, &[], 3).is_none());
        assert!(direct_row(&m, &[4], 10).is_some());
        assert!(direct_row(&m, &[4], 11).is_none());
        assert!(direct_row(&m, &[6], 12).is_none());
        assert!(direct_row(&m, &[], 10).is_none());
    }
    #[test]
    fn lazy_submenu_is_not_a_leaf_and_icons_are_names() {
        let mut m = menu();
        let mut lazy = row(100, true, true, false);
        lazy.has_submenu = true;
        m.entries.push(lazy);
        assert!(submenu(direct_row(&m, &[], 100).unwrap()));
        assert!(branch(&m, &[100]).unwrap().is_empty());
        for name in ["/etc/passwd", "../file", "file://a", "a/b", ".", ".."] {
            assert!(!safe_icon(name));
        }
        assert!(safe_icon("document-open-symbolic"));
        let mut updated = m.clone();
        updated.generation += 1;
        assert_ne!(m, updated);
    }
    #[test]
    fn only_requested_subtree_can_update_live_chain() {
        let old = menu();
        let mut next = old.clone();
        next.generation += 1;
        next.revision += 1;
        next.entries
            .iter_mut()
            .find(|r| r.id == 4)
            .unwrap()
            .children
            .push(row(13, true, true, false));
        assert!(changed_only_in_branch(&old, &next, &[4]));
        assert!(!changed_only_in_branch(&old, &next, &[6]));
        next.entries.iter_mut().find(|r| r.id == 2).unwrap().label = "different leaf".into();
        assert!(!changed_only_in_branch(&old, &next, &[4]));
    }
}

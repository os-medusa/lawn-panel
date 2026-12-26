// SPDX-License-Identifier: MIT
//! Notification center layout and interactions. Original geometric reference:
//! Copyright 2026 Reion Wong <reionwong@gmail.com>, BSD-3-Clause;
//! Cutefish notification_centre.{h,cpp}, b9331feaf41b332672d4f0d4302056552a5a8323.
//! Independently implemented GPUI presentation; no fabricated glass pixels.
use crate::pointer_popup::{PointerPopup, anchored_options};
use gpui::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    ScrollHandle, StatefulInteractiveElement, Styled, Subscription, Task, Window,
    WindowBackgroundAppearance, WindowKind, div, point, px, rgb, rgba,
};
use lawn_panel::{
    Palette,
    notifications::{Command, Notice, Notifications, Snapshot},
};
use lawn_toolkit::{
    base::{
        i18n::{tr, trn},
        locale::{DateTime, FormatType, Locale},
    },
    ui::{
        icon::{theme_icon, theme_icon_path},
        theme::Theme,
    },
};
use std::{
    cell::Cell,
    rc::Rc,
    time::{SystemTime, UNIX_EPOCH},
};

const WIDTH: f32 = 404.;
const CARD_WIDTH: f32 = 360.;
const SIDE: f32 = 36.;
const MARGIN: f32 = 8.;
const EMPTY_HEIGHT: f32 = 72.;
const RADIUS: f32 = 20.;
const ICON: f32 = 38.;
const ICON_GAP: f32 = 11.;
const PAD_X: f32 = 14.;
const PAD_Y: f32 = 12.;
const ITEM_GAP: f32 = 8.;
const PEEK: f32 = 8.;
const ACTION_HEIGHT: f32 = 30.;
const MAX_ACTIONS: usize = 3;
const CLOSE_SIZE: f32 = 22.;
const CLOSE_X: f32 = 9.;
const CLOSE_Y: f32 = 4.;
const FALLBACK_ICON: &str = "preferences-desktop-notification";

fn safe_icon(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}
fn friendly_time(received: SystemTime, now: SystemTime) -> String {
    let elapsed = now.duration_since(received).unwrap_or_default().as_secs();
    let minutes = elapsed.saturating_add(30) / 60;
    if minutes < 1 {
        return tr("Now");
    }
    if minutes < 60 {
        return trn("{n} minute ago", "{n} minutes ago", minutes);
    }
    let hours = minutes.saturating_add(30) / 60;
    if hours < 24 {
        return trn("{n} hour ago", "{n} hours ago", hours);
    }
    let days = hours.saturating_add(12) / 24;
    if days <= 10 {
        return trn("{n} day ago", "{n} days ago", days);
    }
    let seconds = match received.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).ok(),
        Err(e) => i64::try_from(e.duration().as_secs())
            .ok()
            .and_then(|v| v.checked_neg())
            .and_then(|v| v.checked_sub(i64::from(e.duration().subsec_nanos() != 0))),
    };
    seconds
        .map(|seconds| {
            Locale::system().format_date_time(
                &DateTime::from_seconds_since_epoch(seconds),
                FormatType::Short,
            )
        })
        .unwrap_or_default()
}
fn minute(now: SystemTime) -> u64 {
    now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() / 60
}
fn peeks(total: usize, expanded: bool) -> usize {
    if expanded {
        0
    } else {
        total.saturating_sub(1).min(2)
    }
}

/// Workarea when supplied by the actual output; ordinary Wayland display
/// implementations can expose full bounds only, so no guessed dock reserve.
fn vertical_area(
    full_height: f32,
    visible_top: f32,
    visible_height: f32,
    bar_height: f32,
) -> (f32, f32) {
    let top = bar_height.max(visible_top).min(full_height);
    let bottom = (visible_top + visible_height).min(full_height).max(top);
    ((top - bar_height).max(0.), (bottom - top).max(1.))
}

struct Live {
    snapshot: Snapshot,
    allowed: bool,
    service: Notifications,
    _task: Task<()>,
}
impl Live {
    fn new(native: bool, cx: &mut Context<Self>) -> Self {
        let service = Notifications::start(native);
        let events = service.states.clone();
        let task = cx.spawn(async move |weak, cx| {
            while let Ok(snapshot) = events.recv().await {
                if weak
                    .update(cx, |state, cx| {
                        if state.allowed && state.service.accepts_snapshot(&snapshot) {
                            state.snapshot = snapshot;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            snapshot: Snapshot {
                entries: vec![],
                unavailable: Some(
                    if native {
                        "Notification service is connecting"
                    } else {
                        "Notification service inactive in preview"
                    }
                    .into(),
                ),
            },
            allowed: native,
            service,
            _task: task,
        }
    }
    fn request(&self, cmd: Command) {
        let _ = self.service.commands.try_send(cmd);
    }
}

pub struct NotificationCenter {
    popup: PointerPopup,
    palette: Rc<Cell<Palette>>,
    live: Entity<Live>,
    started: bool,
    allowed: bool,
}
impl NotificationCenter {
    pub fn new<T: 'static>(window: &Window, cx: &mut Context<T>, native: bool) -> Self {
        Self {
            popup: PointerPopup::new(window, cx, "Notification Center"),
            palette: Rc::new(Cell::new(Palette::Dark)),
            live: cx.new(|cx| Live::new(native, cx)),
            started: native,
            allowed: native,
        }
    }
    /// Start only after the trusted compositor has actually admitted this Panel.
    pub fn set_authorized<T: 'static>(&mut self, cx: &mut Context<T>, allowed: bool) {
        if allowed == self.allowed {
            return;
        }
        self.allowed = allowed;
        if allowed && !self.started {
            self.dismiss(cx);
            self.live = cx.new(|cx| Live::new(true, cx));
            self.started = true;
        } else {
            if !allowed {
                self.dismiss(cx);
            }
            self.live.update(cx, |live, cx| {
                live.allowed = allowed;
                live.service.set_allowed(allowed);
                if !allowed {
                    live.snapshot = Snapshot {
                        entries: vec![],
                        unavailable: Some("Notification service inactive".into()),
                    };
                    cx.notify();
                }
            });
        }
    }
    /// Parent release is a synchronous authority boundary, even while an
    /// asynchronously closing popup still retains the Live entity.
    pub fn retire(&self, cx: &mut App) {
        self.live.update(cx, |live, cx| {
            live.allowed = false;
            live.service.set_allowed(false);
            live.snapshot = Snapshot {
                entries: vec![],
                unavailable: Some("Notification service inactive".into()),
            };
            cx.notify();
        });
    }
    pub fn is_open(&self) -> bool {
        self.popup.visible_handle().is_some()
    }
    pub fn dismiss<T: 'static>(&self, cx: &mut Context<T>) {
        self.popup.dismiss(cx);
    }
    pub fn set_palette(&self, palette: Palette, cx: &mut App) {
        if self.palette.replace(palette) != palette
            && let Some(h) = self
                .popup
                .visible_handle()
                .and_then(|h| h.downcast::<CenterView>())
        {
            let _ = h.update(cx, |_, _, cx| cx.notify());
        }
    }
    /// Refresh friendly age text on the Panel's existing aligned clock tick.
    /// Only a visible center with a changed minute invalidates its content.
    pub fn refresh_time(&self, cx: &mut App) {
        if let Some(h) = self
            .popup
            .visible_handle()
            .and_then(|h| h.downcast::<CenterView>())
        {
            let now = minute(SystemTime::now());
            let _ = h.update(cx, |view, _, cx| {
                if view.last_minute != now {
                    view.last_minute = now;
                    if !view.live.read(cx).snapshot.entries.is_empty() {
                        cx.notify();
                    }
                }
            });
        }
    }
    pub fn toggle<T: 'static>(&self, window: &mut Window, cx: &mut Context<T>, palette: Palette) {
        self.palette.set(palette);
        let palette = self.palette.clone();
        let live = self.live.clone();
        let bar = window.viewport_size().height.as_f32();
        let (offset, height) = window
            .display(cx)
            .map(|d| {
                let bounds = d.bounds();
                let visible = d.visible_bounds();
                vertical_area(
                    bounds.size.height.as_f32(),
                    (visible.origin.y - bounds.origin.y).as_f32(),
                    visible.size.height.as_f32(),
                    bar,
                )
            })
            .unwrap_or((0., 480.));
        let mut options =
            anchored_options(window, window.viewport_size().width - px(1.), WIDTH, height);
        // Original starts at y=workarea.y, then card has 8px inset. The
        // generic popup gap is for menu/control popups, not this center.
        if let WindowKind::AnchoredPopup(popup) = &mut options.kind {
            popup.offset = point(px(0.), px(offset));
        }
        options.window_background = WindowBackgroundAppearance::Transparent;
        self.popup.toggle(options, cx, move |_, cx| {
            cx.new(|cx| CenterView::new(live, palette, cx))
        });
    }
}
struct CenterView {
    live: Entity<Live>,
    palette: Rc<Cell<Palette>>,
    expanded: std::collections::HashSet<String>,
    confirm_clear: bool,
    hovered: Option<(u32, u64)>,
    detail: std::collections::HashSet<(u32, u64)>,
    last_minute: u64,
    scroll: ScrollHandle,
    _subscription: Subscription,
}
impl CenterView {
    fn new(live: Entity<Live>, palette: Rc<Cell<Palette>>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&live, |s, live, cx| {
            s.confirm_clear = false;
            let entries = &live.read(cx).snapshot.entries;
            s.detail.retain(|(id, generation)| {
                entries
                    .iter()
                    .any(|n| n.id == *id && n.generation == *generation)
            });
            s.expanded.retain(|key| {
                entries
                    .iter()
                    .any(|n| format!("{}:{}", n.owner, n.app) == *key)
            });
            if s.hovered.is_some_and(|(id, generation)| {
                !entries
                    .iter()
                    .any(|n| n.id == id && n.generation == generation)
            }) {
                s.hovered = None;
            }
            cx.notify();
        });
        Self {
            live,
            palette,
            expanded: Default::default(),
            confirm_clear: false,
            hovered: None,
            detail: Default::default(),
            last_minute: minute(SystemTime::now()),
            scroll: ScrollHandle::new(),
            _subscription: subscription,
        }
    }
    fn command(&self, cmd: Command, cx: &App) {
        self.live.read(cx).request(cmd);
    }
    fn card(
        &self,
        n: &Notice,
        group: Option<(&str, usize)>,
        peek_count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = self.palette.get().colors();
        let theme = Theme::current(cx);
        let font = theme.font_size() as f32;
        let small = font * 0.85;
        let icon_theme = theme.icon_theme.clone();
        let id = n.id;
        let generation = n.generation;
        let identity = (id, generation);
        let contrasting = if self.palette.get() == Palette::Dark {
            0x101010
        } else {
            0xffffff
        };
        let detailed = self.detail.contains(&identity);
        let title = if n.summary.is_empty() {
            n.app.clone()
        } else {
            n.summary.clone()
        };
        let when = friendly_time(n.received, SystemTime::now());
        let subtitle = n.app_icon.is_empty()
            && !n.summary.is_empty()
            && !n.app.is_empty()
            && n.app != n.summary;

        // Source uses notification icon if present, otherwise generic
        // notification theme icon. Never interpret notification strings as a
        // path, URL or app-supplied bytes. Missing theme assets leave the
        // original 38px column reserved, not an invented app logo.
        let icon = if safe_icon(&n.app_icon)
            && theme_icon_path(
                &icon_theme,
                &n.app_icon,
                ICON as i32,
                f64::from(window.scale_factor()),
            )
            .is_some()
        {
            Some(n.app_icon.as_str())
        } else if theme_icon_path(
            &icon_theme,
            FALLBACK_ICON,
            ICON as i32,
            f64::from(window.scale_factor()),
        )
        .is_some()
        {
            Some(FALLBACK_ICON)
        } else {
            None
        };
        let mut icon_col = div().w(px(ICON)).h(px(ICON)).flex_none();
        if let Some(icon) = icon {
            icon_col = icon_col.child(theme_icon(icon, f64::from(ICON), window, cx));
        }
        let mut text = div().flex_1().min_w(px(0.)).flex().flex_col().gap(px(2.));
        if !title.is_empty() {
            let mut heading = div()
                .id(format!("notification-title-{id}-{generation}"))
                .flex_1()
                .min_w(px(0.))
                .truncate()
                .text_size(px(font))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(title);
            // The standard default action is not drawn as one of the three
            // named action buttons. The title can invoke that actual action;
            // body/other content remains available for detail expansion.
            if n.live && n.actions.iter().any(|(key, _)| key == "default") {
                heading = heading
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(colors.secondary)))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.command(Command::Invoke(id, generation, "default".into()), cx);
                        cx.stop_propagation();
                    }));
            }
            text = text.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(heading)
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(small))
                            .text_color(rgb(colors.secondary))
                            .child(when),
                    ),
            );
        } else if !when.is_empty() {
            text = text.child(
                div()
                    .text_size(px(small))
                    .text_color(rgb(colors.secondary))
                    .child(when),
            );
        }
        if subtitle {
            text = text.child(
                div()
                    .text_size(px(small))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(colors.secondary))
                    .truncate()
                    .child(n.app.clone()),
            );
        }
        if !n.body.is_empty() {
            let mut body = div().w_full().text_size(px(font)).child(n.body.clone());
            if !detailed {
                body = body.line_clamp(4);
            }
            text = text.child(body);
        }
        if let Some((key, count)) = group {
            let key = key.to_owned();
            text = text.child(
                div()
                    .id(format!("notification-group-more-{id}-{generation}"))
                    .mt(px(3.))
                    .text_size(px(small))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(colors.secondary))
                    .cursor_pointer()
                    .child(trn(
                        "{n} more notification",
                        "{n} more notifications",
                        count as u64,
                    ))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.expanded.insert(key.clone());
                        cx.notify();
                        cx.stop_propagation();
                    })),
            );
        }
        let mut card = div()
            .relative()
            .w(px(CARD_WIDTH))
            .flex()
            .flex_col()
            .px(px(PAD_X))
            .py(px(PAD_Y))
            .rounded(px(RADIUS))
            .bg(rgb(colors.background))
            .text_color(rgb(colors.foreground))
            .child(
                div()
                    .id(format!("notification-content-{id}-{generation}"))
                    .min_h(px(ICON))
                    .flex()
                    .items_start()
                    .gap(px(ICON_GAP))
                    .child(icon_col)
                    .child(text)
                    .cursor_pointer()
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if !view.detail.remove(&identity) {
                            view.detail.insert(identity);
                        }
                        cx.notify();
                        cx.stop_propagation();
                    })),
            );
        if n.live && !n.actions.is_empty() {
            let actions = n
                .actions
                .iter()
                .filter(|(key, _)| key != "default")
                .take(MAX_ACTIONS);
            let mut row = div().flex().gap(px(ITEM_GAP)).mt(px(10.));
            let mut count = 0;
            for (i, (key, label)) in actions.enumerate() {
                count += 1;
                let key = key.clone();
                row = row.child(
                    div()
                        .id(format!("notification-action-{id}-{generation}-{i}"))
                        .flex_1()
                        .min_w(px(0.))
                        .h(px(ACTION_HEIGHT))
                        .px(px(6.))
                        .rounded(px(ACTION_HEIGHT / 2.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(rgb(colors.hover))
                        .text_size(px(font))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(div().truncate().child(label.clone()))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(colors.secondary)).text_color(rgb(contrasting)))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.command(Command::Invoke(id, generation, key.clone()), cx);
                            cx.stop_propagation();
                        })),
                );
            }
            if count > 0 {
                card = card.child(row);
            }
        }
        // Render source-style collapsed stack peeks underneath the real lead
        // card. No synthetic notification contents. Each 8px stepped tail
        // uses a narrower opaque fallback surface with original .78/.56 alpha.
        let mut outer = div()
            .id(format!("notification-card-{id}-{generation}"))
            .relative()
            .ml(px(SIDE - CLOSE_X))
            .pl(px(CLOSE_X))
            .mr(px(MARGIN))
            .mt(px(-CLOSE_Y))
            .pt(px(CLOSE_Y))
            .pb(px(peek_count as f32 * PEEK))
            .flex()
            .flex_col()
            .on_hover(cx.listener(move |view, hovered, _, cx| {
                if *hovered {
                    if view.hovered != Some(identity) {
                        view.hovered = Some(identity);
                        cx.notify();
                    }
                } else if view.hovered == Some(identity) {
                    view.hovered = None;
                    cx.notify();
                }
            }));
        for index in (0..peek_count).rev() {
            let step = (index + 1) as f32;
            let alpha = (255.0 * (1.0 - step * 0.22)).round() as u32;
            outer = outer.child(
                div()
                    .absolute()
                    .left(px(CLOSE_X + step * PEEK))
                    .bottom(px((peek_count - index - 1) as f32 * PEEK))
                    .w(px(CARD_WIDTH - 2. * step * PEEK))
                    .h(px(2. * RADIUS + step * PEEK))
                    .rounded(px(RADIUS))
                    .bg(rgba((colors.background << 8) | alpha)),
            );
        }
        outer = outer.child(card);
        if self.hovered == Some(identity) {
            outer = outer.child(
                div()
                    .id(format!("notification-dismiss-{id}-{generation}"))
                    .absolute()
                    .left(px(0.))
                    .top(px(0.))
                    .w(px(CLOSE_SIZE))
                    .h(px(CLOSE_SIZE))
                    .rounded(px(CLOSE_SIZE / 2.))
                    .bg(rgb(colors.hover))
                    .text_color(rgb(colors.foreground))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(14.))
                    .child("×")
                    .cursor_pointer()
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.command(Command::Dismiss(id, generation), cx);
                        cx.stop_propagation();
                    })),
            );
        }
        outer
    }
}
impl Render for CenterView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.palette.get().colors();
        let font = Theme::current(cx).font_size() as f32;
        let small = font * 0.85;
        let snapshot = self.live.read(cx).snapshot.clone();
        let root = div()
            .size_full()
            .pt(px(MARGIN))
            .flex()
            .flex_col()
            .text_color(rgb(colors.foreground));
        if snapshot.entries.is_empty() {
            let message = snapshot
                .unavailable
                .unwrap_or_else(|| tr("No Notifications"));
            return root.child(
                div()
                    .ml(px(SIDE))
                    .w(px(CARD_WIDTH))
                    .h(px(EMPTY_HEIGHT))
                    .rounded(px(RADIUS))
                    .bg(rgb(colors.background))
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(12.))
                    .text_size(px(font))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(colors.secondary))
                    .child(message),
            );
        }
        let clear_ids = snapshot
            .entries
            .iter()
            .map(|n| (n.id, n.generation))
            .collect::<Vec<_>>();
        let root = root.child(
            div()
                .pl(px(SIDE))
                .pr(px(MARGIN))
                .flex()
                .justify_between()
                .items_center()
                .h(px(28.))
                .flex_none()
                .child(
                    div()
                        .rounded(px(14.))
                        .h_full()
                        .px(px(14.))
                        .flex()
                        .items_center()
                        .bg(rgb(colors.background))
                        .text_size(px(font))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(tr("Notification Center")),
                )
                .child(
                    div()
                        .id("notification-clear")
                        .rounded(px(14.))
                        .h_full()
                        .px(px(13.))
                        .flex()
                        .items_center()
                        .bg(rgb(colors.background))
                        .hover(|s| s.bg(rgb(colors.hover)))
                        .text_size(px(small))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(if self.confirm_clear {
                            tr("Clear all")
                        } else {
                            tr("Clear")
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.confirm_clear {
                                this.command(Command::Clear(clear_ids.clone()), cx);
                                this.confirm_clear = false;
                            } else {
                                this.confirm_clear = true;
                            }
                            cx.notify();
                            cx.stop_propagation();
                        })),
                ),
        );
        let mut groups: Vec<(String, Vec<Notice>)> = vec![];
        for n in snapshot.entries {
            let key = format!("{}:{}", n.owner, n.app);
            if let Some((_, entries)) = groups.iter_mut().find(|(k, _)| k == &key) {
                entries.push(n);
            } else {
                groups.push((key, vec![n]));
            }
        }
        let mut list = div()
            .id("notification-list")
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .pt(px(12.))
            .flex()
            .flex_col()
            .gap(px(ITEM_GAP));
        for (key, entries) in groups {
            let expanded = self.expanded.contains(&key);
            let count = entries.len();
            let mut group = div().flex_none().flex().flex_col().gap(px(ITEM_GAP));
            if expanded && count > 1 {
                let collapse = key.clone();
                group = group.child(
                    div()
                        .ml(px(SIDE))
                        .mr(px(MARGIN))
                        .flex()
                        .justify_between()
                        .items_center()
                        .text_size(px(small))
                        .text_color(rgb(colors.secondary))
                        .child(entries[0].app.clone())
                        .child(
                            div()
                                .id(format!("notification-group-less-{key}"))
                                .cursor_pointer()
                                .rounded(px(14.))
                                .px(px(10.))
                                .h(px(28.))
                                .bg(rgb(colors.background))
                                .flex()
                                .items_center()
                                .child(tr("Show less"))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.expanded.remove(&collapse);
                                    cx.notify();
                                    cx.stop_propagation();
                                })),
                        ),
                );
            }
            for n in entries.iter().take(if expanded { count } else { 1 }) {
                group = group.child(self.card(
                    n,
                    (!expanded && count > 1).then_some((key.as_str(), count - 1)),
                    peeks(count, expanded),
                    window,
                    cx,
                ));
            }
            list = list.child(group);
        }
        root.child(list.child(div().h(px(MARGIN)).flex_none()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actual_workarea_and_stack_sizes() {
        assert_eq!(vertical_area(1080., 0., 1080., 32.), (0., 1048.));
        assert_eq!(vertical_area(1080., 32., 950., 32.), (0., 950.));
        assert_eq!(vertical_area(1080., 40., 940., 32.), (8., 940.));
        assert_eq!(
            (
                peeks(1, false),
                peeks(2, false),
                peeks(5, false),
                peeks(5, true)
            ),
            (0, 1, 2, 0)
        );
        assert_eq!(
            (ICON, ACTION_HEIGHT, MAX_ACTIONS, CLOSE_X, CLOSE_Y),
            (38., 30., 3, 9., 4.)
        );
    }
    #[test]
    fn time_and_icon_validation() {
        let now = UNIX_EPOCH + std::time::Duration::from_secs(100_000);
        assert_eq!(friendly_time(now, now), tr("Now"));
        assert_eq!(
            friendly_time(now - std::time::Duration::from_secs(30), now),
            trn("{n} minute ago", "{n} minutes ago", 1)
        );
        assert_eq!(
            friendly_time(now - std::time::Duration::from_secs(60 * 60), now),
            trn("{n} hour ago", "{n} hours ago", 1)
        );
        assert!(safe_icon("org.example.App"));
        for invalid in ["", "..", "/tmp/icon", "file://image", "a/b", "../abc"] {
            assert!(!safe_icon(invalid));
        }
    }
}

#[cfg(all(test, feature = "visual-capture"))]
mod popup_layout_tests {
    use super::*;
    use crate::pointer_popup::layout_test_helpers;
    use gpui::size;

    #[test]
    fn constrained_notifications_reach_last_real_card() {
        for scale in [1., 1.5, 2.] {
            let mut app = layout_test_helpers::context();
            let handle = app
                .open_window(size(px(WIDTH), px(200.)), |_, cx| {
                    let live = cx.new(|_| Live {
                        snapshot: Snapshot {
                            entries: (1..=8)
                                .map(|i| Notice {
                                    id: i,
                                    generation: i as u64,
                                    app: format!("Private fixture {i}"),
                                    app_icon: String::new(),
                                    summary: format!("Notification {i}"),
                                    body: "Actual notification layout test body".into(),
                                    actions: vec![],
                                    live: false,
                                    received: UNIX_EPOCH,
                                    owner: format!(":1.{i}"),
                                })
                                .collect(),
                            unavailable: None,
                        },
                        allowed: false,
                        service: Notifications::start(false),
                        _task: Task::ready(()),
                    });
                    cx.new(|cx| CenterView::new(live, Rc::new(Cell::new(Palette::Light)), cx))
                })
                .unwrap();
            layout_test_helpers::scroll_to_bottom(
                &mut app,
                handle,
                scale,
                point(px(202.), px(130.)),
                |view| view.scroll.clone(),
            );
        }
    }
}

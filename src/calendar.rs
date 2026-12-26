// SPDX-License-Identifier: MIT
//! Calendar popup presentation.
use crate::pointer_popup::{PointerPopup, anchored_options};
use gpui::{
    App, AppContext, Context, InteractiveElement, IntoElement, ParentElement, Render, ScrollHandle,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};
use lawn_panel::{Palette, calendar_model::MonthCalendar, settings};
use std::{cell::Cell, rc::Rc};

const WIDTH: f32 = 328.;
const HEIGHT: f32 = 360.;

pub struct CalendarPopup {
    popup: PointerPopup,
    palette: Rc<Cell<Palette>>,
}
impl CalendarPopup {
    pub fn new<T: 'static>(window: &Window, cx: &mut Context<T>) -> Self {
        Self {
            popup: PointerPopup::new(window, cx, "Calendar"),
            palette: Rc::new(Cell::new(Palette::Dark)),
        }
    }
    pub fn is_open(&self) -> bool {
        self.popup.visible_handle().is_some()
    }
    #[allow(dead_code)] // Used when another popup type is present in the panel.
    pub fn dismiss<T: 'static>(&self, cx: &mut Context<T>) {
        self.popup.dismiss(cx);
    }
    pub fn set_palette(&self, palette: Palette, cx: &mut App) {
        if self.palette.replace(palette) != palette
            && let Some(handle) = self
                .popup
                .visible_handle()
                .and_then(|h| h.downcast::<CalendarView>())
        {
            let _ = handle.update(cx, |_, _, cx| cx.notify());
        }
    }
    /// Reuse the panel's existing minute clock; no additional timer.
    pub fn update_today(&self, today: jiff::civil::Date, cx: &mut App) {
        if let Some(handle) = self
            .popup
            .visible_handle()
            .and_then(|h| h.downcast::<CalendarView>())
        {
            let _ = handle.update(cx, |view, _, cx| {
                let old = view.model.clone();
                view.model.set_today(today);
                if old != view.model {
                    cx.notify();
                }
            });
        }
    }
    pub fn toggle<T: 'static>(&self, window: &mut Window, cx: &mut Context<T>, palette: Palette) {
        self.palette.set(palette);
        let palette = self.palette.clone();
        let options = anchored_options(
            window,
            window.viewport_size().width - px(12.),
            WIDTH,
            crate::pointer_popup::fit_popup_height(window, cx, HEIGHT),
        );
        self.popup.toggle(options, cx, move |_, cx| {
            cx.new(|_| CalendarView::new(palette))
        });
    }
}

struct CalendarView {
    model: MonthCalendar,
    palette: Rc<Cell<Palette>>,
    status: Option<String>,
    settings_available: bool,
    scroll: ScrollHandle,
}
impl CalendarView {
    fn new(palette: Rc<Cell<Palette>>) -> Self {
        Self {
            model: MonthCalendar::new(jiff::ZonedDateTime::now().date()),
            palette,
            status: None,
            settings_available: settings::installed(),
            scroll: ScrollHandle::new(),
        }
    }
}
impl Render for CalendarView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.palette.get().colors();
        let cells = self.model.cells();
        let mut grid = div().flex().flex_col().gap(px(2.));
        {
            let title = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
            grid = grid.child(div().flex().items_center().justify_between().children(
                title.into_iter().map(|day| {
                    div()
                        .w(px(40.))
                        .h(px(24.))
                        .flex()
                        .justify_center()
                        .items_center()
                        .text_color(rgb(colors.secondary))
                        .text_size(px(11.))
                        .child(day)
                }),
            ));
        }
        for week in 0..6 {
            let mut row = div().flex().items_center().justify_between();
            for weekday in 0..7 {
                let index = week * 7 + weekday;
                let item = div()
                    .w(px(40.))
                    .h(px(28.))
                    .flex()
                    .justify_center()
                    .items_center()
                    .rounded(px(5.));
                row = if let Some(day) = cells[index] {
                    let foreground = if day.in_month {
                        colors.foreground
                    } else {
                        colors.secondary
                    };
                    let date = day.date;
                    let item = item
                        .id(format!("calendar-day-{index}"))
                        .cursor_pointer()
                        .text_color(rgb(foreground))
                        .hover(|style| style.bg(rgb(colors.hover)))
                        .child(if day.today {
                            format!("•{}", date.day())
                        } else {
                            date.day().to_string()
                        })
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.model.select(date);
                            cx.notify();
                        }));
                    if day.selected {
                        row.child(item.bg(rgb(colors.hover)))
                    } else {
                        row.child(item)
                    }
                } else {
                    row.child(item)
                };
            }
            grid = grid.child(row);
        }
        let content = div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .id("previous-month")
                            .px(px(12.))
                            .py(px(5.))
                            .rounded(px(4.))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(colors.hover)))
                            .child("‹")
                            .on_click(cx.listener(|view, _, _, cx| {
                                if view.model.previous_month() {
                                    cx.notify();
                                }
                            })),
                    )
                    .child(div().text_size(px(16.)).child(self.model.label()))
                    .child(
                        div()
                            .id("next-month")
                            .px(px(12.))
                            .py(px(5.))
                            .rounded(px(4.))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(colors.hover)))
                            .child("›")
                            .on_click(cx.listener(|view, _, _, cx| {
                                if view.model.next_month() {
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .child(grid)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(colors.secondary))
                            .child(self.model.selected().to_string()),
                    )
                    .child(
                        div()
                            .id("today")
                            .px(px(7.))
                            .py(px(4.))
                            .rounded(px(4.))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(colors.hover)))
                            .child("Today")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.model.set_today(jiff::ZonedDateTime::now().date());
                                view.model.go_today();
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("close-calendar")
                            .px(px(7.))
                            .py(px(4.))
                            .rounded(px(4.))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(colors.hover)))
                            .child("Close")
                            .on_click(cx.listener(|_, _, window, _| window.remove_window())),
                    ),
            )
            .child(if self.settings_available {
                div()
                    .id("date-settings")
                    .rounded(px(4.))
                    .cursor_pointer()
                    .py(px(5.))
                    .text_size(px(12.))
                    .hover(|s| s.bg(rgb(colors.hover)))
                    .child("Date & time settings")
                    .on_click(cx.listener(|view, _, window, cx| {
                        match settings::launch(settings::Page::DateTime) {
                            Ok(()) => window.remove_window(),
                            Err(err) => {
                                view.status = Some(format!("Settings launch failed: {err}"));
                                cx.notify();
                            }
                        }
                    }))
                    .into_any_element()
            } else {
                div()
                    .text_size(px(12.))
                    .text_color(rgb(colors.secondary))
                    .child("Date & time settings unavailable")
                    .into_any_element()
            })
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(colors.secondary))
                    .child(self.status.clone().unwrap_or_default()),
            );
        div()
            .size_full()
            .p(px(10.))
            .overflow_hidden()
            .bg(rgb(colors.background))
            .text_color(rgb(colors.foreground))
            .text_size(px(13.))
            .child(
                div()
                    .id("calendar-scroll")
                    .size_full()
                    .track_scroll(&self.scroll)
                    .overflow_y_scroll()
                    .child(content),
            )
    }
}

#[cfg(all(test, feature = "visual-capture"))]
mod popup_layout_tests {
    use super::*;
    use crate::pointer_popup::layout_test_helpers;
    use gpui::{point, size};

    #[test]
    fn constrained_calendar_settings_and_footer_reachable() {
        for scale in [1., 1.5, 2.] {
            let mut app = layout_test_helpers::context();
            let handle = app
                .open_window(size(px(WIDTH), px(160.)), |_, cx| {
                    cx.new(|_| CalendarView::new(Rc::new(Cell::new(Palette::Light))))
                })
                .unwrap();
            layout_test_helpers::scroll_to_bottom(
                &mut app,
                handle,
                scale,
                point(px(164.), px(80.)),
                |view| view.scroll.clone(),
            );
        }
    }
}

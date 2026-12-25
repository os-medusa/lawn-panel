// SPDX-FileCopyrightText: 2026 Reion Wong <reionwong@gmail.com>
// SPDX-License-Identifier: BSD-3-Clause
//! Native GPUI layout of the source Cutefish MenuBar row and plate geometry.
//! It is shared unchanged by the production window and offscreen fixture.
use crate::bar::{self, Appearance, Fill};
use gpui::{
    AnyElement, Div, FontFeatureTag, FontFeatures, FontWeight, IntoElement, ParentElement, Styled,
    div, linear_color_stop, linear_gradient, px, rgb, rgba,
};

#[derive(Clone, Debug)]
pub struct StripStyle {
    pub appearance: Appearance,
    pub font_family: Option<String>,
    pub small_radius: f32,
    pub scale_factor: f32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    User,
    Menu,
    Status,
    Tray,
    Clock,
}

/// Root RowLayout: no outer padding/gap; left menu slot fills remaining area
/// and clips children; right rows maintain source preferred widths.
pub fn strip(style: &StripStyle, leading: Vec<AnyElement>, trailing: Vec<AnyElement>) -> Div {
    let root = div()
        .size_full()
        .flex()
        .items_center()
        .gap(px(0.))
        .text_color(rgba(style.appearance.foreground()))
        .text_size(px(bar::display_font_px()))
        .whitespace_nowrap();
    let root = if let Some(family) = style.font_family.as_ref().filter(|s| !s.is_empty()) {
        root.font_family(family.clone())
    } else {
        root
    };
    let root = match style.appearance.fill {
        Fill::Flat(fill) => root.bg(rgba(fill)),
        Fill::Gradient(top) => {
            let (first, last) = bar::gradient_stops(style.scale_factor, crate::HEIGHT as f32);
            root.bg(linear_gradient(
                180.,
                linear_color_stop(rgba(top), first),
                linear_color_stop(rgba(top & 0xffffff00), last),
            ))
        }
    };
    root.child(
        div()
            .h_full()
            .min_w(px(0.))
            .flex_1()
            .overflow_hidden()
            .flex()
            .items_center()
            .gap(px(0.))
            .children(leading),
    )
    .children(trailing)
}

/// Original BarItem content and checked plate. Child hit area is the whole
/// 32-pixel entry; the visible plate is inset by 3px and 4px vertically.
pub fn entry(style: &StripStyle, kind: EntryKind, checked: bool, child: impl IntoElement) -> Div {
    entry_with_glyph(style, kind, checked, None, child)
}
/// Set exact glyph width for source parity-aligned icon-only status entries.
pub fn entry_with_glyph(
    style: &StripStyle,
    kind: EntryKind,
    checked: bool,
    glyph_width: Option<f32>,
    child: impl IntoElement,
) -> Div {
    let (pad_left, pad_right, mut plate_left, mut plate_right) = match kind {
        EntryKind::User => (18., 12., 9., 3.),
        EntryKind::Clock => (bar::ITEM_PAD, bar::CLOCK_RIGHT_PAD, 3., 9.),
        _ => (
            bar::ITEM_PAD,
            bar::ITEM_PAD,
            bar::PLATE_INSET,
            bar::PLATE_INSET,
        ),
    };
    let mut item = div()
        .relative()
        .h_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .pl(px(pad_left))
        .pr(px(pad_right));
    if kind == EntryKind::Tray {
        item = item.w(px(bar::TRAY_WIDTH));
    }
    if kind == EntryKind::User {
        item = item.w(px(bar::USER_WIDTH));
    }
    if checked {
        let glyph = glyph_width.or(match kind {
            EntryKind::User | EntryKind::Tray => Some(bar::ICON_SIZE),
            _ => None,
        });
        if let Some(glyph) = glyph {
            let outer = match kind {
                EntryKind::User => bar::USER_WIDTH,
                EntryKind::Tray => bar::TRAY_WIDTH,
                _ => bar::status_width(glyph),
            };
            let delta =
                bar::plate_inset_delta(outer - plate_left - plate_right, glyph, style.scale_factor);
            plate_left += delta;
            plate_right += delta;
        }
        // Source only paints a selected/context-menu plate, not a generic
        // hover box on every icon. The actual selected UI owns this state.
        item = item.child(
            div()
                .absolute()
                .left(px(plate_left))
                .right(px(plate_right))
                .top(px(bar::PLATE_Y))
                .bottom(px(bar::PLATE_Y))
                .rounded(px(style.small_radius))
                .bg(rgba(style.appearance.checked_plate())),
        );
    }
    item.child(
        div()
            .flex()
            .items_center()
            .gap(px(bar::CONTENT_GAP))
            .child(child),
    )
}
pub fn menu(style: &StripStyle, text: &str, application: bool, checked: bool) -> Div {
    let weight = if application {
        if style.appearance.light_contents {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        }
    } else {
        FontWeight::NORMAL
    };
    entry(
        style,
        EntryKind::Menu,
        checked,
        div()
            .font_weight(weight)
            .text_color(rgba(style.appearance.menu_foreground()))
            .child(text.to_owned()),
    )
}
/// The source StatusIcon has a zero-width icon yet keeps its six-pixel
/// row-layout gap before the uppercase keyboard label.
pub fn keyboard(style: &StripStyle, text: &str, checked: bool) -> Div {
    entry(
        style,
        EntryKind::Status,
        checked,
        div().pl(px(bar::CONTENT_GAP)).child(text.to_owned()),
    )
}
pub fn clock(style: &StripStyle, text: &str, checked: bool) -> Div {
    let features = FontFeatures::new([(FontFeatureTag::expect_valid(*b"tnum"), 1)]);
    entry(
        style,
        EntryKind::Clock,
        checked,
        div().font_features(features).child(text.to_owned()),
    )
}
pub fn avatar(
    style: &StripStyle,
    color: u32,
    image: Option<std::path::PathBuf>,
    checked: bool,
) -> Div {
    let badge = div()
        .size(px(bar::ICON_SIZE))
        .rounded_full()
        .overflow_hidden()
        .bg(rgb(color));
    let badge = if let Some(image) = image {
        use gpui::{ObjectFit, StyledImage};
        badge.child(gpui::img(image).size_full().object_fit(ObjectFit::Cover))
    } else {
        badge
    };
    entry(style, EntryKind::User, checked, badge)
}

// SPDX-License-Identifier: MIT
//! Pointer-only upper-panel controls, backed by shared Framework snapshots.
use crate::pointer_popup::fit_popup_height;
use crate::symbols::{
    Network as NetworkSymbol, PowerProfile, Symbol, Volume, control_glyph,
    control_glyph_with_polarity,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Bounds, BoxShadow, Context, DispatchPhase, Div, Entity, FontWeight,
    HitboxBehavior, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Render, ScrollHandle, StatefulInteractiveElement, Styled,
    Subscription, Task, Window, canvas, div, fill, point, px, rgb, rgba, size,
};
#[cfg(feature = "native-protocols")]
use lawn_panel::compositor_protocols::{PanelActions, PopupGlassSpec};
#[cfg(feature = "tray")]
use lawn_panel::tray;
use lawn_panel::{
    Palette,
    media::{Action as MediaAction, MediaState},
    services::{AppearanceState, Availability, Command, Services, Snapshot},
    settings::{self, Page},
};
use lawn_toolkit::ui::{glass_material::GlassMaterial, popup_glass::popup_glass};
#[cfg(feature = "tray")]
use std::{collections::BTreeMap, sync::Arc};

pub struct LiveState {
    pub snapshot: Snapshot,
    services: Services,
    _updates: Task<()>,
    #[cfg(feature = "tray")]
    pub tray: tray::Snapshot,
    #[cfg(feature = "tray")]
    tray_host: tray::Tray,
    #[cfg(feature = "tray")]
    pub pixmaps: BTreeMap<tray::ItemId, Arc<gpui::RenderImage>>,
    #[cfg(feature = "tray")]
    _tray_updates: Task<()>,
}
impl LiveState {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let services = Services::start();
        let updates = services.updates.clone();
        let task = cx.spawn(async move |entity, cx| {
            while let Ok(snapshot) = updates.recv().await {
                if entity
                    .update(cx, |s, cx| {
                        if s.snapshot != snapshot {
                            s.snapshot = snapshot;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        #[cfg(feature = "tray")]
        let tray_host = tray::Tray::start();
        #[cfg(feature = "tray")]
        let updates = tray_host.states.clone();
        #[cfg(feature = "tray")]
        let tray_task = cx.spawn(async move |entity, cx| {
            while let Ok(snapshot) = updates.recv().await {
                if entity
                    .update(cx, |s, cx| {
                        if s.tray != snapshot {
                            let mut images = BTreeMap::new();
                            for item in &snapshot.items {
                                if let Some(pixmap) = &item.icon_pixmap {
                                    let unchanged = s.tray.items.iter().any(|old| {
                                        old.id == item.id
                                            && old.icon_pixmap.as_ref() == Some(pixmap)
                                    });
                                    if unchanged && let Some(image) = s.pixmaps.get(&item.id) {
                                        images.insert(item.id.clone(), image.clone());
                                        continue;
                                    }
                                    let mut bgra = pixmap.rgba.clone();
                                    for pixel in bgra.as_chunks_mut::<4>().0 {
                                        pixel.swap(0, 2);
                                    }
                                    if let Some(buffer) = image::RgbaImage::from_raw(
                                        pixmap.width,
                                        pixmap.height,
                                        bgra,
                                    ) {
                                        images.insert(
                                            item.id.clone(),
                                            Arc::new(gpui::RenderImage::new([image::Frame::new(
                                                buffer,
                                            )])),
                                        );
                                    }
                                }
                            }
                            s.pixmaps = images;
                            s.tray = snapshot;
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
            snapshot: Snapshot::default(),
            services,
            _updates: task,
            #[cfg(feature = "tray")]
            tray: tray::Snapshot {
                availability: tray::Availability::Unavailable("Connecting to tray".into()),
                items: vec![],
                menu: None,
                error: None,
            },
            #[cfg(feature = "tray")]
            tray_host,
            #[cfg(feature = "tray")]
            pixmaps: BTreeMap::new(),
            #[cfg(feature = "tray")]
            _tray_updates: tray_task,
        }
    }
    pub fn request(&mut self, cmd: Command, cx: &mut Context<Self>) {
        if let Err(e) = self.services.request(cmd) {
            self.snapshot.error = Some(e);
            cx.notify();
        }
    }
    #[cfg(feature = "tray")]
    pub fn tray_request(&mut self, cmd: tray::Command, cx: &mut Context<Self>) {
        if let Err(e) = self.tray_host.commands.try_send(cmd) {
            self.tray.error = Some(e.to_string());
            cx.notify();
        }
    }
}
pub fn palette(pref: lawn_panel::ThemePreference, platform: Palette, state: &Snapshot) -> Palette {
    let actual = match &state.appearance {
        Availability::Ready(a) => {
            if a.dark {
                Palette::Dark
            } else {
                Palette::Light
            }
        }
        _ => platform,
    };
    pref.resolve(actual)
}
pub fn sync_toolkit_theme(palette: Palette, snapshot: &Snapshot, cx: &mut App) {
    use lawn_toolkit::ui::theme::Theme;
    let mut theme = if palette == Palette::Dark {
        Theme::dark()
    } else {
        Theme::light()
    };
    if let Availability::Ready(a) = &snapshot.appearance {
        if !a.icon_theme.is_empty() {
            theme.icon_theme = a.icon_theme.clone();
        }
        if !a.font_family.is_empty() {
            theme.font_family = a.font_family.clone();
        }
    }
    if Theme::current(cx) != &theme {
        Theme::set_current(theme, cx);
    }
}
// Visual geometry follows Cutefish Compositor's shell/controlcenter,
// status_panel, and osd/level_track at b9331feaf41b332672d4f0d4302056552a5a8323
// (Copyright 2026 Reion Wong, BSD-3-Clause). This is a GPUI implementation,
// not a copy of the original widgets. The supported native material is
// the original default single rounded body, not custom Look/frost/morph.
const OVERVIEW_WIDTH: f32 = 330.;
const DETAIL_WIDTH: f32 = 320.;
const PANEL_RADIUS: f32 = 16.;
const TILE_RADIUS: f32 = 12.;
const TILE_HEIGHT: f32 = 56.;
const OVERVIEW_GAP: f32 = 10.;
const OVERVIEW_INNER_WIDTH: f32 = OVERVIEW_WIDTH - 2. * OVERVIEW_GAP;
const OVERVIEW_COLUMN_WIDTH: f32 = (OVERVIEW_INNER_WIDTH - OVERVIEW_GAP) / 2.;
const CHEVRON_SIZE: f32 = 12.;
const MEDIA_STACK_HEIGHT: f32 = 2. * TILE_HEIGHT + OVERVIEW_GAP;
const DETAIL_PADDING: f32 = 16.;
const CONTENT_PADDING: f32 = 12.;
const HEADER_HEIGHT: f32 = 28.;
const ROW_HEIGHT: f32 = 36.;
const ROW_GAP: f32 = 2.;
const BADGE_SIZE: f32 = 28.;
const GLYPH_SIZE: f32 = 16.;
const LEVEL_HEIGHT: f32 = 22.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlPage {
    Overview,
    Network,
    Ethernet,
    Bluetooth,
    Sound,
    Battery,
    Brightness,
}
impl ControlPage {
    pub const fn width(self) -> f32 {
        if matches!(self, Self::Overview) {
            OVERVIEW_WIDTH
        } else {
            DETAIL_WIDTH
        }
    }
    pub fn recommended_height(self, state: &Snapshot) -> f32 {
        let detail = match self {
            Self::Overview => {
                let mut heights = media_connectivity_heights(
                    connection_cards(state),
                    matches!(state.media, Availability::Ready(_)),
                );
                if ready_appearance(state).is_some() {
                    heights.push(TILE_HEIGHT);
                }
                if let Availability::Ready(b) = &state.brightness
                    && !b.displays.is_empty()
                {
                    heights.push(if b.displays.len() == 1 {
                        68.
                    } else {
                        TILE_HEIGHT
                    });
                }
                if matches!(&state.audio, Availability::Ready(_)) {
                    heights.push(68.); // source titled slider 12+label+6+22+12
                }
                let content = heights.iter().sum::<f32>()
                    + heights.len().saturating_sub(1) as f32 * OVERVIEW_GAP;
                // Keep room for the honest unavailable message; an actual
                // single 56px card needs just its two source 10px margins.
                return (2. * OVERVIEW_GAP
                    + content
                    + if state.error.is_some() { 24. } else { 0. })
                .clamp(if heights.is_empty() { 86. } else { 76. }, 560.);
            }
            Self::Network => match &state.network {
                Availability::Ready(n) if n.wifi == Some(true) => {
                    28. + n.choices.len().min(20) as f32 * (ROW_HEIGHT + ROW_GAP)
                        + if n.hotspot { ROW_HEIGHT } else { 0. }
                }
                _ => 22.,
            },
            Self::Ethernet => 30.,
            Self::Bluetooth => match &state.bluetooth {
                Availability::Ready(b) if b.enabled => {
                    b.paired.len().min(32) as f32 * (ROW_HEIGHT + ROW_GAP) + 20.
                }
                _ => 22.,
            },
            Self::Sound => 116.,
            Self::Battery => match &state.power {
                Availability::Ready(p) => {
                    70. + p.profiles.len().min(8) as f32 * (ROW_HEIGHT + ROW_GAP)
                }
                _ => 65.,
            },
            Self::Brightness => match &state.brightness {
                Availability::Ready(b) => {
                    (b.displays.len().max(1) + b.unavailable.len()) as f32 * 70.
                }
                _ => 30.,
            },
        };
        // Direct status panels use content height up to the actual available
        // display room. The native popup is repositioned as the list changes.
        (2. * CONTENT_PADDING + HEADER_HEIGHT + 8. + detail + 38.).clamp(120., 560.)
    }
    const fn title(self) -> &'static str {
        match self {
            Self::Overview => "Control Center",
            Self::Network => "Wi-Fi",
            Self::Ethernet => "Ethernet",
            Self::Bluetooth => "Bluetooth",
            Self::Sound => "Sound",
            Self::Battery => "Battery",
            Self::Brightness => "Display",
        }
    }
    const fn settings(self) -> Option<(&'static str, Page)> {
        match self {
            Self::Overview => None,
            Self::Network => Some(("Wi-Fi Settings", Page::Wlan)),
            Self::Ethernet => Some(("Ethernet Settings", Page::Ethernet)),
            Self::Bluetooth => Some(("Bluetooth Settings", Page::Bluetooth)),
            Self::Sound => Some(("Sound Settings", Page::Sound)),
            Self::Battery => Some(("Battery Settings", Page::Battery)),
            Self::Brightness => Some(("Display Settings", Page::Display)),
        }
    }
}

fn connections(state: &Snapshot) -> (bool, bool, bool) {
    let wifi = matches!(&state.network, Availability::Ready(n) if n.wifi.is_some());
    let bluetooth = matches!(&state.bluetooth, Availability::Ready(_));
    // The original hides the Ethernet card when Wi-Fi and Bluetooth are
    // both present. Do not infer an Ethernet device from a connection name.
    let ethernet = matches!(&state.network, Availability::Ready(n) if n.wired_available)
        && !(wifi && bluetooth);
    (wifi, ethernet, bluetooth)
}
fn connection_cards(state: &Snapshot) -> usize {
    let (wifi, ethernet, bluetooth) = connections(state);
    usize::from(wifi) + usize::from(ethernet) + usize::from(bluetooth)
}

fn ready_appearance(state: &Snapshot) -> Option<&AppearanceState> {
    match &state.appearance {
        Availability::Ready(a) if a.owner.starts_with(':') => Some(a),
        _ => None,
    }
}

fn connectivity_width(count: usize) -> f32 {
    if count == 1 {
        OVERVIEW_INNER_WIDTH
    } else {
        OVERVIEW_COLUMN_WIDTH
    }
}

fn media_connectivity_heights(count: usize, available: bool) -> Vec<f32> {
    match (count, available) {
        (2, true) => vec![MEDIA_STACK_HEIGHT],
        (1, true) => vec![TILE_HEIGHT, TILE_HEIGHT],
        (0, true) => vec![TILE_HEIGHT],
        (_, false) => vec![TILE_HEIGHT; count.div_ceil(2)],
        _ => unreachable!("only two connection cards are allowed"),
    }
}

// Only the actual, generation-bound popup surface owner may accept the
// requested material. Do not paint a transparent body merely because a
// preference or a protocol global exists.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PopupMaterial {
    fallback: u32,
    requested: Option<GlassMaterial>,
}
impl PopupMaterial {
    fn for_state(palette: Palette, state: &Snapshot) -> Self {
        let dark = palette == Palette::Dark;
        Self {
            // panel_style.cpp: statusSurfaceColor, unchanged opaque fallback.
            fallback: if dark { 0x242529ff } else { 0xfafafcff },
            requested: ready_appearance(state)
                .filter(|a| !a.reduce_transparency)
                .map(|_| popup_glass(dark)),
        }
    }

    fn surface(self, same_surface_applied: Option<GlassMaterial>) -> u32 {
        if self.requested.is_some() && self.requested == same_surface_applied {
            0x00000000
        } else {
            self.fallback
        }
    }
}

#[derive(Clone, Copy)]
struct PopupStyle {
    palette: Palette,
    surface: u32,
    ink: u32,
    secondary: u32,
    accent: u32,
    tile: u32,
    inactive_badge: u32,
    hover: u32,
    font_size: f32,
    small_font_size: f32,
    card_padding: f32,
    card_gap: f32,
    small_spacing: f32,
}
impl PopupStyle {
    fn new(palette: Palette, surface: u32, cx: &App) -> Self {
        // panel_style.cpp: statusSurfaceColor, tileColor and row badge colors.
        // The popup body comes from the live native material decision; its
        // tiles and foreground use the original source colors.
        let colors = palette.colors();
        let dark = palette == Palette::Dark;
        let theme = lawn_toolkit::ui::theme::Theme::current(cx);
        Self {
            palette,
            surface,
            ink: colors.foreground,
            secondary: if dark { 0x999999 } else { colors.secondary },
            accent: theme.highlight.argb() & 0xffffff,
            tile: if dark { 0xffffff1f } else { 0xffffff8c },
            inactive_badge: if dark { 0xffffff26 } else { 0x0000001a },
            hover: if dark { 0xffffff14 } else { 0x00000014 },
            font_size: theme.font_size() as f32,
            small_font_size: theme.small_font_size() as f32,
            card_padding: theme.large_spacing as f32,
            card_gap: (theme.small_spacing * 1.5) as f32,
            small_spacing: theme.small_spacing as f32,
        }
    }
    fn badge(self, symbol: Symbol, active: bool) -> Div {
        let glyph = control_glyph(
            symbol,
            rgb(if active || self.palette == Palette::Dark {
                0xffffff
            } else {
                0x383838
            }),
            GLYPH_SIZE,
            GLYPH_SIZE,
        );
        div()
            .size(px(BADGE_SIZE))
            .flex_shrink_0()
            .rounded_full()
            .bg(if active {
                rgb(self.accent)
            } else {
                rgba(self.inactive_badge)
            })
            .flex()
            .items_center()
            .justify_center()
            .child(glyph)
    }

    fn card(self, width: f32) -> Div {
        div()
            .w(px(width))
            .flex_shrink_0()
            .h(px(TILE_HEIGHT))
            .px(px(self.card_padding))
            .rounded(px(TILE_RADIUS))
            .bg(rgba(self.tile))
            .flex()
            .items_center()
            .gap(px(self.card_gap))
    }

    fn card_label(self, title: String, status: String) -> Div {
        div()
            .flex_1()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(div().text_size(px(self.font_size)).truncate().child(title))
            .child(
                div()
                    .text_size(px(self.small_font_size))
                    .text_color(rgb(self.secondary))
                    .truncate()
                    .child(status),
            )
    }

    // Use the same built-in 12px chevron as Cutefish DetailChevron. Keep its
    // layout slot reserved, but display it only on hover, not as permanent text.
    fn chevron(self, group: String) -> Div {
        let glyph = lawn_toolkit::ui::icon::with_glyph_data(
            "chevron-right-small",
            f64::from(CHEVRON_SIZE),
            |bytes| {
                gpui::svg()
                    .size_full()
                    .data(bytes)
                    .text_color(rgb(self.secondary))
            },
        );
        div()
            .size(px(CHEVRON_SIZE))
            .flex_shrink_0()
            .opacity(0.)
            .group_hover(group, |s| s.opacity(1.))
            .children(glyph)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum LevelTarget {
    Brightness {
        owner: String,
        id: String,
    },
    #[cfg(feature = "audio")]
    Volume {
        generation: u64,
        id: u32,
        serial: String,
    },
}
impl LevelTarget {
    fn current(&self, state: &Snapshot) -> Option<u16> {
        match self {
            Self::Brightness { owner, id } => match &state.brightness {
                Availability::Ready(b) if b.owner == *owner => b
                    .displays
                    .iter()
                    .find(|d| d.id == *id)
                    .map(|d| d.percent as u16),
                _ => None,
            },
            #[cfg(feature = "audio")]
            Self::Volume {
                generation,
                id,
                serial,
            } => match &state.audio {
                Availability::Ready(a)
                    if a.writable
                        && a.generation == *generation
                        && a.id == *id
                        && a.serial == *serial =>
                {
                    Some(a.percent)
                }
                _ => None,
            },
        }
    }
    fn command(&self, state: &Snapshot, value: u16) -> Option<Command> {
        self.current(state)?;
        Some(match self {
            Self::Brightness { owner, id } => Command::Brightness {
                owner: owner.clone(),
                id: id.clone(),
                percent: value.clamp(1, 100) as u8,
            },
            #[cfg(feature = "audio")]
            Self::Volume {
                generation,
                id,
                serial,
            } => Command::AudioVolume {
                generation: *generation,
                id: *id,
                serial: serial.clone(),
                percent: value.min(100),
            },
        })
    }
    fn minimum(&self) -> u16 {
        match self {
            Self::Brightness { .. } => 1,
            #[cfg(feature = "audio")]
            Self::Volume { .. } => 0,
        }
    }
}

// LevelSlider::dragTo and LevelTrack::knobRect: the pointer is relative to the
// actual laid out track, whose knob diameter is the track height.
fn level_percent(x: f32, width: f32, height: f32, minimum: u16) -> Option<u16> {
    let travel = width - height;
    if !travel.is_finite() || travel <= 0. || !x.is_finite() || minimum > 100 {
        return None;
    }
    let fraction = ((x - height * 0.5) / travel).clamp(0., 1.);
    Some((minimum as f32 + fraction * (100 - minimum) as f32).round() as u16)
}
#[derive(Clone)]
struct LevelDrag {
    target: LevelTarget,
    value: u16,
    last_sent: Option<u16>,
    last_at: std::time::Instant,
}
pub struct QuickSettings {
    state: Entity<LiveState>,
    #[cfg(feature = "native-protocols")]
    actions: Option<PanelActions>,
    palette: Palette,
    root_page: ControlPage,
    page: ControlPage,
    requested_size: Option<(f32, f32)>,
    scroll: ScrollHandle,
    drag: Option<LevelDrag>,
    settings_available: bool,
    error: Option<String>,
    _observe: Subscription,
}
impl QuickSettings {
    pub fn new(state: Entity<LiveState>, palette: Palette, cx: &mut Context<Self>) -> Self {
        Self::for_page(state, palette, ControlPage::Overview, cx)
    }
    pub fn for_page(
        state: Entity<LiveState>,
        palette: Palette,
        page: ControlPage,
        cx: &mut Context<Self>,
    ) -> Self {
        let observe = cx.observe(&state, |_, _, cx| cx.notify());
        Self {
            state,
            #[cfg(feature = "native-protocols")]
            actions: None,
            palette,
            root_page: page,
            page,
            requested_size: None,
            scroll: ScrollHandle::new(),
            drag: None,
            settings_available: settings::installed(),
            error: None,
            _observe: observe,
        }
    }
    #[cfg(feature = "native-protocols")]
    pub fn with_native_actions(mut self, actions: Option<PanelActions>) -> Self {
        // PanelActions owns weak references only. This popup cannot prolong
        // the Panel layer or the compositor authority after parent teardown.
        self.actions = actions;
        self
    }
    fn body_color(&self, window: &Window, state: &Snapshot) -> u32 {
        let material = PopupMaterial::for_state(self.palette, state);
        #[cfg(feature = "native-protocols")]
        let applied = self.actions.as_ref().and_then(|actions| {
            // The entire actual viewport is the source default single body,
            // including whichever overview/detail page is currently shown.
            // This is the configured drawable size, not a requested resize.
            let viewport = window.viewport_size();
            let spec = material.requested.and_then(|glass| {
                PopupGlassSpec::full_viewport(
                    f32::from(viewport.width),
                    f32::from(viewport.height),
                    PANEL_RADIUS as i32,
                    glass,
                )
            });
            // None explicitly withdraws any previously active material, e.g.
            // on reduce-transparency or loss of the Appearance owner. A
            // mismatch/unsupported role paints the actual source fallback.
            actions
                .set_popup_glass(window, spec)
                .then_some(material.requested)
                .flatten()
        });
        #[cfg(not(feature = "native-protocols"))]
        let applied = {
            let _ = window;
            None
        };
        material.surface(applied)
    }
    fn request(&mut self, cmd: Command, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| s.request(cmd, cx))
    }
    fn settings(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        match settings::launch(page) {
            Ok(()) => window.remove_window(),
            Err(e) => {
                self.error = Some(e.to_string());
                cx.notify();
            }
        }
    }
    pub fn set_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        if self.palette != palette {
            self.palette = palette;
            cx.notify();
        }
    }
    fn go(&mut self, page: ControlPage, window: &mut Window, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            window.release_pointer();
        }
        self.page = page;
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.requested_size = None;
        let preferred = page.recommended_height(&self.state.read(cx).snapshot);
        self.request_size(preferred, window, cx);
        cx.notify();
    }
    fn request_size(&mut self, preferred: f32, window: &mut Window, cx: &mut Context<Self>) {
        let width = self.root_page.width();
        let height = fit_popup_height(window, cx, preferred);
        let requested = (width, height);
        // xdg_popup.reposition is asynchronous. Request only when measured
        // content/available output room changes, not while waiting for configure.
        if self.requested_size.replace(requested) != Some(requested)
            && window.viewport_size() != size(px(width), px(height))
        {
            window.resize(size(px(width), px(height)));
        }
    }
    fn move_level(
        &mut self,
        target: &LevelTarget,
        value: u16,
        final_value: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.drag.as_mut().filter(|drag| drag.target == *target) else {
            return;
        };
        drag.value = value;
        // Keep pointer feedback immediate, coalesce real requests on a long
        // drag; the authoritative framework validates exact owner/id/serial.
        let now = std::time::Instant::now();
        if drag.last_sent == Some(value)
            || (!final_value
                && drag.last_sent.is_some()
                && now.duration_since(drag.last_at).as_millis() < 33)
        {
            cx.notify();
            return;
        }
        drag.last_sent = Some(value);
        drag.last_at = now;
        let cmd = target.command(&self.state.read(cx).snapshot, value);
        if let Some(cmd) = cmd {
            self.request(cmd, cx);
        }
        #[cfg(feature = "audio")]
        if let LevelTarget::Volume {
            generation,
            id,
            serial,
        } = target
        {
            let mute = match &self.state.read(cx).snapshot.audio {
                Availability::Ready(a)
                    if target.current(&self.state.read(cx).snapshot).is_some()
                        && a.muted != (value == 0) =>
                {
                    Some(value == 0)
                }
                _ => None,
            };
            // The source slider unmutes on a positive level, mutes at zero.
            if let Some(muted) = mute {
                self.request(
                    Command::AudioMuted {
                        generation: *generation,
                        id: *id,
                        serial: serial.clone(),
                        muted,
                    },
                    cx,
                );
            }
        }
        cx.notify();
    }
    fn level(
        &self,
        target: Option<LevelTarget>,
        value: u16,
        symbol: Symbol,
        style: PopupStyle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let value = self
            .drag
            .as_ref()
            .filter(|d| target.as_ref() == Some(&d.target))
            .map_or(value, |d| d.value);
        let weak = cx.entity().downgrade();
        let dark = style.palette == Palette::Dark;
        let enabled = target.is_some();
        let minimum = target.as_ref().map_or(0, LevelTarget::minimum);
        let fraction = (value.clamp(minimum, 100) - minimum) as f32 / (100 - minimum) as f32;
        let track = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |b, hit, window, _cx| {
                let w = f32::from(b.size.width);
                let h = f32::from(b.size.height);
                if !w.is_finite() || w <= h || h <= 0. {
                    return;
                }
                // LevelTrack sunken colors in compositor_colors.cpp:32-35.
                let r = px(h * 0.5);
                let outline = rgba(if dark { 0x00000066 } else { 0x0000001a });
                let hair =
                    px((window.scale_factor().round().max(1.)) / window.scale_factor().max(1.));
                let fill_width = h + (w - h) * fraction;
                let filled = Bounds::new(b.origin, size(px(fill_width), px(h)));
                let knob = Bounds::new(
                    point(b.origin.x + px(fill_width - h), b.origin.y),
                    size(px(h), px(h)),
                );
                window.paint_quad(
                    fill(b, rgba(if dark { 0x0000004d } else { 0x00000014 }))
                        .corner_radii(r)
                        .border_widths(hair)
                        .border_color(outline),
                );
                window.paint_quad(
                    fill(filled, rgb(0xffffff))
                        .corner_radii(r)
                        .border_widths(hair)
                        .border_color(outline),
                );
                let scale = window.scale_factor().max(1.);
                window.paint_drop_shadows(
                    knob,
                    r.into(),
                    &[BoxShadow::new(
                        px(0.),
                        px(0.),
                        rgba(if dark { 0x0000004d } else { 0x0000001f }).into(),
                    )
                    .blur_radius(px((3. * scale + 1.) / 3.3333 / scale))],
                );
                window.paint_quad(
                    fill(knob, rgb(0xffffff))
                        .corner_radii(r)
                        .border_widths(hair)
                        .border_color(rgba(if dark { 0x0000004d } else { 0x00000014 })),
                );
                let Some(target) = target else { return };
                let Some(entity) = weak.upgrade() else {
                    return;
                };
                let target1 = target.clone();
                let e = entity.downgrade();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble
                        || event.button != MouseButton::Left
                        || !hit.is_hovered(window)
                    {
                        return;
                    }
                    if let Some(value) =
                        level_percent(f32::from(event.position.x - b.origin.x), w, h, minimum)
                    {
                        let _ = e.update(cx, |s, cx| {
                            if target1.current(&s.state.read(cx).snapshot).is_none() {
                                return;
                            }
                            window.capture_pointer(hit.id);
                            s.drag = Some(LevelDrag {
                                target: target1.clone(),
                                value,
                                last_sent: None,
                                last_at: std::time::Instant::now(),
                            });
                            s.move_level(&target1, value, false, cx);
                            cx.stop_propagation();
                        });
                    }
                });
                let e = entity.downgrade();
                let target2 = target.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let _ = e.update(cx, |s, cx| {
                        if !s.drag.as_ref().is_some_and(|d| d.target == target2) {
                            return;
                        }
                        if target2.current(&s.state.read(cx).snapshot).is_none() {
                            s.drag.take();
                            window.release_pointer();
                            cx.notify();
                            return;
                        }
                        if let Some(value) =
                            level_percent(f32::from(event.position.x - b.origin.x), w, h, minimum)
                        {
                            s.move_level(&target2, value, false, cx);
                            cx.stop_propagation();
                        }
                    });
                });
                let e = entity.downgrade();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                        return;
                    }
                    let _ = e.update(cx, |s, cx| {
                        if !s.drag.as_ref().is_some_and(|d| d.target == target) {
                            return;
                        }
                        if let Some(value) =
                            level_percent(f32::from(event.position.x - b.origin.x), w, h, minimum)
                        {
                            s.move_level(&target, value, true, cx);
                        }
                        s.drag.take();
                        window.release_pointer();
                        cx.notify();
                        cx.stop_propagation();
                    });
                });
            },
        )
        .size_full();
        div()
            .relative()
            .w_full()
            .h(px(LEVEL_HEIGHT))
            .opacity(if enabled { 1. } else { 0.5 })
            .child(track)
            .child(
                div()
                    .absolute()
                    .left(px(4.))
                    .top(px(4.))
                    .size(px(14.))
                    .child(control_glyph(symbol, rgba(0x383838b3), 14., 14.)),
            )
            .into_any_element()
    }
    fn link(
        &self,
        title: &'static str,
        page: Page,
        style: PopupStyle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut link = div()
            .id(format!("settings:{}", page.module()))
            .h(px(30.))
            .flex()
            .items_center()
            .rounded(px(10.))
            .px(px(6.))
            .child(title);
        if self.settings_available {
            link = link
                .cursor_pointer()
                .hover(move |s| s.bg(rgba(style.hover)))
                .on_click(cx.listener(move |s, _, w, cx| s.settings(page, w, cx)));
        } else {
            link = link.text_color(rgb(style.secondary));
        }
        link.into_any_element()
    }
    #[allow(clippy::too_many_arguments)] // source visual fields and independent click targets
    fn module_card(
        &self,
        page: ControlPage,
        width: f32,
        title: &str,
        status: String,
        symbol: Symbol,
        active: bool,
        toggle: Option<Command>,
        style: PopupStyle,
        cx: &mut Context<Self>,
    ) -> Div {
        // CardItem uses a 28px disc; the disc toggles, the text/chevron opens
        // details. Sibling hit targets avoid a double action on one click.
        let badge = style.badge(symbol, active);
        let badge = if let Some(cmd) = toggle {
            badge
                .id(format!("toggle:{page:?}"))
                .cursor_pointer()
                .on_click(cx.listener(move |s, _, _, cx| s.request(cmd.clone(), cx)))
                .into_any_element()
        } else {
            badge
                .id(format!("open-icon:{page:?}"))
                .cursor_pointer()
                .on_click(cx.listener(move |s, _, w, cx| s.go(page, w, cx)))
                .into_any_element()
        };
        let group = format!("control-card:{page:?}");
        style.card(width).group(group.clone()).child(badge).child(
            div()
                .id(format!("details:{page:?}"))
                .flex_1()
                .overflow_hidden()
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(px(style.small_spacing))
                .child(style.card_label(title.to_owned(), status))
                .child(style.chevron(group))
                .on_click(cx.listener(move |s, _, w, cx| s.go(page, w, cx))),
        )
    }

    fn dark_mode_card(
        &self,
        appearance: &AppearanceState,
        style: PopupStyle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cmd = Command::DarkMode {
            owner: appearance.owner.clone(),
            dark: !appearance.dark,
        };
        // A source circle/card with no detail action is one hit target,
        // not a disc plus a second button. The service reports the new state;
        // never optimistically change the check mark or local appearance.
        style
            .card(OVERVIEW_COLUMN_WIDTH)
            .id("toggle:dark-mode")
            .cursor_pointer()
            .child(style.badge(Symbol::DarkMode, appearance.dark))
            .child(style.card_label(
                "Dark Mode".into(),
                if appearance.dark { "On" } else { "Off" }.into(),
            ))
            .on_click(cx.listener(move |s, _, _, cx| s.request(cmd.clone(), cx)))
            .into_any_element()
    }

    fn slider_card(
        &self,
        page: ControlPage,
        title: &str,
        detail: String,
        level: AnyElement,
        style: PopupStyle,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .rounded(px(TILE_RADIUS))
            .bg(rgba(style.tile))
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .id(format!("slider-detail:{page:?}"))
                    .flex()
                    .items_center()
                    .justify_between()
                    .cursor_pointer()
                    .child(div().text_size(px(12.)).child(title.to_owned()))
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(rgb(style.secondary))
                            .child(detail),
                    )
                    .child(div().text_color(rgb(style.secondary)).child("›"))
                    .on_click(cx.listener(move |s, _, w, cx| s.go(page, w, cx))),
            )
            .child(level)
    }
    #[allow(clippy::too_many_arguments)] // source hit-target geometry and verified action
    fn media_button(
        &self,
        action: MediaAction,
        symbol: Symbol,
        player: Option<&MediaState>,
        button: f32,
        x: f32,
        y: f32,
        style: PopupStyle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dark = style.palette == Palette::Dark;
        let cmd = player.filter(|p| p.allows(action)).map(|p| Command::Media {
            target: p.target.clone(),
            action,
        });
        let glyph = control_glyph_with_polarity(
            symbol,
            dark,
            rgba(if dark { 0xffffffd1 } else { 0x383838bd }),
            button * 0.75,
            button * 0.75,
        );
        let target = div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .size(px(button))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .child(glyph);
        if let Some(cmd) = cmd {
            target
                .id(format!("media:{action:?}"))
                .cursor_pointer()
                .hover(move |s| s.bg(rgba(if dark { 0xffffff33 } else { 0x0000001a })))
                .active(move |s| s.bg(rgba(if dark { 0xffffff4d } else { 0x00000033 })))
                .on_click(cx.listener(move |s, _, _, cx| s.request(cmd.clone(), cx)))
                .into_any_element()
        } else {
            // Original MediaTile::setState: inactive glyph, no pointer action.
            target.opacity(0.35).into_any_element()
        }
    }

    fn media_tile(
        &self,
        width: f32,
        height: f32,
        player: Option<&MediaState>,
        style: PopupStyle,
        cx: &mut Context<Self>,
    ) -> Div {
        let dark = style.palette == Palette::Dark;
        let title = player
            .map(|p| {
                if p.title.is_empty() {
                    p.identity.clone()
                } else {
                    p.title.clone()
                }
            })
            .unwrap_or_else(|| "Not Playing".into());
        let artist = player.map(|p| p.artist.as_str()).unwrap_or("");
        let stacked = width == OVERVIEW_COLUMN_WIDTH;
        // Use the source MediaTile::layout/layoutStacked geometry. Explicit
        // line heights are the measured reservation in this GPUI layout.
        let padding = style.card_padding;
        let spacing = style.small_spacing;
        let title_height = (style.font_size * 1.2).ceil();
        let artist_height = if artist.is_empty() {
            0.
        } else {
            (style.small_font_size * 1.2).ceil()
        };
        let button = if stacked { 32. } else { 28. };
        let (art, text_x, text_y, text_width, button_x, button_y, step) = if stacked {
            let button_y = height - (padding - button / 4.) - button;
            let optical = button / 8.;
            let latest_top = button_y - spacing + optical - title_height - artist_height;
            let cover_gap = spacing + optical;
            let art = (latest_top - padding - cover_gap).clamp(0., TILE_HEIGHT - 2. * padding);
            let text_y =
                ((padding + art + cover_gap + latest_top) / 2.).clamp(0., latest_top.max(0.));
            let step = button + 8.;
            (
                art,
                padding,
                text_y,
                width - 2. * padding,
                (width - button) / 2. - step,
                button_y,
                step,
            )
        } else {
            let art = TILE_HEIGHT - 2. * padding;
            let step = button + spacing;
            let buttons_width = 3. * button + 2. * spacing;
            let inset = (button - button * 0.75) / 2.;
            let right_margin = -inset - (button - 2. * inset) * 3.125 / 16. + 2.;
            let button_x = width - padding - right_margin - buttons_width;
            let text_x = padding + art + padding;
            (
                art,
                text_x,
                padding + (art - title_height - artist_height) / 2.,
                (button_x - padding - text_x).max(0.),
                button_x,
                padding + (art - button) / 2.,
                step,
            )
        };
        let (play_action, play_glyph) = if player.is_some_and(|p| p.playing) {
            (MediaAction::Pause, Symbol::MediaPause)
        } else {
            (MediaAction::Play, Symbol::MediaPlay)
        };
        div()
            .relative()
            .w(px(width))
            .h(px(height))
            .flex_shrink_0()
            .rounded(px(TILE_RADIUS))
            .bg(rgba(style.tile))
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .left(px(padding))
                    .top(px(padding))
                    .size(px(art))
                    .rounded(px(8.))
                    .bg(rgba(style.inactive_badge))
                    .child(control_glyph_with_polarity(
                        Symbol::MediaCover,
                        dark,
                        rgb(if dark { 0xffffff } else { 0x383838 }),
                        art,
                        art,
                    )),
            )
            .child(
                div()
                    .absolute()
                    .left(px(text_x))
                    .top(px(text_y))
                    .w(px(text_width))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(
                        div()
                            .text_size(px(style.font_size))
                            .line_height(px(title_height))
                            .when(stacked && player.is_some(), |e| {
                                e.font_weight(FontWeight::BOLD)
                            })
                            .truncate()
                            .child(title),
                    )
                    .children((!artist.is_empty()).then(|| {
                        div()
                            .text_size(px(style.small_font_size))
                            .line_height(px(artist_height))
                            .opacity(0.6)
                            .truncate()
                            .child(artist.to_owned())
                    })),
            )
            .child(self.media_button(
                MediaAction::Previous,
                Symbol::MediaPrevious,
                player,
                button,
                button_x,
                button_y,
                style,
                cx,
            ))
            .child(self.media_button(
                play_action,
                play_glyph,
                player,
                button,
                button_x + step,
                button_y,
                style,
                cx,
            ))
            .child(self.media_button(
                MediaAction::Next,
                Symbol::MediaNext,
                player,
                button,
                button_x + 2. * step,
                button_y,
                style,
                cx,
            ))
    }

    fn overview(&self, state: &Snapshot, style: PopupStyle, cx: &mut Context<Self>) -> Div {
        let (wifi, ethernet, bluetooth) = connections(state);
        let count = connection_cards(state);
        let width = connectivity_width(count);
        let appearance = ready_appearance(state);
        let mut cards = vec![];
        if let Availability::Ready(n) = &state.network {
            if wifi {
                let checked = n.wifi == Some(true) && n.hardware_wifi != Some(false);
                let name = n.choices.iter().find(|x| x.active).map(|x| x.name.clone());
                let status = if checked {
                    name.unwrap_or_else(|| "On".into())
                } else {
                    "Off".into()
                };
                let action = n
                    .wifi
                    .filter(|_| n.hardware_wifi != Some(false))
                    .map(|enabled| Command::Wifi {
                        owner: n.owner.clone(),
                        enabled: !enabled,
                    });
                let network = if checked {
                    if n.hotspot {
                        NetworkSymbol::Hotspot
                    } else {
                        NetworkSymbol::Signal(n.wireless_signal.unwrap_or(0))
                    }
                } else {
                    NetworkSymbol::Disabled
                };
                cards.push(self.module_card(
                    ControlPage::Network,
                    width,
                    "Wi-Fi",
                    status,
                    Symbol::Network(network),
                    checked,
                    action,
                    style,
                    cx,
                ));
            }
            if ethernet {
                cards.push(
                    self.module_card(
                        ControlPage::Ethernet,
                        width,
                        "Ethernet",
                        if n.wired {
                            "Connected"
                        } else {
                            "Not connected"
                        }
                        .into(),
                        Symbol::Network(NetworkSymbol::Wired),
                        n.wired,
                        None,
                        style,
                        cx,
                    ),
                );
            }
        }
        if bluetooth && let Availability::Ready(b) = &state.bluetooth {
            cards.push(self.module_card(
                ControlPage::Bluetooth,
                width,
                "Bluetooth",
                if b.enabled { "On" } else { "Off" }.into(),
                Symbol::Bluetooth { enabled: b.enabled },
                b.enabled,
                Some(Command::Bluetooth {
                    enabled: !b.enabled,
                }),
                style,
                cx,
            ));
        }
        let mut content = div().flex().flex_col().gap(px(OVERVIEW_GAP));
        // Source two real connection cards are stacked beside the 150x122
        // media tile. Known inactive playback is the genuine disabled source
        // tile; unavailable discovery is not mislabeled "Not Playing".
        if let Availability::Ready(player) = &state.media {
            if count == 2 {
                content = content.child(
                    div()
                        .flex()
                        .gap(px(OVERVIEW_GAP))
                        .child(
                            div()
                                .w(px(OVERVIEW_COLUMN_WIDTH))
                                .flex()
                                .flex_col()
                                .gap(px(OVERVIEW_GAP))
                                .children(cards),
                        )
                        .child(self.media_tile(
                            OVERVIEW_COLUMN_WIDTH,
                            MEDIA_STACK_HEIGHT,
                            player.as_ref(),
                            style,
                            cx,
                        )),
                );
            } else {
                content = content.children(cards).child(self.media_tile(
                    OVERVIEW_INNER_WIDTH,
                    TILE_HEIGHT,
                    player.as_ref(),
                    style,
                    cx,
                ));
            }
        } else {
            let mut cards = cards.into_iter();
            while let Some(first) = cards.next() {
                let mut row = div().flex().gap(px(OVERVIEW_GAP)).child(first);
                if let Some(second) = cards.next() {
                    row = row.child(second);
                }
                content = content.child(row);
            }
        }
        // The original circle grid's real available control retains its
        // 150x56 slot. No DND/privacy controls until their owners exist.
        if let Some(appearance) = appearance {
            content = content.child(self.dark_mode_card(appearance, style, cx));
        }
        if let Availability::Ready(b) = &state.brightness
            && !b.displays.is_empty()
        {
            if b.displays.len() == 1 {
                let d = &b.displays[0];
                let level = self.level(
                    Some(LevelTarget::Brightness {
                        owner: b.owner.clone(),
                        id: d.id.clone(),
                    }),
                    d.percent as u16,
                    Symbol::Brightness,
                    style,
                    cx,
                );
                content = content.child(self.slider_card(
                    ControlPage::Brightness,
                    "Display",
                    d.id.clone(),
                    level,
                    style,
                    cx,
                ));
            } else {
                // Never invent an average or drive all physical displays
                // implicitly: the detail contains one real slider per output.
                content = content.child(self.module_card(
                    ControlPage::Brightness,
                    OVERVIEW_INNER_WIDTH,
                    "Display",
                    format!("{} displays", b.displays.len()),
                    Symbol::Brightness,
                    false,
                    None,
                    style,
                    cx,
                ));
            }
        }
        if let Availability::Ready(a) = &state.audio {
            #[cfg(feature = "audio")]
            let target = a.writable.then(|| LevelTarget::Volume {
                generation: a.generation,
                id: a.id,
                serial: a.serial.clone(),
            });
            #[cfg(not(feature = "audio"))]
            let target = None;
            let level = self.level(
                target,
                a.percent,
                volume_symbol(a.percent, a.muted),
                style,
                cx,
            );
            content = content.child(self.slider_card(
                ControlPage::Sound,
                "Sound",
                if a.muted {
                    "Muted".into()
                } else {
                    format!("{}%", a.percent)
                },
                level,
                style,
                cx,
            ));
        }
        if !wifi
            && !ethernet
            && !bluetooth
            && appearance.is_none()
            && !matches!(state.media, Availability::Ready(_))
            && !matches!(&state.brightness,Availability::Ready(b) if !b.displays.is_empty())
            && !matches!(&state.audio, Availability::Ready(_))
        {
            content = content.child(
                div()
                    .text_color(rgb(style.secondary))
                    .p(px(12.))
                    .child("No control services available"),
            );
        }
        content
    }
    fn switch(
        &self,
        id: &'static str,
        enabled: bool,
        command: Option<Command>,
        style: PopupStyle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let switch = div()
            .w(px(38.))
            .h(px(20.))
            .rounded_full()
            .p(px(2.))
            .bg(if enabled {
                rgb(style.accent)
            } else {
                rgba(style.inactive_badge)
            })
            .flex()
            .when(enabled, |s| s.justify_end())
            .items_center()
            .child(div().size(px(16.)).rounded_full().bg(rgb(0xffffff)));
        if let Some(cmd) = command {
            switch
                .id(id)
                .cursor_pointer()
                .on_click(cx.listener(move |s, _, _, cx| s.request(cmd.clone(), cx)))
                .into_any_element()
        } else {
            switch.opacity(0.55).into_any_element()
        }
    }
    #[allow(clippy::too_many_arguments)] // source row model and exact service action
    fn detail_row(
        &self,
        id: String,
        symbol: Option<Symbol>,
        title: String,
        detail: Option<String>,
        active: bool,
        command: Option<Command>,
        style: PopupStyle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = div()
            .flex()
            .flex_1()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .text_size(px(12.))
                    .when(active, |s| s.font_weight(FontWeight::SEMIBOLD))
                    .truncate()
                    .child(title),
            )
            .children(detail.filter(|s| !s.is_empty()).map(|d| {
                div()
                    .text_size(px(10.))
                    .text_color(rgb(style.secondary))
                    .truncate()
                    .child(d)
            }));
        let row = div()
            .h(px(ROW_HEIGHT))
            .px(px(6.))
            .flex()
            .items_center()
            .gap(px(12.))
            .rounded(px(10.))
            .children(symbol.map(|icon| style.badge(icon, active)))
            .child(label);
        if let Some(cmd) = command {
            row.id(id)
                .cursor_pointer()
                .hover(move |s| s.bg(rgba(style.hover)))
                .on_click(cx.listener(move |s, _, _, cx| s.request(cmd.clone(), cx)))
                .into_any_element()
        } else {
            row.into_any_element()
        }
    }
    fn detail(&self, state: &Snapshot, style: PopupStyle, cx: &mut Context<Self>) -> Div {
        let mut content = div().flex().flex_col().gap(px(8.));
        let mut header = div().h(px(HEADER_HEIGHT)).flex().items_center().gap(px(8.));
        if self.root_page == ControlPage::Overview {
            header = header.child(
                div()
                    .id("control-back")
                    .cursor_pointer()
                    .text_size(px(17.))
                    .child("‹")
                    .on_click(cx.listener(|s, _, w, cx| s.go(ControlPage::Overview, w, cx))),
            );
        }
        header = header.child(div().flex_1().text_size(px(14.)).child(self.page.title()));
        if self.page == ControlPage::Network
            && let Availability::Ready(n) = &state.network
            && let Some(on) = n.wifi
        {
            header = header.child(self.switch(
                "wifi-switch",
                on,
                (n.hardware_wifi != Some(false)).then(|| Command::Wifi {
                    owner: n.owner.clone(),
                    enabled: !on,
                }),
                style,
                cx,
            ));
        }
        if self.page == ControlPage::Bluetooth
            && let Availability::Ready(b) = &state.bluetooth
        {
            header = header.child(self.switch(
                "bluetooth-switch",
                b.enabled,
                Some(Command::Bluetooth {
                    enabled: !b.enabled,
                }),
                style,
                cx,
            ));
        }
        if matches!(self.page, ControlPage::Battery)
            && let Availability::Ready(b) = &state.battery
        {
            header = header.child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(style.secondary))
                    .child(format!("{}%", b.percent)),
            );
        }
        content = content.child(header);
        let message = |s: String| {
            div()
                .text_size(px(12.))
                .text_color(rgb(style.secondary))
                .child(s)
        };
        let separator = || div().h(px(1.)).bg(rgba(style.hover));
        match self.page {
            ControlPage::Network => {
                if let Availability::Ready(n) = &state.network {
                    if n.hardware_wifi == Some(false) {
                        content = content.child(message("Wi-Fi hardware disabled".into()));
                    }
                    if n.wifi == Some(true) {
                        content = content.child(separator());
                        if n.hotspot {
                            content = content.child(self.detail_row(
                                "wifi-hotspot".into(),
                                Some(Symbol::Network(NetworkSymbol::Hotspot)),
                                "Hotspot".into(),
                                Some("Active".into()),
                                true,
                                None,
                                style,
                                cx,
                            ));
                        }
                        let owner = n.owner.clone();
                        content = content.child(
                            div()
                                .id("wifi-scan")
                                .text_size(px(12.))
                                .cursor_pointer()
                                .child("Scan Wi-Fi")
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.request(
                                        Command::WifiScan {
                                            owner: owner.clone(),
                                        },
                                        cx,
                                    )
                                })),
                        );
                        let mut rows = div().flex().flex_col().gap(px(ROW_GAP));
                        for choice in n.choices.iter().take(20) {
                            let saved = !choice.profile.is_empty() && choice.profile != "/";
                            let command =
                                (saved && (choice.active || choice.can_activate)).then(|| {
                                    Command::WifiConnection {
                                        owner: n.owner.clone(),
                                        key: choice.key.clone(),
                                        connect: !choice.active,
                                    }
                                });
                            let detail = if !saved {
                                Some("Join in Settings".to_owned())
                            } else if choice.access_point.is_empty() || choice.access_point == "/" {
                                Some("Signal unavailable".into())
                            } else {
                                None
                            };
                            rows = rows.child(self.detail_row(
                                format!("wifi:{}", choice.key),
                                Some(Symbol::Network(NetworkSymbol::Signal(choice.signal))),
                                choice.name.clone(),
                                detail,
                                choice.active,
                                command,
                                style,
                                cx,
                            ));
                        }
                        content = content.child(rows);
                    } else if n.wifi.is_none() {
                        content = content.child(message("No Wi-Fi adapter".into()));
                    }
                } else {
                    content = content.child(message(unavailable(&state.network)));
                }
            }
            ControlPage::Ethernet => {
                if let Availability::Ready(n) = &state.network {
                    let status = if !n.wired_available {
                        "No Ethernet device"
                    } else if n.wired {
                        "Connected"
                    } else {
                        "Not connected"
                    };
                    content = content.child(message(status.into()));
                } else {
                    content = content.child(message(unavailable(&state.network)));
                }
            }
            ControlPage::Bluetooth => {
                if let Availability::Ready(b) = &state.bluetooth {
                    if !b.error.is_empty() {
                        content = content.child(message(b.error.clone()));
                    }
                    if b.enabled {
                        content = content.child(separator());
                        let mut rows = div().flex().flex_col().gap(px(ROW_GAP));
                        for device in &b.paired {
                            let command = (!device.busy).then(|| Command::BluetoothDevice {
                                path: device.path.clone(),
                                connect: !device.connected,
                            });
                            rows = rows.child(self.detail_row(
                                format!("bt:{}", device.path),
                                Some(Symbol::Bluetooth { enabled: true }),
                                device.name.clone(),
                                device.busy.then(|| "Connecting…".into()),
                                device.connected,
                                command,
                                style,
                                cx,
                            ));
                        }
                        content = content.child(rows);
                    }
                } else {
                    content = content.child(message(unavailable(&state.bluetooth)));
                }
            }
            ControlPage::Battery => {
                if let Availability::Ready(b) = &state.battery {
                    // State is the actual UPower enum; no fabricated source or ETA.
                    let charge = match b.state {
                        Some(1) => "Charging",
                        Some(2) => "Discharging",
                        Some(4) => "Fully charged",
                        _ => "Battery status unavailable",
                    };
                    content = content.child(message(charge.into()));
                } else if self.page == ControlPage::Battery {
                    content = content.child(message(unavailable(&state.battery)));
                }
                if let Availability::Ready(p) = &state.power {
                    content = content.child(separator()).child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(12.))
                            .child("Power Mode"),
                    );
                    let mut rows = div().flex().flex_col().gap(px(ROW_GAP));
                    for profile in &p.profiles {
                        let (label, symbol) = match profile.as_str() {
                            "balanced" => (
                                "Balanced",
                                Some(Symbol::PowerProfile(PowerProfile::Balanced)),
                            ),
                            "performance" => (
                                "Performance",
                                Some(Symbol::PowerProfile(PowerProfile::Performance)),
                            ),
                            "power-saver" => (
                                "Power Saver",
                                Some(Symbol::PowerProfile(PowerProfile::PowerSaver)),
                            ),
                            _ => (profile.as_str(), None),
                        };
                        rows = rows.child(self.detail_row(
                            format!("profile:{profile}"),
                            symbol,
                            label.into(),
                            None,
                            profile == &p.active,
                            (profile != &p.active).then(|| Command::PowerProfile {
                                owner: p.owner.clone(),
                                profile: profile.clone(),
                            }),
                            style,
                            cx,
                        ));
                    }
                    content = content.child(rows);
                    if !p.degraded.is_empty() {
                        content = content.child(message(p.degraded.clone()));
                    }
                } else {
                    content = content.child(message(unavailable(&state.power)));
                }
            }
            ControlPage::Brightness => {
                if let Availability::Ready(b) = &state.brightness {
                    if b.displays.is_empty() {
                        content = content.child(message("No adjustable displays".into()));
                    }
                    for d in &b.displays {
                        content = content
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .text_size(px(12.))
                                    .child(d.id.clone())
                                    .child(format!("{}%", d.percent)),
                            )
                            .child(self.level(
                                Some(LevelTarget::Brightness {
                                    owner: b.owner.clone(),
                                    id: d.id.clone(),
                                }),
                                d.percent as u16,
                                Symbol::Brightness,
                                style,
                                cx,
                            ));
                    }
                    for (id, reason) in &b.unavailable {
                        content = content.child(message(format!("{id}: {reason}")));
                    }
                } else {
                    content = content.child(message(unavailable(&state.brightness)));
                }
            }
            ControlPage::Sound => {
                if let Availability::Ready(a) = &state.audio {
                    #[cfg(feature = "audio")]
                    let target = a.writable.then(|| LevelTarget::Volume {
                        generation: a.generation,
                        id: a.id,
                        serial: a.serial.clone(),
                    });
                    #[cfg(not(feature = "audio"))]
                    let target = None;
                    content = content
                        .child(self.level(
                            target,
                            a.percent,
                            volume_symbol(a.percent, a.muted),
                            style,
                            cx,
                        ))
                        .child(separator())
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(12.))
                                .child("Output"),
                        )
                        .child(self.detail_row(
                            "audio-output".into(),
                            Some(volume_symbol(a.percent, a.muted)),
                            a.name.clone(),
                            Some(format!(
                                "{}%{}",
                                a.percent,
                                if a.muted { " · Muted" } else { "" }
                            )),
                            true,
                            None,
                            style,
                            cx,
                        ));
                    #[cfg(feature = "audio")]
                    if a.writable {
                        let cmd = Command::AudioMuted {
                            generation: a.generation,
                            id: a.id,
                            serial: a.serial.clone(),
                            muted: !a.muted,
                        };
                        content = content.child(
                            div()
                                .id("audio-mute")
                                .cursor_pointer()
                                .text_size(px(12.))
                                .child(if a.muted { "Unmute" } else { "Mute" })
                                .on_click(
                                    cx.listener(move |s, _, _, cx| s.request(cmd.clone(), cx)),
                                ),
                        );
                    }
                } else {
                    content = content.child(message(unavailable(&state.audio)));
                }
            }
            ControlPage::Overview => {}
        }
        if let Some((title, page)) = self.page.settings() {
            content = content
                .child(separator())
                .child(self.link(title, page, style, cx));
        }
        content
    }
}
fn volume_symbol(percent: u16, muted: bool) -> Symbol {
    Symbol::Volume(Volume::from_level(percent.min(100) as u8, muted))
}
fn unavailable<T>(state: &Availability<T>) -> String {
    match state {
        Availability::Loading => "Connecting…".into(),
        Availability::Unavailable(e) => e.clone(),
        Availability::Ready(_) => String::new(),
    }
}
impl Render for QuickSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx).snapshot.clone();
        if self.requested_size.is_none() {
            // The first positioner must have a size before layout exists.
            // It is only a seed; actual font/row geometry determines final height.
            self.request_size(self.page.recommended_height(&state), window, cx);
        }
        if self
            .drag
            .as_ref()
            .is_some_and(|d| d.target.current(&state).is_none())
        {
            self.drag.take();
            window.release_pointer();
        }
        let style = PopupStyle::new(self.palette, self.body_color(window, &state), cx);
        let overview = self.page == ControlPage::Overview;
        let content = if overview {
            self.overview(&state, style, cx)
        } else {
            self.detail(&state, style, cx)
        };
        let padding = if overview {
            OVERVIEW_GAP
        } else {
            CONTENT_PADDING
        };
        let page = self.page;
        let requested = self.requested_size;
        let width = self.root_page.width();
        let handle = window.window_handle().downcast::<Self>();
        let error = self
            .error
            .clone()
            .or(state.error.clone())
            .filter(|s| !s.is_empty());
        // Make the full content an intrinsically sized item of the scrolling
        // viewport, including any real error. Never squeeze fixed rows just
        // to satisfy the initial positioner's height estimate.
        let content = div()
            .w_full()
            .flex()
            .flex_col()
            .flex_none()
            .child(content.flex_none())
            .children(error.map(|error| {
                div()
                    .text_size(px(11.))
                    .text_color(rgb(style.secondary))
                    .child(error)
            }));
        // The actual GPUI child bounds include font metrics, wrapped text,
        // gaps and all cards. Reposition outside the layout/entity lease.
        // A stale measurement from another page/model is discarded.
        let measure =
            move |bounds: Vec<Bounds<gpui::Pixels>>, window: &mut Window, cx: &mut App| {
                let (Some(handle), Some(body)) = (handle, bounds.first()) else {
                    return;
                };
                let desired = (f32::from(body.size.height) + 2. * padding).ceil();
                if !desired.is_finite()
                    || desired <= 0.
                    || requested == Some((width, fit_popup_height(window, cx, desired)))
                {
                    return;
                }
                let state = state.clone();
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |view, window, cx| {
                        if view.page == page && view.state.read(cx).snapshot == state {
                            view.request_size(desired, window, cx);
                        }
                    });
                });
            };
        // GPUI's tracked-scroll parent already records its children's bounds;
        // attach the separate measurement listener to an intrinsic child
        // wrapper so both mechanisms work on the same real layout.
        let content = div()
            .w_full()
            .flex()
            .flex_col()
            .flex_none()
            .on_children_prepainted(measure)
            .child(content);
        // Transparent body only after the exact real native popup material
        // request succeeds; ordinary Wayland uses the source opaque fallback.
        div()
            .size_full()
            .rounded(px(PANEL_RADIUS))
            .overflow_hidden()
            .bg(rgba(style.surface))
            .text_color(rgb(style.ink))
            .flex()
            .flex_col()
            .p(px(padding))
            .when(!overview, |s| s.px(px(DETAIL_PADDING)))
            .child(
                div()
                    .id("controls-scroll")
                    .track_scroll(&self.scroll)
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .child(content),
            )
    }
}

#[cfg(test)]
mod visual_model_tests {
    use super::*;
    #[test]
    fn source_popup_metrics_and_track_limits() {
        assert_eq!(ControlPage::Overview.width(), 330.);
        assert_eq!(ControlPage::Network.width(), 320.);
        assert_eq!(PANEL_RADIUS, 16.);
        assert_eq!(TILE_HEIGHT, 56.);
        assert_eq!(LEVEL_HEIGHT, 22.);
        assert_eq!(level_percent(0., 100., 22., 0), Some(0));
        assert_eq!(level_percent(50., 100., 22., 0), Some(50));
        assert_eq!(level_percent(100., 100., 22., 0), Some(100));
        assert_eq!(level_percent(-20., 100., 22., 1), Some(1));
        assert_eq!(level_percent(5., 22., 22., 0), None);
    }
    #[test]
    fn source_card_columns_and_authoritative_appearance_only() {
        assert_eq!(OVERVIEW_INNER_WIDTH, 310.);
        assert_eq!(connectivity_width(1), 310.);
        assert_eq!(connectivity_width(2), 150.);
        let mut state = Snapshot::default();
        assert_eq!(ControlPage::Overview.recommended_height(&state), 86.);
        assert!(ready_appearance(&state).is_none());
        state.appearance = Availability::Ready(AppearanceState {
            owner: ":1.17".into(),
            dark: false,
            reduce_transparency: false,
            icon_theme: String::new(),
            font_family: String::new(),
        });
        assert!(ready_appearance(&state).is_some());
        assert_eq!(ControlPage::Overview.recommended_height(&state), 76.);
        state.bluetooth = Availability::Ready(lawn_panel::services::Bluetooth {
            enabled: true,
            connected: vec![],
            paired: vec![],
            error: String::new(),
        });
        assert_eq!(connection_cards(&state), 1);
        assert_eq!(ControlPage::Overview.recommended_height(&state), 142.);
        if let Availability::Ready(a) = &mut state.appearance {
            a.owner.clear();
        }
        assert!(ready_appearance(&state).is_none());
        assert_eq!(ControlPage::Overview.recommended_height(&state), 76.);
    }

    #[test]
    fn source_media_dimensions_depend_on_known_playback_and_connections() {
        assert_eq!(MEDIA_STACK_HEIGHT, 122.);
        assert_eq!(media_connectivity_heights(2, true), vec![122.]);
        assert_eq!(media_connectivity_heights(1, true), vec![56., 56.]);
        assert_eq!(media_connectivity_heights(0, true), vec![56.]);
        assert_eq!(media_connectivity_heights(2, false), vec![56.]);
        let mut state = Snapshot::default();
        assert_eq!(ControlPage::Overview.recommended_height(&state), 86.);
        state.media = Availability::Ready(None);
        assert_eq!(ControlPage::Overview.recommended_height(&state), 76.);
        state.bluetooth = Availability::Ready(lawn_panel::services::Bluetooth {
            enabled: true,
            connected: vec![],
            paired: vec![],
            error: String::new(),
        });
        assert_eq!(ControlPage::Overview.recommended_height(&state), 142.);
    }

    #[test]
    fn source_glass_needs_real_appearance_and_applied_exact_material() {
        let mut state = Snapshot::default();
        let unknown = PopupMaterial::for_state(Palette::Dark, &state);
        assert_eq!(unknown.requested, None);
        assert_eq!(unknown.surface(Some(popup_glass(true))), 0x242529ff);
        state.appearance = Availability::Ready(AppearanceState {
            owner: ":1.17".into(),
            dark: false,
            reduce_transparency: false,
            icon_theme: String::new(),
            font_family: String::new(),
        });
        let light = PopupMaterial::for_state(Palette::Light, &state);
        assert_eq!(light.requested, Some(popup_glass(false)));
        assert_eq!(light.surface(None), 0xfafafcff);
        assert_eq!(light.surface(Some(popup_glass(true))), 0xfafafcff);
        assert_eq!(light.surface(light.requested), 0x00000000);
        let dark = PopupMaterial::for_state(Palette::Dark, &state);
        assert_eq!(dark.requested, Some(popup_glass(true)));
        assert_eq!(dark.surface(None), 0x242529ff);
        if let Availability::Ready(a) = &mut state.appearance {
            a.reduce_transparency = true;
        }
        let reduced = PopupMaterial::for_state(Palette::Dark, &state);
        assert_eq!(reduced.requested, None);
        assert_eq!(reduced.surface(dark.requested), 0x242529ff);
    }

    #[test]
    fn brightness_drag_revalidates_exact_display_owner() {
        use lawn_panel::services::{Brightness, DisplayBrightness};
        let mut state = Snapshot::default();
        let target = LevelTarget::Brightness {
            owner: ":1.2".into(),
            id: "DP-1".into(),
        };
        state.brightness = Availability::Ready(Brightness {
            owner: ":1.2".into(),
            displays: vec![DisplayBrightness {
                id: "DP-1".into(),
                percent: 40,
            }],
            unavailable: vec![],
        });
        assert!(matches!(
            target.command(&state, 60),
            Some(Command::Brightness { percent: 60, .. })
        ));
        if let Availability::Ready(b) = &mut state.brightness {
            b.owner = ":1.3".into();
        }
        assert!(target.command(&state, 60).is_none());
    }
    #[cfg(feature = "audio")]
    #[test]
    fn volume_drag_revalidates_exact_sink_generation_and_serial() {
        use lawn_panel::services::Audio;
        let mut state = Snapshot {
            audio: Availability::Ready(Audio {
                generation: 2,
                id: 5,
                serial: "11".into(),
                name: "fixture".into(),
                percent: 40,
                muted: false,
                writable: true,
            }),
            ..Default::default()
        };
        let target = LevelTarget::Volume {
            generation: 2,
            id: 5,
            serial: "11".into(),
        };
        assert!(matches!(
            target.command(&state, 70),
            Some(Command::AudioVolume { percent: 70, .. })
        ));
        if let Availability::Ready(a) = &mut state.audio {
            a.serial = "12".into();
        }
        assert!(target.command(&state, 70).is_none());
    }
}

#[cfg(all(test, feature = "visual-capture", not(feature = "tray")))]
mod popup_layout_tests {
    use super::*;
    use gpui::{AppContext, HeadlessAppContext};
    use lawn_panel::services::{
        Audio, Battery, Bluetooth, BluetoothDevice, Brightness, DisplayBrightness, Network,
        NetworkChoice, Power,
    };
    use lawn_toolkit::ui::theme::Theme;
    use std::sync::Arc;

    fn fixture(rows: usize) -> Snapshot {
        Snapshot {
            appearance: Availability::Ready(AppearanceState {
                owner: ":1.10".into(),
                dark: false,
                reduce_transparency: true,
                icon_theme: String::new(),
                font_family: "Noto Sans".into(),
            }),
            network: Availability::Ready(Network {
                owner: ":1.11".into(),
                wifi: Some(true),
                hardware_wifi: Some(true),
                wired_available: true,
                wired: true,
                hotspot: false,
                wireless_signal: Some(80),
                active: vec![],
                choices: (0..rows)
                    .map(|i| NetworkChoice {
                        key: format!("network-{i}"),
                        name: format!("Wi-Fi network {i}"),
                        signal: 75,
                        profile: format!("/profile/{i}"),
                        device: "/device".into(),
                        access_point: format!("/access/{i}"),
                        active: i == 0,
                        can_activate: true,
                    })
                    .collect(),
            }),
            bluetooth: Availability::Ready(Bluetooth {
                enabled: true,
                connected: vec![],
                paired: (0..rows)
                    .map(|i| BluetoothDevice {
                        path: format!("/device/{i}"),
                        name: format!("Device {i}"),
                        connected: i == 0,
                        busy: false,
                    })
                    .collect(),
                error: String::new(),
            }),
            brightness: Availability::Ready(Brightness {
                owner: ":1.12".into(),
                displays: vec![DisplayBrightness {
                    id: "eDP-1".into(),
                    percent: 50,
                }],
                unavailable: vec![],
            }),
            audio: Availability::Ready(Audio {
                name: "Built-in Audio".into(),
                percent: 52,
                ..Default::default()
            }),
            battery: Availability::Ready(Battery {
                percent: 70,
                state: Some(2),
                on_battery: Some(true),
            }),
            power: Availability::Ready(Power {
                owner: ":1.13".into(),
                active: "balanced".into(),
                profiles: vec![
                    "balanced".into(),
                    "power-saver".into(),
                    "performance".into(),
                ],
                degraded: String::new(),
            }),
            media: Availability::Ready(None),
            ..Default::default()
        }
    }

    #[test]
    fn actual_control_popup_content_fits_uncapped_size() {
        let mut failures = Vec::new();
        for scale in [1., 1.5, 2.] {
            for page in [
                ControlPage::Overview,
                ControlPage::Network,
                ControlPage::Ethernet,
                ControlPage::Bluetooth,
                ControlPage::Sound,
                ControlPage::Battery,
                ControlPage::Brightness,
            ] {
                let snapshot = fixture(3);
                let h = page.recommended_height(&snapshot);
                let mut app = HeadlessAppContext::with_platform(
                    gpui_platform::current_text_system(),
                    Arc::new(()),
                    gpui_platform::current_headless_renderer,
                );
                app.update(|app| {
                    lawn_toolkit::ui::init(app);
                    let mut theme = Theme::light();
                    theme.font_family = "Noto Sans".into();
                    Theme::set_current(theme, app);
                });
                let handle = app
                    .open_window(size(px(page.width()), px(h)), move |_, app| {
                        let state = app.new(|_| LiveState {
                            snapshot,
                            services: Services::visual_fixture(),
                            _updates: Task::ready(()),
                        });
                        app.new(|cx| QuickSettings::for_page(state, Palette::Light, page, cx))
                    })
                    .unwrap();
                app.simulate_window_scale_factor_change(handle.into(), scale);
                for _ in 0..4 {
                    app.run_until_parked();
                    app.update_window(handle.into(), |_, w, cx| {
                        w.draw(cx).clear(cx);
                    })
                    .unwrap();
                }
                app.run_until_parked();
                let (viewport, bounds, item, max) = app.update(|app| {
                    handle
                        .update(app, |view, w, _| {
                            (
                                w.viewport_size(),
                                view.scroll.bounds(),
                                view.scroll.bounds_for_item(0),
                                view.scroll.max_offset(),
                            )
                        })
                        .unwrap()
                });
                eprintln!(
                    "{page:?} @{scale}: requested {h}, viewport {viewport:?}, scroll {bounds:?}, content {item:?}, max {max:?}"
                );
                if f32::from(max.y).abs() > 0.01 {
                    failures.push(format!("{page:?}@{scale}: overflow {:?}", max.y));
                }
                let actual = app.capture_screenshot(handle.into()).unwrap();
                if let Some(dir) = std::env::var_os("LAWN_POPUP_LAYOUT_CAPTURES") {
                    actual
                        .save(std::path::PathBuf::from(dir).join(format!("{page:?}-{scale}.png")))
                        .unwrap();
                }
            }
        }
        assert!(
            failures.is_empty(),
            "content clipped despite normal preferred size: {failures:?}"
        );
    }
    #[test]
    fn actual_constrained_list_scrolls_to_bottom_and_resizes_when_model_changes() {
        use gpui::{PlatformInput, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase};
        for scale in [1., 1.5, 2.] {
            let mut app = HeadlessAppContext::with_platform(
                gpui_platform::current_text_system(),
                Arc::new(()),
                gpui_platform::current_headless_renderer,
            );
            app.update(|app| {
                lawn_toolkit::ui::init(app);
                let mut theme = Theme::light();
                theme.font_family = "Noto Sans".into();
                Theme::set_current(theme, app);
            });
            let handle = app
                .open_window(size(px(320.), px(560.)), |_, app| {
                    let state = app.new(|_| LiveState {
                        snapshot: fixture(20),
                        services: Services::visual_fixture(),
                        _updates: Task::ready(()),
                    });
                    app.new(|cx| {
                        QuickSettings::for_page(state, Palette::Light, ControlPage::Network, cx)
                    })
                })
                .unwrap();
            app.simulate_window_scale_factor_change(handle.into(), scale);
            let settle = |app: &mut HeadlessAppContext| {
                for _ in 0..4 {
                    app.run_until_parked();
                    app.update_window(handle.into(), |_, w, cx| {
                        w.draw(cx).clear(cx);
                    })
                    .unwrap();
                }
                app.run_until_parked();
            };
            settle(&mut app);
            // Simulate a genuinely smaller compositor-configured drawable.
            // The preferred content request remains unchanged: layout must
            // respect the configured extent and expose all rows by scrolling.
            app.update_window(handle.into(), |_, w, _| w.resize(size(px(320.), px(220.))))
                .unwrap();
            app.simulate_window_scale_factor_change(handle.into(), scale);
            settle(&mut app);
            let (viewport, max) = app.update(|app| {
                handle
                    .update(app, |v, w, _| (w.viewport_size(), v.scroll.max_offset().y))
                    .unwrap()
            });
            assert_eq!(viewport.height, px(220.));
            assert!(
                max > px(400.),
                "long list must actually scroll, max={max:?}"
            );
            app.update_window(handle.into(), |_, window, cx| {
                window.dispatch_event(
                    PlatformInput::Scroll(ScrollEvent {
                        position: point(px(160.), px(120.)),
                        delta: ScrollDelta::Pixels(point(px(0.), -max - px(100.))),
                        modifiers: Default::default(),
                        touch_phase: TouchPhase::Moved,
                        source: ScrollSource::Pointer,
                    }),
                    cx,
                );
            })
            .unwrap();
            settle(&mut app);
            let (offset, max) = app.update(|app| {
                handle
                    .update(app, |v, _, _| {
                        (v.scroll.offset().y, v.scroll.max_offset().y)
                    })
                    .unwrap()
            });
            assert!(
                (offset + max).abs() <= px(1.),
                "scroll did not reach bottom: {offset:?} / {max:?}"
            );
            let actual = app.capture_screenshot(handle.into()).unwrap();
            if let Some(dir) = std::env::var_os("LAWN_POPUP_LAYOUT_CAPTURES") {
                actual
                    .save(
                        std::path::PathBuf::from(dir)
                            .join(format!("Network-long-bottom-{scale}.png")),
                    )
                    .unwrap();
            }
            app.update(|app| {
                handle
                    .update(app, |view, _, cx| {
                        view.state.update(cx, |state, cx| {
                            state.snapshot = fixture(2);
                            cx.notify();
                        });
                    })
                    .unwrap()
            });
            settle(&mut app);
            let (viewport, max, offset) = app.update(|app| {
                handle
                    .update(app, |v, w, _| {
                        (
                            w.viewport_size(),
                            v.scroll.max_offset().y,
                            v.scroll.offset().y,
                        )
                    })
                    .unwrap()
            });
            assert!(
                viewport.height < px(260.),
                "model shrink did not resize: {viewport:?}"
            );
            assert_eq!(max, px(0.));
            assert_eq!(offset, px(0.));
        }
    }
}

// SPDX-License-Identifier: MIT
//! Pointer-only upper-panel controls, backed by shared Framework snapshots.
use gpui::{
    App, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Subscription, Task, Window, div, px, rgb,
};
#[cfg(feature = "tray")]
use lawn_panel::tray;
use lawn_panel::{
    Palette,
    services::{Availability, Command, Services, Snapshot},
    settings::{self, Page},
};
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
    if let Availability::Ready(a) = &snapshot.appearance
        && !a.icon_theme.is_empty()
    {
        theme.icon_theme = a.icon_theme.clone();
    }
    if Theme::current(cx) != &theme {
        Theme::set_current(theme, cx);
    }
}
pub fn compact_labels(state: &Snapshot) -> String {
    let wifi = match &state.network {
        Availability::Ready(n) if n.wifi == Some(true) => "Wi-Fi on",
        Availability::Ready(n) if n.wifi == Some(false) => "Wi-Fi off",
        _ => "Network —",
    };
    let bt = match &state.bluetooth {
        Availability::Ready(b) if b.enabled => "BT on",
        Availability::Ready(_) => "BT off",
        _ => "BT —",
    };
    let battery = match &state.battery {
        Availability::Ready(b) => format!("{}%", b.percent),
        Availability::Loading => "Battery …".into(),
        Availability::Unavailable(_) => "Battery —".into(),
    };
    let audio = match &state.audio {
        Availability::Ready(a) if a.muted => "Muted".into(),
        Availability::Ready(a) => format!("Vol {}%", a.percent),
        _ => "Sound —".into(),
    };
    format!("{audio} · {wifi} · {bt} · {battery}")
}
pub struct QuickSettings {
    state: Entity<LiveState>,
    palette: Palette,
    settings_available: bool,
    error: Option<String>,
    _observe: Subscription,
}
impl QuickSettings {
    pub fn new(state: Entity<LiveState>, palette: Palette, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&state, |_, _, cx| cx.notify());
        Self {
            state,
            palette,
            settings_available: settings::installed(),
            error: None,
            _observe: observe,
        }
    }
    fn request(&mut self, cmd: Command, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| s.request(cmd, cx))
    }
    fn settings(&mut self, page: Page, cx: &mut Context<Self>) {
        self.error = settings::launch(page).err().map(|e| e.to_string());
        cx.notify();
    }
    pub fn set_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        if self.palette != palette {
            self.palette = palette;
            cx.notify();
        }
    }
}
fn unavailable<T>(state: &Availability<T>) -> String {
    match state {
        Availability::Loading => "Connecting…".into(),
        Availability::Unavailable(e) => e.clone(),
        Availability::Ready(_) => String::new(),
    }
}
impl Render for QuickSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx).snapshot.clone();
        let colors = self.palette.colors();
        let row = |title: &str, value: String| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .p(px(8.))
                .rounded(px(8.))
                .bg(rgb(colors.hover))
                .child(div().text_size(px(14.)).child(title.to_owned()))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(colors.secondary))
                        .child(value),
                )
        };
        let mut rows = Vec::new();
        let network = if let Availability::Ready(n) = &state.network {
            let text = if n.active.is_empty() {
                "No active connection".into()
            } else {
                n.active.join(", ")
            };
            let mut r = row("Network", text);
            if let Some(enabled) = n.wifi {
                let owner = n.owner.clone();
                r = r.child(
                    div()
                        .id("wifi-toggle")
                        .cursor_pointer()
                        .p(px(5.))
                        .child(if enabled {
                            "Turn Wi-Fi off"
                        } else {
                            "Turn Wi-Fi on"
                        })
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.request(
                                Command::Wifi {
                                    owner: owner.clone(),
                                    enabled: !enabled,
                                },
                                cx,
                            )
                        })),
                );
            }
            if n.wifi == Some(true) {
                let owner = n.owner.clone();
                r = r.child(
                    div()
                        .id("wifi-scan")
                        .cursor_pointer()
                        .p(px(5.))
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
                for choice in n.choices.iter().take(20) {
                    let mut entry = div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .gap(px(5.))
                        .child(
                            if choice.access_point.is_empty() || choice.access_point == "/" {
                                format!("{} · signal unavailable", choice.name)
                            } else {
                                format!("{} · {}%", choice.name, choice.signal)
                            },
                        );
                    let saved = !choice.profile.is_empty() && choice.profile != "/";
                    if saved && (choice.active || choice.can_activate) {
                        let owner = n.owner.clone();
                        let key = choice.key.clone();
                        let connect = !choice.active;
                        entry = entry.child(
                            div()
                                .id(format!("wifi:{key}"))
                                .cursor_pointer()
                                .text_size(px(12.))
                                .child(if connect { "Connect" } else { "Disconnect" })
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.request(
                                        Command::WifiConnection {
                                            owner: owner.clone(),
                                            key: key.clone(),
                                            connect,
                                        },
                                        cx,
                                    )
                                })),
                        );
                    } else if !saved {
                        entry = entry.child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(colors.secondary))
                                .child("Join in Settings"),
                        );
                    }
                    r = r.child(entry);
                }
            }
            r
        } else {
            row("Network", unavailable(&state.network))
        };
        rows.push(network);
        let bluetooth = if let Availability::Ready(b) = &state.bluetooth {
            let text = if !b.error.is_empty() {
                b.error.clone()
            } else if b.connected.is_empty() {
                "No connected devices".into()
            } else {
                b.connected.join(", ")
            };
            let enabled = b.enabled;
            let mut r = row("Bluetooth", text).child(
                div()
                    .id("bluetooth-toggle")
                    .cursor_pointer()
                    .p(px(5.))
                    .child(if enabled {
                        "Turn Bluetooth off"
                    } else {
                        "Turn Bluetooth on"
                    })
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.request(Command::Bluetooth { enabled: !enabled }, cx)
                    })),
            );
            for device in &b.paired {
                let path = device.path.clone();
                let connect = !device.connected;
                let mut entry = div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .gap(px(5.))
                    .child(device.name.clone());
                if device.busy {
                    entry = entry.child("Busy…");
                } else {
                    entry = entry.child(
                        div()
                            .id(format!("bt:{path}"))
                            .cursor_pointer()
                            .text_size(px(12.))
                            .child(if connect { "Connect" } else { "Disconnect" })
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.request(
                                    Command::BluetoothDevice {
                                        path: path.clone(),
                                        connect,
                                    },
                                    cx,
                                )
                            })),
                    );
                }
                r = r.child(entry);
            }
            r
        } else {
            row("Bluetooth", unavailable(&state.bluetooth))
        };
        rows.push(bluetooth);
        let battery = if let Availability::Ready(b) = &state.battery {
            let charge = match b.state {
                Some(1) => "charging",
                Some(2) => "discharging",
                Some(4) => "fully charged",
                _ => "state unavailable",
            };
            format!("{}% · {charge}", b.percent)
        } else {
            unavailable(&state.battery)
        };
        rows.push(row("Battery", battery));
        let power = if let Availability::Ready(p) = &state.power {
            let mut text = format!("{} · {}", p.active, p.profiles.join(", "));
            if !p.degraded.is_empty() {
                text.push_str(&format!(" · {}", p.degraded))
            };
            text
        } else {
            unavailable(&state.power)
        };
        let mut power_row = row("Power profile", power);
        if let Availability::Ready(p) = &state.power {
            for profile in &p.profiles {
                if profile == &p.active {
                    continue;
                }
                let owner = p.owner.clone();
                let profile = profile.clone();
                power_row = power_row.child(
                    div()
                        .id(format!("profile:{profile}"))
                        .cursor_pointer()
                        .p(px(5.))
                        .child(profile.clone())
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.request(
                                Command::PowerProfile {
                                    owner: owner.clone(),
                                    profile: profile.clone(),
                                },
                                cx,
                            )
                        })),
                );
            }
        }
        rows.push(power_row);
        let mut brightness = row(
            "Brightness",
            if let Availability::Ready(b) = &state.brightness {
                if b.displays.is_empty() {
                    "No adjustable displays".into()
                } else {
                    "Per-display controls".into()
                }
            } else {
                unavailable(&state.brightness)
            },
        );
        if let Availability::Ready(b) = &state.brightness {
            for (id, reason) in &b.unavailable {
                brightness = brightness.child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(colors.secondary))
                        .child(format!("{id}: {reason}")),
                );
            }
            for d in &b.displays {
                let mut control = div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(5.))
                    .child(format!("{} · {}%", d.id, d.percent));
                for (label, percent) in [
                    ("−", d.percent.saturating_sub(10)),
                    ("+", d.percent.saturating_add(10).min(100)),
                ] {
                    let (owner, id) = (b.owner.clone(), d.id.clone());
                    let key = format!("bright:{id}:{label}");
                    control = control.child(
                        div()
                            .id(key)
                            .cursor_pointer()
                            .p(px(6.))
                            .child(label)
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.request(
                                    Command::Brightness {
                                        owner: owner.clone(),
                                        id: id.clone(),
                                        percent,
                                    },
                                    cx,
                                )
                            })),
                    );
                }
                brightness = brightness.child(control);
            }
        }
        rows.push(brightness);
        #[allow(unused_mut)] // Mutated only when native audio controls are compiled.
        let mut sound = row(
            "Sound",
            if let Availability::Ready(a) = &state.audio {
                format!(
                    "{} · {}%{}",
                    a.name,
                    a.percent,
                    if a.muted { " · muted" } else { "" }
                )
            } else {
                unavailable(&state.audio)
            },
        );
        #[cfg(feature = "audio")]
        if let Availability::Ready(a) = &state.audio
            && a.writable
        {
            let (generation, id, serial, muted) = (a.generation, a.id, a.serial.clone(), a.muted);
            sound = sound.child(
                div()
                    .id("mute")
                    .cursor_pointer()
                    .p(px(5.))
                    .child(if muted { "Unmute" } else { "Mute" })
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.request(
                            Command::AudioMuted {
                                generation,
                                id,
                                serial: serial.clone(),
                                muted: !muted,
                            },
                            cx,
                        )
                    })),
            );
            let mut buttons = div().flex().gap(px(12.));
            let mut steps = Vec::new();
            if a.percent > 0 {
                steps.push(("−", a.percent.saturating_sub(10).min(150)));
            }
            if a.percent < 100 {
                steps.push(("+", a.percent.saturating_add(10).min(100)));
            }
            for (label, percent) in steps {
                let serial = a.serial.clone();
                buttons = buttons.child(
                    div()
                        .id(format!("vol:{label}"))
                        .cursor_pointer()
                        .p(px(5.))
                        .child(label)
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.request(
                                Command::AudioVolume {
                                    generation,
                                    id,
                                    serial: serial.clone(),
                                    percent,
                                },
                                cx,
                            )
                        })),
                );
            }
            sound = sound.child(buttons);
        }
        rows.push(sound);
        rows.push(row(
            "Keyboard layout",
            "Active layout requires the compositor".into(),
        ));
        let mut links = div().flex().flex_col().gap(px(4.));
        for (title, page) in [
            ("Sound", Page::Sound),
            ("Wi-Fi", Page::Wlan),
            ("Ethernet", Page::Ethernet),
            ("Bluetooth", Page::Bluetooth),
            ("Battery", Page::Battery),
            ("Power", Page::Power),
            ("Display", Page::Display),
            ("Keyboard", Page::Keyboard),
            ("Date & time", Page::DateTime),
            ("Appearance", Page::Appearance),
        ] {
            let mut button = div()
                .id(format!("settings:{}", page.module()))
                .p(px(6.))
                .rounded(px(4.))
                .child(format!("{title} settings"));
            if self.settings_available {
                button = button
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(colors.hover)))
                    .on_click(cx.listener(move |s, _, _, cx| s.settings(page, cx)))
            } else {
                button = button.text_color(rgb(colors.secondary));
            }
            links = links.child(button);
        }
        div()
            .size_full()
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .bg(rgb(colors.background))
            .text_color(rgb(colors.foreground))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child("Control Center")
                    .child(
                        div()
                            .id("close-controls")
                            .cursor_pointer()
                            .child("Close")
                            .on_click(cx.listener(|_, _, w, _| w.remove_window())),
                    ),
            )
            .child(
                div()
                    .id("controls-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .children(rows)
                    .child(div().child(if self.settings_available {
                        "Settings"
                    } else {
                        "Settings application unavailable"
                    }))
                    .child(links),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(colors.secondary))
                    .child(self.error.clone().or(state.error).unwrap_or_default()),
            )
    }
}
#[cfg(feature = "tray")]
pub struct TrayMenuView {
    state: Entity<LiveState>,
    item: tray::ItemId,
    palette: Palette,
    _observe: Subscription,
    _release: Subscription,
}
#[cfg(feature = "tray")]
impl TrayMenuView {
    pub fn new(
        state: Entity<LiveState>,
        item: tray::ItemId,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> Self {
        let observe = cx.observe(&state, |_, _, cx| cx.notify());
        let release = cx.on_release(|view, cx| {
            view.state.update(cx, |s, cx| {
                if s.tray.menu.as_ref().is_some_and(|m| m.item == view.item) {
                    s.tray_request(tray::Command::CloseMenu, cx);
                }
            });
        });
        Self {
            state,
            item,
            palette,
            _observe: observe,
            _release: release,
        }
    }
    pub fn set_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        if self.palette != palette {
            self.palette = palette;
            cx.notify();
        }
    }
}
#[cfg(feature = "tray")]
impl Render for TrayMenuView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.palette.colors();
        let state = self.state.read(cx);
        let menu = state
            .tray
            .menu
            .as_ref()
            .filter(|m| m.item == self.item)
            .cloned();
        let error = state.tray.error.clone();
        let exists = state.tray.items.iter().any(|i| i.id == self.item);
        let mut list = div()
            .id("tray-menu-list")
            .flex_1()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(3.));
        fn flatten(
            entries: &[tray::MenuEntry],
            depth: usize,
            out: &mut Vec<(tray::MenuEntry, usize)>,
        ) {
            for e in entries.iter().filter(|e| e.visible) {
                out.push((e.clone(), depth));
                flatten(&e.children, depth + 1, out);
            }
        }
        if let Some(menu) = menu {
            let mut flat = vec![];
            flatten(&menu.entries, 0, &mut flat);
            for (e, depth) in flat {
                if e.separator {
                    list = list.child(div().h(px(1.)).bg(rgb(colors.secondary)));
                    continue;
                }
                let prefix = if e.toggle_state == Some(1) {
                    "✓ "
                } else {
                    ""
                };
                let mut row = div()
                    .id(format!("menu-item:{}", e.id))
                    .pl(px((depth.min(12) * 12 + 6) as f32))
                    .py(px(4.))
                    .child(format!("{prefix}{}", e.label));
                if e.enabled && e.children.is_empty() {
                    let (id, item_id) = (self.item.clone(), e.id);
                    row = row
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(colors.hover)))
                        .on_click(cx.listener(move |s, _, window, cx| {
                            s.state.update(cx, |state, cx| {
                                state.tray_request(
                                    tray::Command::MenuEvent {
                                        id: id.clone(),
                                        item_id,
                                    },
                                    cx,
                                )
                            });
                            window.remove_window();
                        }))
                } else {
                    row = row.text_color(rgb(colors.secondary));
                }
                list = list.child(row);
            }
        } else {
            list = list.child(if !exists {
                "Status item disconnected".into()
            } else {
                error.clone().unwrap_or_else(|| "Loading menu…".into())
            });
        }
        div()
            .size_full()
            .p(px(8.))
            .bg(rgb(colors.background))
            .text_color(rgb(colors.foreground))
            .flex()
            .flex_col()
            .child(
                div().flex().justify_between().child("Status menu").child(
                    div()
                        .id("close-tray-menu")
                        .cursor_pointer()
                        .child("Close")
                        .on_click(cx.listener(|_, _, w, _| w.remove_window())),
                ),
            )
            .child(list)
    }
}

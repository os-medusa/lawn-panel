// SPDX-License-Identifier: MIT
//! Consumer-only, same-connection protocols supplied by the Lawn compositor.
//! Neither discovering a namespace nor opening a second connection grants
//! authority. Snapshots are replaced only at protocol transaction boundaries.
#![cfg_attr(
    not(any(feature = "native-protocols", test)),
    allow(dead_code, unused_imports)
)]

use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
    protocol::{
        wl_callback::{self, WlCallback},
        wl_registry::{self, WlRegistry},
        wl_surface::WlSurface,
    },
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::ZwlrLayerSurfaceV1;

macro_rules! client_protocol {
    ($module:ident, $xml:literal) => {
        #[allow(
            dead_code,
            non_upper_case_globals,
            non_camel_case_types,
            non_snake_case,
            unused_imports,
            unused_variables,
            unused_unsafe,
            missing_docs,
            clippy::all
        )]
        mod $module {
            use wayland_client;
            use wayland_client::protocol::*;
            pub mod __interfaces {
                use wayland_client::protocol::__interfaces::*;
                wayland_scanner::generate_interfaces!($xml);
            }
            use self::__interfaces::*;
            wayland_scanner::generate_client_code!($xml);
        }
    };
}
client_protocol!(menu_wire, "protocols/cutefish-global-menu-v1.xml");
client_protocol!(
    appearance_wire,
    "protocols/cutefish-panel-appearance-v1.xml"
);
client_protocol!(overview_wire, "protocols/lawn-layer-overview-v1.xml");
#[allow(
    dead_code,
    non_upper_case_globals,
    non_camel_case_types,
    non_snake_case,
    unused_imports,
    unused_variables,
    unused_unsafe,
    missing_docs,
    clippy::all
)]
mod status_wire {
    use wayland_client;
    use wayland_client::protocol::*;
    use wayland_protocols_wlr::layer_shell::v1::client::*;
    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        use wayland_protocols_wlr::layer_shell::v1::client::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/lawn-status-host-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("protocols/lawn-status-host-v1.xml");
}

use appearance_wire::cutefish_panel_appearance_v1 as appearance;
use menu_wire::cutefish_global_menu_v1 as menu;
use overview_wire::lawn_layer_overview_manager_v1 as overview;
use status_wire::{lawn_status_host_manager_v1 as status_manager, lawn_status_host_v1 as status};

#[cfg(all(feature = "native-protocols", feature = "desktop"))]
#[path = "popup_glass_wire.rs"]
mod popup_glass_wire;
// Reuse the exact pinned Toolkit schema directly. Enabling its borrowed
// extension adapter would also raise the minimum libwayland runtime to 1.23,
// unnecessarily breaking ordinary previews. No second XML or new dependency.
#[cfg(all(feature = "native-protocols", feature = "desktop"))]
client_protocol!(
    popup_blur_wire,
    "deps/lawn-toolkit/protocols/cutefish-surface-blur-v1.xml"
);
#[cfg(all(feature = "native-protocols", feature = "desktop"))]
use popup_blur_wire::cutefish_surface_blur_v1::CutefishSurfaceBlurV1 as Blur;
#[cfg(all(feature = "native-protocols", feature = "desktop"))]
use popup_glass_wire::GlassEffects;
#[cfg(all(feature = "native-protocols", feature = "desktop"))]
pub use popup_glass_wire::PopupGlassSpec;

const MAX_MENU_ITEMS: usize = 512;
const MAX_STRING: usize = 4096;
const MAX_STRINGS: usize = 128 * 1024;
const MAX_DEPTH: usize = 32;
const MAX_STATUS_ITEMS: usize = 4096;
const MAX_OUTPUTS: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub id: i32,
    pub parent: i32,
    pub position: u32,
    pub label: String,
    pub icon_name: String,
    pub shortcut: String,
    pub flags: u32,
    pub role: u32,
    pub toggle: u32,
    pub toggle_state: i32,
}
impl MenuItem {
    pub fn enabled(&self) -> bool {
        self.flags & 1 != 0
    }
    pub fn visible(&self) -> bool {
        self.flags & 2 != 0
    }
    pub fn separator(&self) -> bool {
        self.flags & 4 != 0
    }
    pub fn submenu(&self) -> bool {
        self.flags & 8 != 0
    }
    pub fn children_loaded(&self) -> bool {
        self.flags & 16 != 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuSnapshot {
    pub revision: u32,
    pub title: String,
    pub has_menu: bool,
    pub limited: bool,
    pub items: Vec<MenuItem>,
}
impl MenuSnapshot {
    pub fn item(&self, id: i32) -> Option<&MenuItem> {
        self.items.iter().find(|item| item.id == id)
    }
    pub fn children(&self, parent: i32) -> impl Iterator<Item = &MenuItem> {
        // Builder sorts by (parent, position), preserving compositor order.
        self.items
            .iter()
            .filter(move |item| item.parent == parent && item.visible())
    }
    fn actionable(&self, id: i32, submenu: bool) -> bool {
        if !self.has_menu || self.limited {
            return false;
        }
        let Some(item) = self.item(id) else {
            return false;
        };
        if item.separator() || item.submenu() != submenu {
            return false;
        }
        let mut current = item;
        for _ in 0..MAX_DEPTH {
            if !current.visible() || !current.enabled() || current.separator() {
                return false;
            }
            if current.parent == 0 {
                return true;
            }
            let Some(parent) = self.item(current.parent).filter(|item| item.submenu()) else {
                return false;
            };
            current = parent;
        }
        false
    }
}

struct MenuBuild {
    snapshot: MenuSnapshot,
    bytes: usize,
    valid: bool,
}
impl MenuBuild {
    fn new(revision: u32, title: String, has_menu: u32, limited: u32) -> Self {
        let bytes = title.len();
        Self {
            snapshot: MenuSnapshot {
                revision,
                title,
                has_menu: has_menu != 0,
                limited: limited != 0,
                items: Vec::new(),
            },
            bytes,
            valid: revision != 0 && bytes <= MAX_STRING && has_menu <= 1 && limited <= 1,
        }
    }
    fn push(&mut self, item: MenuItem) {
        if !self.valid {
            return;
        }
        let lengths = [item.label.len(), item.icon_name.len(), item.shortcut.len()];
        self.bytes = self.bytes.saturating_add(lengths.iter().sum());
        self.valid = self.snapshot.has_menu
            && !self.snapshot.limited
            && self.snapshot.items.len() < MAX_MENU_ITEMS
            && item.id != 0
            && item.id != item.parent
            && item.flags & !31 == 0
            && lengths.iter().all(|len| *len <= MAX_STRING)
            && self.bytes <= MAX_STRINGS;
        if self.valid {
            self.snapshot.items.push(item);
        }
    }
    fn finish(mut self, revision: u32) -> Option<MenuSnapshot> {
        if !self.valid || self.snapshot.revision != revision {
            return None;
        }
        let mut ids = BTreeSet::new();
        let mut positions = BTreeSet::new();
        for item in &self.snapshot.items {
            if !ids.insert(item.id) || !positions.insert((item.parent, item.position)) {
                return None;
            }
            let mut current = item;
            let mut reachable = false;
            for _ in 0..MAX_DEPTH {
                if current.parent == 0 {
                    reachable = true;
                    break;
                }
                current = self
                    .snapshot
                    .item(current.parent)
                    .filter(|item| item.submenu())?;
                if current.id == item.id {
                    return None;
                }
            }
            if !reachable {
                return None;
            }
        }
        self.snapshot
            .items
            .sort_by_key(|item| (item.parent, item.position));
        Some(self.snapshot)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Appearance {
    pub output: String,
    pub flags: u32,
    pub fill_argb: u32,
    pub gradient_argb: u32,
}
impl Appearance {
    pub fn light_contents(&self) -> bool {
        self.flags & 1 != 0
    }
    pub fn maximized(&self) -> bool {
        self.flags & 2 != 0
    }
    pub fn fullscreen(&self) -> bool {
        self.flags & 4 != 0
    }
    pub fn blur_allowed(&self) -> bool {
        self.flags & 8 != 0
    }
    pub fn wallpaper_valid(&self) -> bool {
        self.flags & 16 != 0
    }
    pub fn has_gradient(&self) -> bool {
        self.flags & 32 != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusArea {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}
impl StatusArea {
    fn fits(self, width: i32, height: i32) -> bool {
        self.x >= 0
            && self.y >= 0
            && self.width > 0
            && self.height > 0
            && self.x.checked_add(self.width).is_some_and(|x| x <= width)
            && self.y.checked_add(self.height).is_some_and(|y| y <= height)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusItem {
    pub id: u32,
    pub desired_width: i32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub highlighted: bool,
}
impl StatusItem {
    pub fn placed(&self) -> bool {
        self.width > 0 && self.height > 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusSnapshot {
    pub revision: u32,
    pub items: Vec<StatusItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PanelSnapshot {
    pub menu: Option<MenuSnapshot>,
    pub appearance: BTreeMap<String, Appearance>,
    pub status: Option<StatusSnapshot>,
    pub output_name: Option<String>,
    pub activation_requested: Option<(u32, i32)>,
}
impl PanelSnapshot {
    pub fn current_appearance(&self) -> Option<&Appearance> {
        self.appearance.get(self.output_name.as_ref()?)
    }
}

struct Binding<T> {
    name: u32,
    proxy: T,
}

#[derive(Default)]
struct WireState {
    dirty: bool,
    snapshot: PanelSnapshot,
    menu: Option<Binding<menu::CutefishGlobalMenuV1>>,
    menu_build: Option<MenuBuild>,
    menu_received: Option<Instant>,
    appearance: Option<Binding<appearance::CutefishPanelAppearanceV1>>,
    appearance_build: BTreeMap<String, Appearance>,
    appearance_invalid: bool,
    appearance_revision: Option<u64>,
    manager: Option<Binding<status_manager::LawnStatusHostManagerV1>>,
    host: Option<status::LawnStatusHostV1>,
    overview: Option<Binding<overview::LawnLayerOverviewManagerV1>>,
    overview_declared: Option<(ZwlrLayerSurfaceV1, WlSurface)>,
    status_build: Option<StatusSnapshot>,
    status_invalid: bool,
    rebind: Option<WlCallback>,
    #[cfg(all(feature = "native-protocols", feature = "desktop"))]
    glass: GlassEffects,
}

impl WireState {
    fn clear_menu(&mut self) {
        self.dirty |= self.snapshot.menu.is_some() || self.snapshot.activation_requested.is_some();
        self.snapshot.menu = None;
        self.snapshot.activation_requested = None;
        self.menu_build = None;
        self.menu_received = None;
    }
    fn clear_appearance(&mut self) {
        self.dirty |= !self.snapshot.appearance.is_empty();
        self.appearance_build.clear();
        self.appearance_invalid = false;
        self.appearance_revision = None;
        self.snapshot.appearance.clear();
    }
    fn clear_status(&mut self) {
        self.dirty |= self.snapshot.status.is_some();
        self.status_build = None;
        self.status_invalid = false;
        self.snapshot.status = None;
    }
    fn destroy_host(&mut self) {
        if let Some(host) = self.host.take() {
            host.destroy();
        }
        self.clear_status();
    }
    fn destroy_overview(&mut self) {
        self.overview_declared = None;
        if let Some(binding) = self.overview.take() {
            binding.proxy.destroy();
        }
    }

    // Not a mapped-output or appearance authorization operation. This is
    // the policy of the real owned layer role and remains in force if the
    // role temporarily has no buffer. A new manager/role needs one request.
    fn declare_overview(&mut self, configured: Option<(ZwlrLayerSurfaceV1, WlSurface)>) {
        let Some((role, surface)) = configured else {
            return;
        };
        let Some(binding) = &self.overview else {
            return;
        };
        if !role.is_alive() || !surface.is_alive() || !binding.proxy.is_alive() {
            return;
        }
        if self
            .overview_declared
            .as_ref()
            .is_some_and(|(old_role, old_surface)| old_role == &role && old_surface == &surface)
        {
            return;
        }
        binding
            .proxy
            .set_behavior(&surface, overview::Behavior::Hide);
        self.overview_declared = Some((role, surface));
    }

    fn retire(&mut self) {
        #[cfg(all(feature = "native-protocols", feature = "desktop"))]
        self.glass.retire();
        self.destroy_host();
        self.destroy_overview();
        if let Some(binding) = self.manager.take() {
            binding.proxy.destroy();
        }
        if let Some(binding) = self.menu.take() {
            binding.proxy.destroy();
        }
        if let Some(binding) = self.appearance.take() {
            binding.proxy.destroy();
        }
        self.clear_menu();
        self.clear_appearance();
    }
}

impl Dispatch<WlRegistry, ()> for WireState {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if version >= 1 => match interface.as_str() {
                #[cfg(all(feature = "native-protocols", feature = "desktop"))]
                "cutefish_surface_blur_v1" => {
                    state.dirty |= state.glass.bind(registry, name, qh);
                }
                "cutefish_global_menu_v1" if state.menu.is_none() => {
                    state.menu = Some(Binding {
                        name,
                        proxy: registry.bind(name, 1, qh, ()),
                    });
                }
                "cutefish_panel_appearance_v1" if state.appearance.is_none() => {
                    state.appearance = Some(Binding {
                        name,
                        proxy: registry.bind(name, 1, qh, ()),
                    });
                }
                "lawn_layer_overview_manager_v1" if state.overview.is_none() => {
                    state.overview = Some(Binding {
                        name,
                        proxy: registry.bind(name, 1, qh, ()),
                    });
                }
                "lawn_status_host_manager_v1" if state.manager.is_none() => {
                    state.manager = Some(Binding {
                        name,
                        proxy: registry.bind(name, 1, qh, ()),
                    });
                }
                _ => {}
            },
            wl_registry::Event::GlobalRemove { name } => {
                #[cfg(all(feature = "native-protocols", feature = "desktop"))]
                {
                    state.dirty |= state.glass.remove_global(name);
                }

                if state.menu.as_ref().is_some_and(|b| b.name == name) {
                    state.menu.take().unwrap().proxy.destroy();
                    state.clear_menu();
                }
                if state.appearance.as_ref().is_some_and(|b| b.name == name) {
                    state.appearance.take().unwrap().proxy.destroy();
                    state.clear_appearance();
                }
                if state.overview.as_ref().is_some_and(|b| b.name == name) {
                    state.destroy_overview();
                }
                if state.manager.as_ref().is_some_and(|b| b.name == name) {
                    state.destroy_host();
                    state.manager.take().unwrap().proxy.destroy();
                }
            }
            _ => {}
        }
    }
}

wayland_client::delegate_noop!(WireState: ignore overview::LawnLayerOverviewManagerV1);
#[cfg(all(feature = "native-protocols", feature = "desktop"))]
wayland_client::delegate_noop!(WireState: ignore Blur);

impl Dispatch<WlCallback, ()> for WireState {
    fn event(
        state: &mut Self,
        proxy: &WlCallback,
        event: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event
            && state.rebind.as_ref() == Some(proxy)
        {
            state.rebind = None;
        }
    }
}

impl Dispatch<menu::CutefishGlobalMenuV1, ()> for WireState {
    fn event(
        state: &mut Self,
        proxy: &menu::CutefishGlobalMenuV1,
        event: menu::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.menu.as_ref().is_none_or(|b| &b.proxy != proxy) {
            return;
        }
        match event {
            menu::Event::Begin {
                revision,
                title,
                has_menu,
                limited,
            } => {
                let mut builder = MenuBuild::new(revision, title, has_menu, limited);
                // Sequence numbers do not wrap within a live server binding.
                builder.valid &= state.menu_build.is_none()
                    && state
                        .snapshot
                        .menu
                        .as_ref()
                        .is_none_or(|s| revision > s.revision);
                state.menu_build = Some(builder);
            }
            menu::Event::Item {
                id,
                parent,
                position,
                label,
                icon_name,
                shortcut,
                flags,
                role,
                toggle,
                toggle_state,
            } => {
                if let Some(builder) = &mut state.menu_build {
                    builder.push(MenuItem {
                        id,
                        parent,
                        position,
                        label,
                        icon_name,
                        shortcut,
                        flags,
                        role,
                        toggle,
                        toggle_state,
                    });
                }
            }
            menu::Event::Done { revision } => {
                state.dirty = true;
                state.snapshot.menu = state
                    .menu_build
                    .take()
                    .and_then(|build| build.finish(revision));
                state.menu_received = state.snapshot.menu.as_ref().map(|_| Instant::now());
                state.snapshot.activation_requested = None;
            }
            menu::Event::ActivationRequested { revision, id } => {
                if state.snapshot.menu.as_ref().is_some_and(|s| {
                    s.revision == revision
                        && s.item(id).is_some_and(|item| item.parent == 0)
                        && s.actionable(id, true)
                }) {
                    state.snapshot.activation_requested = Some((revision, id));
                    state.dirty = true;
                }
            }
        }
    }
}

impl Dispatch<appearance::CutefishPanelAppearanceV1, ()> for WireState {
    fn event(
        state: &mut Self,
        proxy: &appearance::CutefishPanelAppearanceV1,
        event: appearance::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.appearance.as_ref().is_none_or(|b| &b.proxy != proxy) {
            return;
        }
        match event {
            appearance::Event::State {
                output,
                flags,
                fill_argb,
                gradient_argb,
            } => {
                let flags = match flags {
                    WEnum::Value(value) => value.bits(),
                    WEnum::Unknown(value) => value,
                };
                if output.is_empty()
                    || output.len() > MAX_STRING
                    || flags & !63 != 0
                    || state.appearance_build.len() >= MAX_OUTPUTS
                    || state.appearance_build.contains_key(&output)
                {
                    state.appearance_invalid = true;
                }
                if !state.appearance_invalid {
                    state.appearance_build.insert(
                        output.clone(),
                        Appearance {
                            output,
                            flags,
                            fill_argb,
                            gradient_argb,
                        },
                    );
                }
            }
            appearance::Event::Done {
                revision_hi,
                revision_lo,
            } => {
                state.dirty = true;
                let revision = (u64::from(revision_hi) << 32) | u64::from(revision_lo);
                if state.appearance_invalid
                    || state.appearance_revision.is_some_and(|old| revision <= old)
                {
                    state.snapshot.appearance.clear();
                    state.appearance_build.clear();
                } else {
                    state.appearance_revision = Some(revision);
                    state.snapshot.appearance = std::mem::take(&mut state.appearance_build);
                }
                state.appearance_invalid = false;
            }
        }
    }
}

wayland_client::delegate_noop!(WireState: ignore status_manager::LawnStatusHostManagerV1);

impl Dispatch<status::LawnStatusHostV1, ()> for WireState {
    fn event(
        state: &mut Self,
        proxy: &status::LawnStatusHostV1,
        event: status::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.host.as_ref() != Some(proxy) {
            return;
        }
        match event {
            status::Event::Begin { revision } => {
                state.status_invalid = state.status_build.is_some()
                    || revision == 0
                    || state
                        .snapshot
                        .status
                        .as_ref()
                        .is_some_and(|s| revision <= s.revision);
                state.status_build = Some(StatusSnapshot {
                    revision,
                    items: Vec::new(),
                });
            }
            status::Event::Item {
                id,
                desired_width,
                x,
                y,
                width,
                height,
                highlighted,
            } => {
                if let Some(builder) = &mut state.status_build {
                    // Unplaced items have all geometry zero; placed items are positive.
                    let placed = x >= 0
                        && y >= 0
                        && width > 0
                        && height > 0
                        && x.checked_add(width).is_some()
                        && y.checked_add(height).is_some();
                    let unplaced = x == 0 && y == 0 && width == 0 && height == 0;
                    if id == 0
                        || desired_width < 0
                        || highlighted > 1
                        || (!placed && !unplaced)
                        || builder.items.len() >= MAX_STATUS_ITEMS
                        || builder.items.iter().any(|item| item.id == id)
                    {
                        state.status_invalid = true;
                    }
                    if !state.status_invalid {
                        builder.items.push(StatusItem {
                            id,
                            desired_width,
                            x,
                            y,
                            width,
                            height,
                            highlighted: highlighted != 0,
                        });
                    }
                }
            }
            status::Event::Done { revision } => {
                state.dirty = true;
                state.snapshot.status = state
                    .status_build
                    .take()
                    .filter(|s| !state.status_invalid && s.revision == revision);
                state.status_invalid = false;
            }
            status::Event::Revoked => {
                state.destroy_host();
            }
        }
    }
}

// Only the GPUI native owner performs reads. This guest queue does not call
// roundtrip, blocking_dispatch, prepare_read, or connect_to_env.
struct StagedStatusArea {
    role: ZwlrLayerSurfaceV1,
    output: String,
    generation: u64,
    area: Option<StatusArea>,
}

struct PanelWire {
    connection: Connection,
    queue: EventQueue<WireState>,
    _registry: WlRegistry,
    state: WireState,
    // Geometry of the last successfully submitted layout, not prepaint.
    desired_area: Option<StatusArea>,
    staged_area: Option<StagedStatusArea>,
    sent_area: Option<StatusArea>,
    // A denial/removal is not a retry loop. A new role, manager, or nonempty
    // appearance revision can reauthorize at the next normal event-loop turn.
    attempted_host: Option<(ZwlrLayerSurfaceV1, u32, Option<String>, Option<u64>)>,
}
impl PanelWire {
    fn new(connection: Connection) -> Self {
        let queue = connection.new_event_queue::<WireState>();
        let registry = connection.display().get_registry(&queue.handle(), ());
        Self {
            connection,
            queue,
            _registry: registry,
            state: WireState::default(),
            desired_area: None,
            staged_area: None,
            sent_area: None,
            attempted_host: None,
        }
    }
    fn flush(&self) -> bool {
        match self.connection.flush() {
            Ok(()) => true,
            Err(wayland_client::backend::WaylandError::Io(e))
                if e.kind() == std::io::ErrorKind::WouldBlock =>
            {
                true
            }
            Err(_) => false,
        }
    }
    fn is_connected(&self) -> bool {
        self.connection.backend().last_error().is_none()
    }
    fn dispatch_pending(&mut self) -> bool {
        if self.queue.dispatch_pending(&mut self.state).is_err() || !self.is_connected() {
            self.state.retire();
            false
        } else {
            true
        }
    }
    fn stage_status_area(
        &mut self,
        role: &ZwlrLayerSurfaceV1,
        output: &str,
        observed_generation: u64,
        area: Option<StatusArea>,
    ) {
        let Some(next_generation) = observed_generation.checked_add(1) else {
            return;
        };
        if self.state.snapshot.output_name.as_deref() != Some(output)
            || self.state.snapshot.current_appearance().is_none()
        {
            return;
        }
        // A new layout can be measured several times before GPU submission.
        // Only a successful subsequent buffer submission promotes the latest
        // candidate. A retry/failure at the same generation leaves the old
        // displayed slot geometry and host untouched.
        self.staged_area = Some(StagedStatusArea {
            role: role.clone(),
            output: output.to_owned(),
            generation: next_generation,
            area,
        });
    }

    fn clear_status_geometry(&mut self) {
        self.desired_area = None;
        self.staged_area = None;
    }

    fn promote_status_area(&mut self, role: &ZwlrLayerSurfaceV1, generation: u64) {
        let Some(staged) = self.staged_area.as_ref() else {
            return;
        };
        if &staged.role != role
            || self.state.snapshot.output_name.as_deref() != Some(&staged.output)
        {
            self.clear_status_geometry();
        } else if generation >= staged.generation {
            self.desired_area = self.staged_area.take().and_then(|staged| staged.area);
        }
    }

    fn retire_for_rebind(&mut self) {
        // set_area has no clear operation. Retire the prior host and use an
        // asynchronous sync marker (not a blocking roundtrip) before claiming
        // another metadata-only host. The server sees destroy before get_host.
        self.state.destroy_host();
        self.sent_area = None;
        self.attempted_host = None;
        if self.state.rebind.is_none() {
            self.state.rebind = Some(self.connection.display().sync(&self.queue.handle(), ()));
        }
    }
    fn update_layer(&mut self, layer: Option<(ZwlrLayerSurfaceV1, Option<String>, i32, i32, u64)>) {
        let Some((role, output, width, height, generation)) = layer else {
            #[cfg(all(feature = "native-protocols", feature = "desktop"))]
            self.state.glass.clear_all();
            self.clear_status_geometry();
            self.state.dirty |= self.state.snapshot.output_name.take().is_some();
            if self.state.host.is_some() {
                self.retire_for_rebind();
            }
            return;
        };
        if self.state.snapshot.output_name != output {
            self.clear_status_geometry();
            self.state.snapshot.output_name = output;
            self.state.dirty = true;
        }
        let active = self.state.snapshot.current_appearance().is_some();
        if !active || width <= 0 || height <= 0 {
            #[cfg(all(feature = "native-protocols", feature = "desktop"))]
            self.state.glass.clear_all();
            self.clear_status_geometry();
            // No retry in an inactive/unknown output epoch. A new authorized
            // appearance revision can allow a new host when the layer is live.
            if self.state.host.is_some() {
                self.retire_for_rebind();
            } else {
                self.sent_area = None;
            }
            return;
        }
        let Some((manager_name, manager)) = self
            .state
            .manager
            .as_ref()
            .map(|b| (b.name, b.proxy.clone()))
        else {
            return;
        };
        let attempt = (
            role.clone(),
            manager_name,
            self.state.snapshot.output_name.clone(),
            self.state.appearance_revision,
        );
        if self
            .attempted_host
            .as_ref()
            .is_some_and(|(old, manager, output, _)| {
                old != &role || *manager != manager_name || output != &attempt.2
            })
            && self.state.host.is_some()
        {
            self.clear_status_geometry();
            self.retire_for_rebind();
            return;
        }
        self.promote_status_area(&role, generation);
        let area = self.desired_area.filter(|area| area.fits(width, height));
        if self.sent_area.is_some() && area.is_none() {
            // An intentionally withdrawn/invalid prior area may not be left
            // behind: future producer surfaces could overlap other Panel UI.
            if self.state.host.is_some() {
                self.retire_for_rebind();
                return;
            }
            // If the server independently revoked the host, retain its attempt
            // key; never spin trying again at the same revision.
            self.sent_area = None;
        }
        if self.state.rebind.is_some() {
            return;
        }
        if self.state.host.is_none() {
            if self.attempted_host.as_ref() == Some(&attempt) {
                return;
            }
            self.attempted_host = Some(attempt);
            // Configuration/metadata is independent of placement. Never force
            // the Panel to invent a positive area before it knows item widths.
            self.state.host = Some(manager.get_host(&role, &self.queue.handle(), ()));
            self.sent_area = None;
        }
        if let Some(area) = area
            && self.sent_area != Some(area)
            && let Some(host) = &self.state.host
        {
            host.set_area(area.x, area.y, area.width, area.height);
            self.sent_area = Some(area);
        }
    }
    #[cfg(all(feature = "native-protocols", feature = "desktop"))]
    fn request_popup_glass(
        &mut self,
        popup: &gpui_platform_linux::NativeWaylandPopup,
        spec: Option<PopupGlassSpec>,
    ) -> bool {
        let spec = spec.filter(|_| self.state.snapshot.current_appearance().is_some());
        let applied = self.state.glass.apply(
            &popup.surface,
            popup.width,
            popup.height,
            popup.transparent,
            spec,
        );
        let flushed = self.flush();
        applied && flushed
    }

    fn request_submenu(&mut self, revision: u32, id: i32, open: bool) -> bool {
        if self
            .state
            .snapshot
            .menu
            .as_ref()
            .is_none_or(|s| s.revision != revision || !s.actionable(id, true))
        {
            return false;
        }
        let Some(binding) = &self.state.menu else {
            return false;
        };
        if open {
            binding.proxy.open(revision, id);
        } else {
            binding.proxy.close(revision, id);
        }
        self.flush()
    }
    fn request_activate(&mut self, revision: u32, id: i32, serial: u32, time: Instant) -> bool {
        if self
            .state
            .snapshot
            .menu
            .as_ref()
            .is_none_or(|s| s.revision != revision || !s.actionable(id, false))
            || self
                .state
                .menu_received
                .is_none_or(|received| time < received)
        {
            return false;
        }
        let Some(binding) = &self.state.menu else {
            return false;
        };
        binding.proxy.activate(revision, id, serial);
        self.flush()
    }
}

impl Drop for PanelWire {
    fn drop(&mut self) {
        self.state.retire();
        if let Some(callback) = self.state.rebind.take() {
            let _ = self.connection.backend().destroy_object(&callback.id());
        }
        // wl_registry has no wire destructor. Destroy the local proxy so its
        // object data cannot retain a retired guest queue on the native backend.
        let _ = self
            .connection
            .backend()
            .destroy_object(&self._registry.id());
        self.flush();
    }
}

#[cfg(feature = "native-protocols")]
mod native {
    use super::*;
    use gpui_platform_linux::{NativeWaylandDispatch, NativeWaylandWindow, native_wayland_window};
    use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
    use std::{
        cell::{Cell, RefCell},
        rc::{Rc, Weak},
    };
    use wayland_client::backend::ObjectId;

    type Guest = Rc<RefCell<Option<PanelWire>>>;
    // Compositor grants a single menu binding per supervised connection. The
    // parent layer owns that one guest queue; popup handles share weak actions.
    thread_local! {
        static ACTIVE_GUESTS: RefCell<Vec<(ObjectId, Weak<Cell<bool>>)>> = const { RefCell::new(Vec::new()) };
    }

    /// Parent layer owns the guest queue and native event-loop subscription.
    /// Closing the native window retires the queues even if a view still retains
    /// this handle. Actions are weak.
    pub struct PanelSession {
        native: Rc<NativeWaylandWindow>,
        wire: Guest,
        _dispatch: NativeWaylandDispatch,
        active: Rc<Cell<bool>>,
    }
    #[derive(Clone)]
    pub struct PanelActions {
        native: Weak<NativeWaylandWindow>,
        wire: Weak<RefCell<Option<PanelWire>>>,
        active: Weak<Cell<bool>>,
    }
    impl PanelSession {
        pub fn attach(
            window: &(impl HasWindowHandle + HasDisplayHandle + ?Sized),
        ) -> Option<(Self, async_channel::Receiver<()>)> {
            let native = Rc::new(native_wayland_window(window)?);
            if !native.is_layer() {
                return None;
            }
            let connection = native.connection()?;
            let display = connection.display().id();
            let active = Rc::new(Cell::new(true));
            let claimed = ACTIVE_GUESTS.with(|guests| {
                let mut guests = guests.borrow_mut();
                guests.retain(|(_, active)| active.upgrade().is_some_and(|a| a.get()));
                if guests.iter().any(|(id, _)| *id == display) {
                    return false;
                }
                guests.push((display, Rc::downgrade(&active)));
                true
            });
            if !claimed {
                return None;
            }
            let wire = Rc::new(RefCell::new(Some(PanelWire::new(connection))));
            if !wire.borrow().as_ref()?.flush() {
                return None;
            }
            let (changed, receiver) = async_channel::bounded(1);
            let weak_wire = Rc::downgrade(&wire);
            let weak_native = Rc::downgrade(&native);
            let disconnected_wire = weak_wire.clone();
            let disconnected_active = active.clone();
            let disconnected_changed = changed.clone();
            let dispatch = native.register_dispatch(
                move || {
                    let (Some(wire), Some(native)) = (weak_wire.upgrade(), weak_native.upgrade())
                    else {
                        return false;
                    };
                    let Ok(mut slot) = wire.try_borrow_mut() else {
                        return true;
                    };
                    let Some(wire) = slot.as_mut() else {
                        return false;
                    };
                    if !native.is_alive() || !wire.dispatch_pending() {
                        return false;
                    }
                    wire.state.declare_overview(native.configured_layer());
                    wire.update_layer(native.presented_layer().map(|layer| {
                        (
                            layer.role,
                            layer.output_name,
                            layer.width,
                            layer.height,
                            layer.presentation_generation,
                        )
                    }));
                    if std::mem::take(&mut wire.state.dirty) {
                        let _ = changed.try_send(());
                    }
                    wire.flush()
                },
                move || {
                    disconnected_active.set(false);
                    if let Some(wire) = disconnected_wire.upgrade() {
                        // A guest cannot call a blocking dispatch; native teardown
                        // never re-enters a held guest callback. Retire immediately.
                        wire.borrow_mut().take();
                    }
                    let _ = disconnected_changed.try_send(());
                },
            )?;
            Some((
                Self {
                    native,
                    wire,
                    _dispatch: dispatch,
                    active,
                },
                receiver,
            ))
        }
        /// The actual native role and transport are live. An unauthorized
        /// but live fallback or a secure empty appearance snapshot is not a
        /// terminal disconnection. The Panel consumes this on its deferred
        /// native event task, after the guest/native queue borrow has ended.
        pub fn is_alive(&self) -> bool {
            self.with_wire(|_| ()).is_some()
        }
        fn with_wire<T>(&self, f: impl FnOnce(&PanelWire) -> T) -> Option<T> {
            if !self.active.get() || !self.native.is_alive() {
                return None;
            }
            self.wire
                .try_borrow()
                .ok()?
                .as_ref()
                .filter(|wire| wire.is_connected())
                .map(f)
        }
        /// A real authorized compositor binding has completed a snapshot on this
        /// live connection. This is not a claim that the session is unlocked:
        /// secure states intentionally produce empty snapshots.
        pub fn is_authorized(&self) -> bool {
            self.with_wire(|wire| {
                wire.state.menu.is_some() && wire.state.snapshot.menu.is_some()
                    || wire.state.appearance.is_some() && wire.state.appearance_revision.is_some()
                    || wire.state.host.is_some() && wire.state.snapshot.status.is_some()
            })
            .unwrap_or(false)
        }
        pub fn snapshot(&self) -> PanelSnapshot {
            self.with_wire(|wire| wire.state.snapshot.clone())
                .unwrap_or_default()
        }
        pub fn take_activation_requested(&self) -> Option<(u32, i32)> {
            if !self.active.get() || !self.native.is_alive() {
                return None;
            }
            self.wire
                .borrow_mut()
                .as_mut()?
                .state
                .snapshot
                .activation_requested
                .take()
        }
        /// Use the same GPUI-owned background-effect object as ordinary blur.
        pub fn set_layer_blur(&self, blur: gpui_platform_linux::NativeLayerBlur) -> bool {
            self.active.get() && self.native.set_layer_blur(blur)
        }
        pub fn actions(&self) -> PanelActions {
            PanelActions {
                native: Rc::downgrade(&self.native),
                wire: Rc::downgrade(&self.wire),
                active: Rc::downgrade(&self.active),
            }
        }
        /// Store actual layout coordinates; the next native dispatch submits this
        /// area only after the parent has really presented a fitting buffer.
        pub fn set_status_area(&self, area: Option<StatusArea>) {
            if !self.active.get() {
                return;
            }
            let Some(layer) = self.native.presented_layer() else {
                return;
            };
            let Some(output) = layer.output_name.as_deref() else {
                return;
            };
            if let Some(wire) = self.wire.borrow_mut().as_mut() {
                wire.stage_status_area(&layer.role, output, layer.presentation_generation, area);
            }
        }
    }
    impl Drop for PanelSession {
        fn drop(&mut self) {
            self.active.set(false);
            self.wire.borrow_mut().take();
        }
    }
    impl PanelActions {
        fn with_wire(&self, call: impl FnOnce(&mut PanelWire) -> bool) -> bool {
            let (Some(native), Some(wire), Some(active)) = (
                self.native.upgrade(),
                self.wire.upgrade(),
                self.active.upgrade(),
            ) else {
                return false;
            };
            if !active.get() || !native.is_alive() {
                return false;
            }
            wire.try_borrow_mut().ok().is_some_and(|mut slot| {
                slot.as_mut()
                    .filter(|wire| wire.is_connected())
                    .is_some_and(call)
            })
        }
        /// True if this live connection advertised the actual Cutefish
        /// material protocol. Always check set_popup_glass for the specific role.
        #[cfg(feature = "desktop")]
        pub fn popup_glass_available(&self) -> bool {
            self.with_wire(|wire| {
                wire.state.snapshot.current_appearance().is_some() && wire.state.glass.available()
            })
        }
        /// Apply or clear exact native material before GPUI submits its own
        /// next buffer. Only a live configured AnchoredPopup underneath this
        /// exact Panel layer can be targeted; no raw handle reconstruction,
        /// window commit, foreign surface or second connection.
        #[cfg(feature = "desktop")]
        pub fn set_popup_glass(
            &self,
            popup: &(impl HasWindowHandle + HasDisplayHandle + ?Sized),
            spec: Option<PopupGlassSpec>,
        ) -> bool {
            let (Some(root), Some(popup)) = (self.native.upgrade(), native_wayland_window(popup))
            else {
                return false;
            };
            let Some(target) = popup.popup_surface_for(&root) else {
                return false;
            };
            // This API owns one full rounded body. A viewport mismatch
            // during asynchronous reposition must clear the previous effect
            // and paint opaque; never apply material to only part of the
            // actual configured drawable while returning success.
            let spec = spec.filter(|spec| spec.matches_full_extent(target.width, target.height));
            self.with_wire(|wire| wire.request_popup_glass(&target, spec))
        }
        pub fn open(&self, revision: u32, id: i32) -> bool {
            self.with_wire(|wire| wire.request_submenu(revision, id, true))
        }
        pub fn close(&self, revision: u32, id: i32) -> bool {
            self.with_wire(|wire| wire.request_submenu(revision, id, false))
        }
        /// The popup must be a real GPUI window on this connection; a numeric
        /// caller-supplied serial is deliberately not part of this API.
        pub fn activate(
            &self,
            revision: u32,
            id: i32,
            popup: &(impl HasWindowHandle + HasDisplayHandle + ?Sized),
        ) -> bool {
            let Some(popup) = native_wayland_window(popup) else {
                return false;
            };
            self.with_wire(|wire| {
                if popup
                    .connection()
                    .is_none_or(|conn| conn.display().id() != wire.connection.display().id())
                {
                    return false;
                }
                let Some(press) = popup.take_pointer_press() else {
                    return false;
                };
                wire.request_activate(revision, id, press.serial(), press.received_at())
            })
        }
    }
}

#[cfg(feature = "native-protocols")]
pub use gpui_platform_linux::NativeLayerBlur;
#[cfg(feature = "native-protocols")]
pub use native::{PanelActions, PanelSession};

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        os::unix::net::UnixStream,
        time::Duration,
    };
    use wayland_client::protocol::{wl_compositor, wl_surface};
    use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1 as layer_shell;

    fn word(value: u32) -> Vec<u8> {
        value.to_ne_bytes().to_vec()
    }
    fn words(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_ne_bytes()).collect()
    }
    fn text(s: &str) -> Vec<u8> {
        let mut bytes = word(s.len() as u32 + 1);
        bytes.extend_from_slice(s.as_bytes());
        bytes.push(0);
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        bytes
    }
    fn event(object: u32, opcode: u16, args: &[u8]) -> Vec<u8> {
        let mut data = words(&[object, ((args.len() + 8) as u32) << 16 | u32::from(opcode)]);
        data.extend_from_slice(args);
        data
    }
    fn global(registry: u32, name: u32, interface: &str) -> Vec<u8> {
        event(
            registry,
            0,
            &[word(name), text(interface), word(1)].concat(),
        )
    }
    fn at(bytes: &[u8], offset: usize) -> u32 {
        u32::from_ne_bytes(bytes[offset..offset + 4].try_into().unwrap())
    }
    struct Request {
        object: u32,
        opcode: u16,
        args: Vec<u8>,
    }
    impl Request {
        fn arg(&self, index: usize) -> u32 {
            at(&self.args, index * 4)
        }
        fn new_id(&self) -> u32 {
            at(&self.args, self.args.len() - 4)
        }
    }
    fn request(peer: &mut UnixStream) -> Request {
        let mut header = [0u8; 8];
        peer.read_exact(&mut header).unwrap();
        let object = at(&header, 0);
        let size = at(&header, 4);
        let mut args = vec![0; (size >> 16) as usize - 8];
        peer.read_exact(&mut args).unwrap();
        Request {
            object,
            opcode: size as u16,
            args,
        }
    }
    struct Fixture {
        wire: PanelWire,
        peer: UnixStream,
        menu: u32,
        appearance: u32,
        manager: u32,
        #[cfg(all(feature = "native-protocols", feature = "desktop"))]
        blur: u32,
    }
    impl Fixture {
        fn new() -> Self {
            let (client, mut peer) = UnixStream::pair().unwrap();
            peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut wire = PanelWire::new(Connection::from_socket(client).unwrap());
            assert!(wire.flush());
            let get = request(&mut peer);
            assert_eq!((get.object, get.opcode), (1, 1)); // wl_display.get_registry
            let registry = get.arg(0);
            let mut globals = [
                global(registry, 10, "cutefish_global_menu_v1"),
                global(registry, 11, "cutefish_panel_appearance_v1"),
                global(registry, 12, "lawn_status_host_manager_v1"),
            ]
            .concat();
            if cfg!(all(feature = "native-protocols", feature = "desktop")) {
                globals.extend(global(registry, 13, "cutefish_surface_blur_v1"));
            }
            peer.write_all(&globals).unwrap();
            wire.connection.prepare_read().unwrap().read().unwrap();
            assert!(wire.dispatch_pending() && wire.flush());
            let mut ids = BTreeMap::new();
            for _ in
                0..(3 + usize::from(cfg!(all(feature = "native-protocols", feature = "desktop"))))
            {
                let bind = request(&mut peer);
                assert_eq!((bind.object, bind.opcode), (registry, 0));
                ids.insert(bind.arg(0), bind.new_id());
            }
            Self {
                wire,
                peer,
                menu: ids[&10],
                appearance: ids[&11],
                manager: ids[&12],
                #[cfg(all(feature = "native-protocols", feature = "desktop"))]
                blur: ids[&13],
            }
        }
        fn send(&mut self, events: &[Vec<u8>]) {
            self.peer.write_all(&events.concat()).unwrap();
            self.wire.connection.prepare_read().unwrap().read().unwrap();
            assert!(self.wire.dispatch_pending() && self.wire.flush());
        }
        fn menu_begin(&self, rev: u32, title: &str, has_menu: u32) -> Vec<u8> {
            event(
                self.menu,
                0,
                &[word(rev), text(title), words(&[has_menu, 0])].concat(),
            )
        }
        fn menu_item(&self, id: i32, parent: i32, index: u32, label: &str, flags: u32) -> Vec<u8> {
            event(
                self.menu,
                1,
                &[
                    words(&[id as u32, parent as u32, index]),
                    text(label),
                    text(""),
                    text(""),
                    words(&[flags, 0, 0, 0]),
                ]
                .concat(),
            )
        }
        fn menu_done(&self, rev: u32) -> Vec<u8> {
            event(self.menu, 2, &word(rev))
        }
        fn appearance_state(&self, output: &str, flags: u32, fill: u32, gradient: u32) -> Vec<u8> {
            event(
                self.appearance,
                0,
                &[text(output), words(&[flags, fill, gradient])].concat(),
            )
        }
        fn appearance_done(&self, rev: u64) -> Vec<u8> {
            event(
                self.appearance,
                1,
                &words(&[(rev >> 32) as u32, rev as u32]),
            )
        }
        #[cfg(all(feature = "native-protocols", feature = "desktop"))]
        fn typed_surface(&mut self) -> wl_surface::WlSurface {
            let mut queue = self.wire.connection.new_event_queue::<LayerFixture>();
            let qh = queue.handle();
            let _registry = self.wire.connection.display().get_registry(&qh, ());
            assert!(self.wire.flush());
            let registry = request(&mut self.peer).arg(0);
            self.peer
                .write_all(&global(registry, 21, "wl_compositor"))
                .unwrap();
            self.wire.connection.prepare_read().unwrap().read().unwrap();
            let mut state = LayerFixture::default();
            queue.dispatch_pending(&mut state).unwrap();
            self.wire.flush();
            let _bind = request(&mut self.peer);
            let surface = state.compositor.unwrap().create_surface(&qh, ());
            self.wire.flush();
            let create = request(&mut self.peer);
            assert_eq!(create.arg(0), surface.id().protocol_id());
            surface
        }
        fn layer(&mut self) -> ZwlrLayerSurfaceV1 {
            let mut queue = self.wire.connection.new_event_queue::<LayerFixture>();
            let qh = queue.handle();
            let _registry = self.wire.connection.display().get_registry(&qh, ());
            assert!(self.wire.flush());
            let registry = request(&mut self.peer).arg(0);
            self.peer
                .write_all(
                    &[
                        global(registry, 21, "wl_compositor"),
                        global(registry, 22, "zwlr_layer_shell_v1"),
                    ]
                    .concat(),
                )
                .unwrap();
            self.wire.connection.prepare_read().unwrap().read().unwrap();
            let mut layer = LayerFixture::default();
            queue.dispatch_pending(&mut layer).unwrap();
            self.wire.flush();
            let _ = request(&mut self.peer);
            let _ = request(&mut self.peer);
            let surface = layer.compositor.unwrap().create_surface(&qh, ());
            let role = layer.shell.unwrap().get_layer_surface(
                &surface,
                None,
                layer_shell::Layer::Top,
                "ru.medusium.lawn.Panel".into(),
                &qh,
                (),
            );
            self.wire.flush();
            let _ = request(&mut self.peer);
            let get_role = request(&mut self.peer);
            assert_eq!(get_role.arg(0), role.id().protocol_id());
            role
        }
    }

    #[derive(Default)]
    struct LayerFixture {
        compositor: Option<wl_compositor::WlCompositor>,
        shell: Option<layer_shell::ZwlrLayerShellV1>,
    }
    impl Dispatch<WlRegistry, ()> for LayerFixture {
        fn event(
            s: &mut Self,
            r: &WlRegistry,
            event: wl_registry::Event,
            _: &(),
            _: &Connection,
            qh: &QueueHandle<Self>,
        ) {
            if let wl_registry::Event::Global {
                name, interface, ..
            } = event
            {
                match interface.as_str() {
                    "wl_compositor" => s.compositor = Some(r.bind(name, 1, qh, ())),
                    "zwlr_layer_shell_v1" => s.shell = Some(r.bind(name, 1, qh, ())),
                    _ => {}
                }
            }
        }
    }
    wayland_client::delegate_noop!(LayerFixture: ignore wl_compositor::WlCompositor);
    wayland_client::delegate_noop!(LayerFixture: ignore wl_surface::WlSurface);
    wayland_client::delegate_noop!(LayerFixture: ignore layer_shell::ZwlrLayerShellV1);
    wayland_client::delegate_noop!(LayerFixture: ignore ZwlrLayerSurfaceV1);

    #[test]
    fn native_wire_menu_replaces_snapshot_and_rejects_stale_actions() {
        let mut f = Fixture::new();
        f.send(&[
            f.menu_begin(1, "Calculator", 1),
            f.menu_item(10, 0, 0, "_File", 27),
        ]);
        assert!(f.wire.state.snapshot.menu.is_none());
        f.send(&[f.menu_item(-4, 10, 0, "_Quit", 3), f.menu_done(1)]);
        let current = f.wire.state.snapshot.menu.as_ref().unwrap();
        assert_eq!(
            (current.revision, current.title.as_str()),
            (1, "Calculator")
        );
        assert_eq!(current.children(10).next().unwrap().id, -4);
        assert!(f.wire.request_submenu(1, 10, true));
        let req = request(&mut f.peer);
        assert_eq!(
            (req.object, req.opcode, req.arg(0), req.arg(1)),
            (f.menu, 1, 1, 10)
        );
        // Actual on-wire request shape, not authentication of a synthetic serial.
        assert!(f.wire.request_activate(1, -4, 67, Instant::now()));
        let req = request(&mut f.peer);
        assert_eq!(
            (req.object, req.opcode, req.arg(0), req.arg(1), req.arg(2)),
            (f.menu, 3, 1, (-4i32) as u32, 67)
        );
        let old_press = Instant::now();
        f.send(&[
            f.menu_begin(2, "Other", 1),
            f.menu_item(10, 0, 0, "File", 11),
        ]);
        assert_eq!(f.wire.state.snapshot.menu.as_ref().unwrap().revision, 1);
        f.send(&[f.menu_item(-4, 10, 0, "Quit", 3), f.menu_done(2)]);
        assert!(!f.wire.request_activate(1, -4, 68, Instant::now()));
        assert!(!f.wire.request_activate(2, -4, 68, old_press));
        f.send(&[event(f.menu, 3, &words(&[1, 10]))]);
        assert!(f.wire.state.snapshot.activation_requested.is_none());
        f.send(&[event(f.menu, 3, &words(&[2, 10]))]);
        assert_eq!(f.wire.state.snapshot.activation_requested, Some((2, 10)));
        f.send(&[f.menu_begin(3, "", 0), f.menu_done(3)]);
        assert!(!f.wire.state.snapshot.menu.as_ref().unwrap().has_menu);
        assert!(!f.wire.request_submenu(3, 10, true));
    }

    #[test]
    fn native_wire_appearance_is_output_local_atomic_and_clears_secure_state() {
        let mut f = Fixture::new();
        f.wire.state.snapshot.output_name = Some("DP-2".into());
        f.send(&[
            f.appearance_state("DP-1", 16, 0x80ffeedd, 0),
            f.appearance_state("DP-2", 33, 0x00112233, 0xc0aabbcc),
        ]);
        assert!(f.wire.state.snapshot.appearance.is_empty());
        f.send(&[f.appearance_done(0x100000003)]);
        let a = f.wire.state.snapshot.current_appearance().unwrap();
        assert_eq!((a.fill_argb, a.gradient_argb), (0x00112233, 0xc0aabbcc));
        assert!(a.has_gradient() && a.light_contents() && !a.blur_allowed());
        f.send(&[f.appearance_state("DP-1", 2, 0xff000000, 0)]);
        assert_eq!(f.wire.state.snapshot.appearance.len(), 2);
        f.send(&[f.appearance_done(0x100000004)]);
        assert_eq!(f.wire.state.snapshot.appearance.len(), 1);
        assert!(f.wire.state.snapshot.current_appearance().is_none());
        f.send(&[f.appearance_done(0x100000005)]);
        assert!(f.wire.state.snapshot.appearance.is_empty());
    }

    #[test]
    fn native_wire_status_uses_exact_layer_area_and_does_not_retry_revoked_host() {
        let mut f = Fixture::new();
        let role = f.layer();
        f.send(&[
            f.appearance_state("DP-2", 8, 0x80112233, 0),
            f.appearance_done(1),
        ]);
        let layer = |generation| Some((role.clone(), Some("DP-2".into()), 1920, 32, generation));
        // No guessed area: claim configuration-only host as soon as actual
        // layer and active output exist, then await producer widths.
        f.wire.update_layer(layer(1));
        assert!(f.wire.flush());
        let get = request(&mut f.peer);
        assert_eq!(
            (get.object, get.opcode, get.arg(1)),
            (f.manager, 1, role.id().protocol_id())
        );
        let host = get.arg(0);
        f.send(&[event(host, 0, &word(1)), event(host, 2, &word(1))]);
        assert!(
            f.wire
                .state
                .snapshot
                .status
                .as_ref()
                .unwrap()
                .items
                .is_empty()
        );
        f.wire.stage_status_area(
            &role,
            "DP-2",
            1,
            Some(StatusArea {
                x: 1790,
                y: 0,
                width: 200,
                height: 32,
            }),
        );
        f.wire.update_layer(layer(2)); // invalid geometry cannot send set_area
        assert!(f.wire.state.host.is_some());
        assert!(f.wire.sent_area.is_none());
        f.wire.stage_status_area(
            &role,
            "DP-2",
            2,
            Some(StatusArea {
                x: 1700,
                y: 0,
                width: 120,
                height: 32,
            }),
        );
        f.wire.update_layer(layer(3));
        assert!(f.wire.flush());
        let area = request(&mut f.peer);
        assert_eq!(
            (
                area.object,
                area.opcode,
                area.arg(0),
                area.arg(1),
                area.arg(2),
                area.arg(3)
            ),
            (host, 1, 1700, 0, 120, 32)
        );
        f.send(&[
            event(host, 0, &word(2)),
            event(host, 1, &words(&[4, 32, 1700, 0, 32, 32, 1])),
        ]);
        assert!(
            f.wire
                .state
                .snapshot
                .status
                .as_ref()
                .unwrap()
                .items
                .is_empty()
        );
        f.send(&[event(host, 2, &word(2))]);
        assert!(f.wire.state.snapshot.status.as_ref().unwrap().items[0].highlighted);
        f.send(&[event(host, 3, &[])]);
        assert!(f.wire.state.snapshot.status.is_none());
        let destroy = request(&mut f.peer);
        assert_eq!((destroy.object, destroy.opcode), (host, 0));
        f.wire.update_layer(layer(3));
        assert!(f.wire.state.host.is_none());
        // Secure empty appearance never retries. A later active revision may.
        f.send(&[f.appearance_done(2)]);
        f.wire.update_layer(layer(3));
        assert!(f.wire.state.host.is_none());
        f.send(&[
            f.appearance_state("DP-2", 8, 0x80112233, 0),
            f.appearance_done(3),
        ]);
        f.wire.update_layer(layer(3));
        assert!(f.wire.flush());
        let new = request(&mut f.peer);
        assert_eq!(
            (new.object, new.opcode, new.arg(1)),
            (f.manager, 1, role.id().protocol_id())
        );
        assert_ne!(new.arg(0), host);
    }

    #[test]
    fn status_area_withdrawal_rebinds_metadata_only_after_destroy_sync() {
        let mut f = Fixture::new();
        let role = f.layer();
        f.send(&[
            f.appearance_state("DP-2", 8, 0x80112233, 0),
            f.appearance_done(1),
        ]);
        let layer = |generation| Some((role.clone(), Some("DP-2".into()), 1920, 32, generation));
        f.wire.update_layer(layer(1));
        assert!(f.wire.flush());
        let host = request(&mut f.peer).arg(0);
        let area = StatusArea {
            x: 1700,
            y: 0,
            width: 120,
            height: 32,
        };
        f.wire.stage_status_area(&role, "DP-2", 1, Some(area));
        f.wire.update_layer(layer(1)); // GPU retry did not submit new pixels.
        assert!(f.wire.sent_area.is_none());
        f.wire.update_layer(layer(2));
        assert!(f.wire.flush());
        assert_eq!(request(&mut f.peer).object, host);
        assert_eq!(f.wire.sent_area, Some(area));
        // Same-size changed prepaint at the same generation cannot overlap
        // previously submitted pixels, and a withdrawal also waits for draw.
        f.wire
            .stage_status_area(&role, "DP-2", 2, Some(StatusArea { x: 1600, ..area }));
        f.wire.update_layer(layer(2));
        assert_eq!(f.wire.sent_area, Some(area));
        f.wire.stage_status_area(&role, "DP-2", 2, None);
        f.wire.update_layer(layer(2));
        assert_eq!(f.wire.sent_area, Some(area));
        f.wire.update_layer(layer(3));
        assert!(f.wire.flush());
        let destroy = request(&mut f.peer);
        assert_eq!((destroy.object, destroy.opcode), (host, 0));
        let sync = request(&mut f.peer);
        assert_eq!((sync.object, sync.opcode), (1, 0));
        f.wire.update_layer(layer(3)); // wait for server's actual sync event
        assert!(f.wire.state.host.is_none());
        f.send(&[event(sync.arg(0), 0, &word(55))]);
        f.wire.update_layer(layer(3));
        assert!(f.wire.flush());
        let get = request(&mut f.peer);
        assert_eq!(
            (get.object, get.opcode, get.arg(1)),
            (f.manager, 1, role.id().protocol_id())
        );
        assert_ne!(get.arg(0), host);
        assert!(f.wire.sent_area.is_none());
    }

    #[test]
    fn status_host_rebinds_to_actual_new_output_without_wallpaper_revision_change() {
        let mut f = Fixture::new();
        let role = f.layer();
        f.send(&[
            f.appearance_state("DP-1", 8, 0x80112233, 0),
            f.appearance_state("DP-2", 8, 0x80223344, 0),
            f.appearance_done(1),
        ]);
        let layer =
            |output: Option<&str>| Some((role.clone(), output.map(str::to_owned), 1920, 32, 1));
        f.wire.update_layer(layer(Some("DP-1")));
        assert!(f.wire.flush());
        let host = request(&mut f.peer).arg(0);
        f.wire.stage_status_area(
            &role,
            "DP-1",
            1,
            Some(StatusArea {
                x: 1600,
                y: 0,
                width: 120,
                height: 32,
            }),
        );
        // Loss of actual enter state retires the previous host, even while the
        // same appearance batch still describes both live outputs.
        f.wire.update_layer(layer(None));
        assert!(f.wire.staged_area.is_none());
        assert!(f.wire.desired_area.is_none());
        assert!(f.wire.flush());
        let destroy = request(&mut f.peer);
        assert_eq!((destroy.object, destroy.opcode), (host, 0));
        let sync = request(&mut f.peer);
        assert_eq!((sync.object, sync.opcode), (1, 0));
        f.send(&[event(sync.arg(0), 0, &word(55))]);
        f.wire.update_layer(layer(Some("DP-2")));
        assert!(f.wire.flush());
        let new = request(&mut f.peer);
        assert_eq!(
            (new.object, new.opcode, new.arg(1)),
            (f.manager, 1, role.id().protocol_id())
        );
        assert_ne!(new.arg(0), host);
        assert!(f.wire.sent_area.is_none());
    }

    #[test]
    fn removal_of_appearance_global_revokes_status_even_when_layer_remains() {
        let mut f = Fixture::new();
        let role = f.layer();
        f.send(&[
            f.appearance_state("DP-2", 8, 0x80112233, 0),
            f.appearance_done(1),
        ]);
        let layer = || Some((role.clone(), Some("DP-2".into()), 1920, 32, 1));
        f.wire.update_layer(layer());
        assert!(f.wire.flush());
        let host = request(&mut f.peer).arg(0);
        let registry = f.wire._registry.id().protocol_id();
        f.send(&[event(registry, 1, &word(11))]); // actual wl_registry.global_remove
        let appearance_destroy = request(&mut f.peer);
        assert_eq!(
            (appearance_destroy.object, appearance_destroy.opcode),
            (f.appearance, 0)
        );
        f.wire.update_layer(layer());
        assert!(f.wire.flush());
        let destroy = request(&mut f.peer);
        assert_eq!((destroy.object, destroy.opcode), (host, 0));
        let sync = request(&mut f.peer);
        f.send(&[event(sync.arg(0), 0, &word(55))]);
        f.wire.update_layer(layer());
        assert!(f.wire.state.host.is_none());
        assert!(f.wire.desired_area.is_none());
    }

    #[cfg(all(feature = "native-protocols", feature = "desktop"))]
    #[test]
    fn full_popup_material_requires_exact_configured_logical_geometry() {
        let material = lawn_toolkit::ui::popup_glass::popup_glass(true);
        let body = PopupGlassSpec::full_viewport(330., 240., 16, material).unwrap();
        assert_eq!(
            body.area,
            StatusArea {
                x: 0,
                y: 0,
                width: 330,
                height: 240
            }
        );
        assert_eq!(body.radius, 16);
        assert!(body.matches_full_extent(330, 240));
        assert!(!body.matches_full_extent(330, 239));
        assert!(!body.matches_full_extent(331, 240));
        assert!(PopupGlassSpec::full_viewport(330.5, 240., 16, material).is_none());
        assert!(PopupGlassSpec::full_viewport(0., 240., 16, material).is_none());
        assert!(PopupGlassSpec::full_viewport(330., f32::INFINITY, 16, material).is_none());
        assert!(PopupGlassSpec::full_viewport(i32::MAX as f32, 240., 16, material).is_none());
    }

    #[cfg(all(feature = "native-protocols", feature = "desktop"))]
    #[test]
    fn actual_popup_glass_wire_uses_exact_surface_material_and_opaque_fallback() {
        let mut f = Fixture::new();
        assert!(f.wire.state.glass.available());
        let surface = f.typed_surface();
        let target = surface.id().protocol_id();
        let mut material = lawn_toolkit::ui::popup_glass::popup_glass(true);
        let spec = PopupGlassSpec {
            area: StatusArea {
                x: 4,
                y: 4,
                width: 220,
                height: 180,
            },
            radius: 20,
            material,
        };
        // This fixture checks real wire bytes, not the native ancestry proof
        // that production obtains from GPUI's actual AnchoredPopup object.
        assert!(
            f.wire
                .state
                .glass
                .apply(&surface, 228, 188, true, Some(spec))
        );
        assert!(f.wire.flush());
        let set = request(&mut f.peer);
        assert_eq!((set.object, set.opcode), (f.blur, 1));
        assert_eq!(
            (0..6).map(|i| set.arg(i)).collect::<Vec<_>>(),
            vec![target, 4, 4, 220, 180, 20]
        );
        for opcode in [5, 6, 7, 10, 11, 3] {
            let r = request(&mut f.peer);
            assert_eq!((r.object, r.opcode, r.arg(0)), (f.blur, opcode, target));
            if opcode == 7 {
                assert_eq!(
                    r.arg(1),
                    (material.tint_red * 256.).round_ties_even() as u32
                );
                assert_eq!(
                    r.arg(4),
                    (material.tint_alpha * 256.).round_ties_even() as u32
                );
            }
            if opcode == 5 {
                assert_eq!(
                    r.arg(1),
                    (material.blur_sigma * 256.).round_ties_even() as u32
                );
            }
        }
        assert!(
            f.wire
                .state
                .glass
                .apply(&surface, 228, 188, true, Some(spec))
        );
        assert!(f.wire.flush());
        f.peer.set_nonblocking(true).unwrap();
        assert_eq!(
            f.peer.read(&mut [0u8; 1]).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        f.peer.set_nonblocking(false).unwrap();
        // Invalid material clears the existing effect instead of tearing down
        // the Wayland connection or pretending to have a glass surface.
        material.ior = f64::NAN;
        assert!(!f.wire.state.glass.apply(
            &surface,
            228,
            188,
            true,
            Some(PopupGlassSpec { material, ..spec })
        ));
        assert!(f.wire.flush());
        let glass = request(&mut f.peer);
        let blur = request(&mut f.peer);
        assert_eq!(
            (glass.object, glass.opcode, glass.arg(0)),
            (f.blur, 4, target)
        );
        assert_eq!((blur.object, blur.opcode, blur.arg(0)), (f.blur, 2, target));
        assert!(
            !f.wire
                .state
                .glass
                .apply(&surface, 228, 188, false, Some(spec))
        );
        assert!(
            !f.wire
                .state
                .glass
                .apply(&surface, 100, 100, true, Some(spec))
        );
        let registry = f.wire._registry.id().protocol_id();
        f.send(&[event(registry, 1, &word(13))]);
        assert!(!f.wire.state.glass.available());
        let destroy = request(&mut f.peer);
        assert_eq!((destroy.object, destroy.opcode), (f.blur, 0));
        assert!(
            !f.wire
                .state
                .glass
                .apply(&surface, 228, 188, true, Some(spec))
        );
    }

    #[test]
    fn actual_idle_transport_eof_retires_all_guest_bindings() {
        let mut f = Fixture::new();
        assert!(f.wire.is_connected());
        f.send(&[f.menu_begin(1, "Fixture", 0), f.menu_done(1)]);
        assert!(f.wire.state.snapshot.menu.is_some());
        // Real transport closure without a new protocol message or activity.
        // This is terminal, unlike a secure empty appearance snapshot.
        f.peer.shutdown(std::net::Shutdown::Both).unwrap();
        assert!(f.wire.connection.prepare_read().unwrap().read().is_err());
        assert!(!f.wire.is_connected());
        assert!(!f.wire.dispatch_pending());
        assert!(f.wire.state.snapshot.menu.is_none());
        assert!(f.wire.state.menu.is_none());
        assert!(f.wire.state.appearance.is_none());
        assert!(f.wire.state.manager.is_none());
        #[cfg(all(feature = "native-protocols", feature = "desktop"))]
        assert!(!f.wire.state.glass.available());
    }

    #[test]
    fn malformed_menu_tree_and_duplicate_order_fail_closed() {
        let mut build = MenuBuild::new(1, "Broken".into(), 1, 0);
        let item = |id, parent| MenuItem {
            id,
            parent,
            position: 0,
            label: String::new(),
            icon_name: String::new(),
            shortcut: String::new(),
            flags: 11,
            role: 0,
            toggle: 0,
            toggle_state: 0,
        };
        build.push(item(1, 2));
        build.push(item(2, 1));
        assert!(build.finish(1).is_none());
        let mut build = MenuBuild::new(2, "Broken".into(), 1, 0);
        build.push(item(1, 0));
        build.push(item(2, 0));
        assert!(build.finish(2).is_none());
    }
}

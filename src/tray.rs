// SPDX-License-Identifier: MIT
//! Conventional StatusNotifierItem host and DBusMenu consumer.
//! Independent from compositor-specific Wayland status surfaces.
use async_channel::{Receiver, Sender};
use futures_lite::{StreamExt, future, stream};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use zbus::{
    Connection, MatchRule, Message, MessageStream,
    connection::Builder as ConnectionBuilder,
    fdo::{self, DBusProxy, RequestNameFlags, RequestNameReply},
    message::{Header, Type},
    names::BusName,
    object_server::SignalEmitter,
    zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Structure},
};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU: &str = "com.canonical.dbusmenu";
const DBUS: &str = "org.freedesktop.DBus";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const MAX_ITEMS: usize = 128;
const MAX_MENU_ENTRIES: usize = 1024;
const MAX_MENU_DEPTH: usize = 16;
const MAX_ICON_SIDE: usize = 512;
const MAX_TEXT_LEN: usize = 512;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ItemId {
    pub owner: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconPixmap {
    pub width: u32,
    pub height: u32,
    /// Straight RGBA, converted from network-order SNI ARGB.
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: ItemId,
    pub title: String,
    pub status: String,
    pub icon_name: String,
    pub icon_pixmap: Option<IconPixmap>,
    pub menu_path: Option<String>,
    pub item_is_menu: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuEntry {
    pub id: i32,
    pub label: String,
    pub enabled: bool,
    pub visible: bool,
    pub separator: bool,
    pub toggle_state: Option<i32>,
    pub toggle_type: String,
    pub icon_name: String,
    pub has_submenu: bool,
    pub children: Vec<MenuEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    pub item: ItemId,
    pub path: String,
    pub revision: u32,
    /// Local open/update generation, not supplied by an untrusted producer.
    pub generation: u64,
    pub entries: Vec<MenuEntry>,
}
impl Menu {
    fn same_wire_content(&self, other: &Self) -> bool {
        self.item == other.item
            && self.path == other.path
            && self.revision == other.revision
            && self.entries == other.entries
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Availability {
    Unavailable(String),
    Ready,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub availability: Availability,
    pub items: Vec<Item>,
    pub menu: Option<Menu>,
    pub error: Option<String>,
}
impl Snapshot {
    fn unavailable(reason: impl Into<String>) -> Self {
        Self {
            availability: Availability::Unavailable(reason.into()),
            items: Vec::new(),
            menu: None,
            error: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Activate {
        id: ItemId,
        x: i32,
        y: i32,
    },
    SecondaryActivate {
        id: ItemId,
        x: i32,
        y: i32,
    },
    ContextMenu {
        id: ItemId,
        x: i32,
        y: i32,
    },
    OpenMenu {
        id: ItemId,
    },
    OpenSubmenu {
        id: ItemId,
        item_id: i32,
        generation: u64,
    },
    MenuEvent {
        id: ItemId,
        item_id: i32,
        generation: u64,
    },
    /// Release only the exact menu generation displayed by a retiring popup.
    CloseMenuGeneration {
        generation: u64,
    },
    /// Explicit current owner dismissal.
    CloseMenu,
    Stop,
}

pub struct Tray {
    pub states: Receiver<Snapshot>,
    pub commands: Sender<Command>,
}
impl Tray {
    pub fn start() -> Self {
        Self::start_inner(None)
    }

    /// Run against a caller-supplied isolated bus, never fall back to the
    /// user's real session bus on failure.
    pub fn start_at_address(address: String) -> Self {
        Self::start_inner(Some(address))
    }

    fn start_inner(address: Option<String>) -> Self {
        let (state_tx, states) = async_channel::bounded(1);
        let (commands, command_rx) = async_channel::bounded(32);
        let _ = state_tx.force_send(Snapshot::unavailable("Connecting to session bus"));
        let error_tx = state_tx.clone();
        let thread = std::thread::Builder::new()
            .name("lawn-panel-sni".into())
            .spawn(move || {
                async_io::block_on(async {
                    if let Err(error) = run(address, state_tx.clone(), command_rx).await {
                        let _ = state_tx.force_send(Snapshot::unavailable(error.to_string()));
                    }
                    state_tx.close();
                });
            });
        if let Err(error) = thread {
            let _ = error_tx.force_send(Snapshot::unavailable(error.to_string()));
            error_tx.close();
        }
        Self { states, commands }
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        // Closing the channel guarantees shutdown even if a hostile sender
        // filled the action queue; the worker observes closure and does not
        // rely on the UI thread blocking or joining.
        self.commands.close();
    }
}

type Result<T> = std::result::Result<T, zbus::Error>;
type Properties = HashMap<String, OwnedValue>;

fn text(value: Option<&OwnedValue>) -> String {
    let s = value.and_then(|v| <&str>::try_from(v).ok()).unwrap_or("");
    s.chars().take(MAX_TEXT_LEN).collect()
}
fn boolean(value: Option<&OwnedValue>, default: bool) -> bool {
    value
        .and_then(|v| bool::try_from(v).ok())
        .unwrap_or(default)
}
fn invalid(reason: &str) -> zbus::Error {
    zbus::Error::Failure(reason.to_owned())
}
fn owner_name(owner: &str) -> Result<BusName<'_>> {
    BusName::try_from(owner).map_err(Into::into)
}
async fn owner_of(conn: &Connection, name: &str) -> Result<String> {
    let proxy = DBusProxy::new(conn).await?;
    proxy
        .get_name_owner(owner_name(name)?)
        .await
        .map(|name| name.to_string())
        .map_err(Into::into)
}
fn split_registration(value: &str) -> Result<(&str, &str)> {
    let split = value.find('/').unwrap_or(value.len());
    let service = &value[..split];
    let path = if split == value.len() {
        ITEM_PATH
    } else {
        &value[split..]
    };
    owner_name(service)?;
    ObjectPath::try_from(path)?;
    Ok((service, path))
}

#[derive(Clone, Debug)]
struct Registered {
    service: String,
    owner: String,
    path: String,
}
impl Registered {
    fn wire(&self) -> String {
        format!("{}{}", self.owner, self.path)
    }
}
#[derive(Default)]
struct Watcher {
    items: BTreeMap<String, Registered>,
    hosts: BTreeSet<String>,
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    async fn register_status_notifier_item(
        &mut self,
        service: &str,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &Connection,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<()> {
        let sender = header
            .sender()
            .ok_or_else(|| fdo::Error::Failed("Missing sender".into()))?;
        let sender = sender.as_str();
        let (service, path) = if service.starts_with('/') {
            ObjectPath::try_from(service).map_err(|e| fdo::Error::InvalidArgs(e.to_string()))?;
            (sender, service)
        } else {
            owner_name(service).map_err(|e| fdo::Error::InvalidArgs(e.to_string()))?;
            if owner_of(conn, service)
                .await
                .map_err(|e| fdo::Error::Failed(e.to_string()))?
                != sender
            {
                return Err(fdo::Error::AccessDenied(
                    "Sender does not own service".into(),
                ));
            }
            (service, ITEM_PATH)
        };
        let entry = Registered {
            service: service.into(),
            owner: sender.into(),
            path: path.into(),
        };
        let key = entry.wire();
        if self.items.contains_key(&key) {
            return Ok(());
        }
        if self.items.len() >= MAX_ITEMS {
            return Err(fdo::Error::LimitsExceeded("Too many items".into()));
        }
        self.items.insert(key.clone(), entry);
        Self::status_notifier_item_registered(&emitter, &key).await?;
        self.registered_status_notifier_items_changed(&emitter)
            .await?;
        Ok(())
    }

    async fn register_status_notifier_host(
        &mut self,
        service: &str,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &Connection,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> fdo::Result<()> {
        let sender = header
            .sender()
            .ok_or_else(|| fdo::Error::Failed("Missing sender".into()))?;
        if owner_of(conn, service)
            .await
            .map_err(|e| fdo::Error::Failed(e.to_string()))?
            != sender.as_str()
        {
            return Err(fdo::Error::AccessDenied(
                "Sender does not own host name".into(),
            ));
        }
        let first = self.hosts.is_empty();
        self.hosts.insert(sender.to_string());
        if first {
            Self::status_notifier_host_registered(&emitter).await?;
            self.is_status_notifier_host_registered_changed(&emitter)
                .await?;
        }
        Ok(())
    }

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.items.keys().cloned().collect()
    }
    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        !self.hosts.is_empty()
    }
    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }

    #[zbus(signal)]
    async fn status_notifier_item_registered(
        emitter: &SignalEmitter<'_>,
        service: &str,
    ) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn status_notifier_item_unregistered(
        emitter: &SignalEmitter<'_>,
        service: &str,
    ) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn status_notifier_host_registered(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn status_notifier_host_unregistered(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}
impl Watcher {
    async fn lost_owner(
        &mut self,
        name: &str,
        old: &str,
        emitter: &SignalEmitter<'_>,
    ) -> Result<()> {
        let removed: Vec<_> = self
            .items
            .iter()
            .filter(|(_, v)| (name == v.owner || name == v.service) && old == v.owner)
            .map(|(k, _)| k.clone())
            .collect();
        for key in &removed {
            self.items.remove(key);
            Self::status_notifier_item_unregistered(emitter, key).await?;
        }
        if !removed.is_empty() {
            self.registered_status_notifier_items_changed(emitter)
                .await?;
        }
        if name == old && self.hosts.remove(old) && self.hosts.is_empty() {
            Self::status_notifier_host_unregistered(emitter).await?;
            self.is_status_notifier_host_registered_changed(emitter)
                .await?;
        }
        Ok(())
    }
}
async fn all_properties(
    conn: &Connection,
    owner: &str,
    path: &str,
    interface: &str,
) -> Result<Properties> {
    conn.call_method(Some(owner), path, Some(PROPERTIES), "GetAll", &(interface,))
        .await?
        .body()
        .deserialize()
}

fn pixmap(value: Option<&OwnedValue>) -> Option<IconPixmap> {
    let values: Vec<(i32, i32, Vec<u8>)> = value?.clone().try_into().ok()?;
    let (width, height, bytes) = values
        .into_iter()
        .filter_map(|(w, h, b)| {
            let w = usize::try_from(w).ok()?;
            let h = usize::try_from(h).ok()?;
            if w == 0
                || h == 0
                || w > MAX_ICON_SIDE
                || h > MAX_ICON_SIDE
                || w.checked_mul(h)?.checked_mul(4)? != b.len()
            {
                return None;
            }
            Some((w, h, b))
        })
        .min_by_key(|(w, h, _)| (w.max(h).abs_diff(32), w * h))?;
    let mut rgba = bytes;
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.rotate_left(1);
    }
    Some(IconPixmap {
        width: width as u32,
        height: height as u32,
        rgba,
    })
}
async fn read_item(conn: &Connection, id: ItemId) -> Result<Item> {
    let p = all_properties(conn, &id.owner, &id.path, ITEM).await?;
    let status = text(p.get("Status"));
    if !matches!(status.as_str(), "Active" | "Passive" | "NeedsAttention") {
        return Err(invalid(
            "Status notifier supplied an invalid or absent Status",
        ));
    }
    let title = text(p.get("Title"));
    let title = if title.is_empty() {
        text(p.get("Id"))
    } else {
        title
    };
    let icon = if status == "NeedsAttention" {
        "AttentionIconName"
    } else {
        "IconName"
    };
    let icon_name = text(p.get(icon));
    let icon_name = if icon_name.is_empty() {
        text(p.get("IconName"))
    } else {
        icon_name
    };
    let attention = if status == "NeedsAttention" {
        pixmap(p.get("AttentionIconPixmap"))
    } else {
        None
    };
    let menu_path = p
        .get("Menu")
        .and_then(|v| OwnedObjectPath::try_from(v.clone()).ok())
        .map(|path| path.to_string())
        .filter(|path| path != "/" && path != "/NO_DBUSMENU");
    Ok(Item {
        id,
        title,
        status,
        icon_name,
        icon_pixmap: attention.or_else(|| pixmap(p.get("IconPixmap"))),
        menu_path,
        item_is_menu: boolean(p.get("ItemIsMenu"), false),
    })
}

type Layout = (i32, Properties, Vec<OwnedValue>);
fn entry_from_layout(
    layout: Layout,
    depth: usize,
    budget: &mut usize,
    seen: &mut BTreeSet<i32>,
) -> Result<MenuEntry> {
    if depth > MAX_MENU_DEPTH || *budget == 0 {
        return Err(invalid("DBusMenu layout exceeds limits"));
    }
    *budget -= 1;
    let (id, p, children) = layout;
    if !seen.insert(id) {
        return Err(invalid("Duplicate DBusMenu item id"));
    }
    let mut parsed = Vec::with_capacity(children.len().min(MAX_MENU_ENTRIES));
    for child in children {
        let structure = Structure::try_from(child)?;
        parsed.push(entry_from_layout(
            structure.try_into()?,
            depth + 1,
            budget,
            seen,
        )?);
    }
    Ok(MenuEntry {
        id,
        label: text(p.get("label")),
        enabled: boolean(p.get("enabled"), true),
        visible: boolean(p.get("visible"), true),
        separator: text(p.get("type")) == "separator",
        toggle_state: p.get("toggle-state").and_then(|v| i32::try_from(v).ok()),
        toggle_type: text(p.get("toggle-type")),
        icon_name: text(p.get("icon-name")),
        has_submenu: !parsed.is_empty() || text(p.get("children-display")) == "submenu",
        children: parsed,
    })
}
async fn read_menu(conn: &Connection, item: &Item, about_to_show: bool) -> Result<Menu> {
    let path = item
        .menu_path
        .as_ref()
        .ok_or_else(|| invalid("Item has no DBusMenu"))?;
    if about_to_show {
        conn.call_method(
            Some(item.id.owner.as_str()),
            path.as_str(),
            Some(MENU),
            "AboutToShow",
            &(0_i32,),
        )
        .await?;
    }
    let fields = vec![
        "label",
        "enabled",
        "visible",
        "type",
        "toggle-state",
        "toggle-type",
        "icon-name",
        "children-display",
    ];
    let reply = conn
        .call_method(
            Some(item.id.owner.as_str()),
            path.as_str(),
            Some(MENU),
            "GetLayout",
            &(0_i32, -1_i32, fields),
        )
        .await?;
    let (revision, layout): (u32, Layout) = reply.body().deserialize()?;
    let mut budget = MAX_MENU_ENTRIES;
    let root = entry_from_layout(layout, 0, &mut budget, &mut BTreeSet::new())?;
    if root.id != 0 {
        return Err(invalid("DBusMenu returned a non-root layout"));
    }
    Ok(Menu {
        item: item.id.clone(),
        path: path.clone(),
        revision,
        generation: 0, // Assigned only by the local Host.
        entries: root.children,
    })
}
fn submenu_actionable(entries: &[MenuEntry], id: i32) -> bool {
    entries.iter().any(|entry| {
        entry.visible
            && entry.enabled
            && !entry.separator
            && ((entry.id == id && entry.has_submenu) || submenu_actionable(&entry.children, id))
    })
}
fn actionable(entries: &[MenuEntry], id: i32) -> bool {
    entries.iter().any(|entry| {
        entry.visible
            && entry.enabled
            && ((entry.id == id
                && !entry.separator
                && !entry.has_submenu
                && entry.children.is_empty())
                || actionable(&entry.children, id))
    })
}

struct Host {
    name: String,
    own_watcher: bool,
    watcher_owner: Option<String>,
    registrations: BTreeMap<ItemId, String>,
    snapshot: Snapshot,
    menu_generation: u64,
}
impl Host {
    fn new(name: String) -> Self {
        Self {
            name,
            own_watcher: false,
            watcher_owner: None,
            registrations: BTreeMap::new(),
            snapshot: Snapshot::unavailable("Waiting for status notifier watcher"),
            menu_generation: 0,
        }
    }
    fn publish_menu(&mut self, mut menu: Menu) {
        self.menu_generation = self
            .menu_generation
            .checked_add(1)
            .expect("tray menu generation exhausted");
        menu.generation = self.menu_generation;
        self.snapshot.menu = Some(menu);
    }
    async fn ensure_watcher(&mut self, conn: &Connection) -> Result<()> {
        let dbus = DBusProxy::new(conn).await?;
        if !dbus.name_has_owner(owner_name(WATCHER)?).await? && !self.own_watcher {
            conn.object_server()
                .at(WATCHER_PATH, Watcher::default())
                .await?;
            let result = conn
                .request_name_with_flags(WATCHER, RequestNameFlags::DoNotQueue.into())
                .await;
            self.own_watcher = matches!(
                &result,
                Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner)
            );
            if !self.own_watcher {
                conn.object_server()
                    .remove::<Watcher, _>(WATCHER_PATH)
                    .await?;
            }
            // Another host may acquire the name between NameHasOwner and
            // RequestName. Continue using the actual owner; never replace.
            if result.is_err() && !dbus.name_has_owner(owner_name(WATCHER)?).await? {
                result?;
            }
        }
        let actual = owner_of(conn, WATCHER).await?;
        if self.watcher_owner.as_ref() != Some(&actual) {
            self.registrations.clear();
            self.snapshot.menu = None;
            conn.call_method(
                Some(actual.as_str()),
                WATCHER_PATH,
                Some(WATCHER),
                "RegisterStatusNotifierHost",
                &(self.name.as_str(),),
            )
            .await?;
            self.watcher_owner = Some(actual);
        }
        self.refresh(conn).await
    }
    async fn refresh(&mut self, conn: &Connection) -> Result<()> {
        let owner = self
            .watcher_owner
            .as_ref()
            .ok_or_else(|| invalid("No watcher"))?;
        let props = all_properties(conn, owner, WATCHER_PATH, WATCHER).await?;
        let registered: Vec<String> = props
            .get("RegisteredStatusNotifierItems")
            .ok_or_else(|| invalid("Watcher did not return item list"))?
            .clone()
            .try_into()?;
        let mut registrations = BTreeMap::new();
        let mut items = Vec::new();
        let mut failures = Vec::new();
        if registered.len() > MAX_ITEMS {
            failures.push("Watcher item count exceeds limit".to_owned());
        }
        for wire in registered.into_iter().take(MAX_ITEMS) {
            let result = async {
                let (service, path) = split_registration(&wire)?;
                let owner = owner_of(conn, service).await?;
                let id = ItemId {
                    owner,
                    path: path.to_owned(),
                };
                if registrations.contains_key(&id) {
                    return Ok::<_, zbus::Error>(());
                }
                registrations.insert(id.clone(), service.to_string());
                items.push(read_item(conn, id).await?);
                Ok(())
            }
            .await;
            if let Err(error) = result {
                failures.push(format!("Unreadable status item: {error}"));
            }
        }
        if self.snapshot.menu.as_ref().is_some_and(|menu| {
            !items.iter().any(|item| {
                item.id == menu.item
                    && item.status != "Passive"
                    && item.menu_path.as_deref() == Some(menu.path.as_str())
            })
        }) {
            self.snapshot.menu = None;
        }
        self.registrations = registrations;
        self.snapshot.availability = Availability::Ready;
        self.snapshot.items = items;
        self.snapshot.error = failures.first().cloned();
        Ok(())
    }
    fn item_at(&self, id: &ItemId) -> Result<&Item> {
        self.snapshot
            .items
            .iter()
            .find(|item| &item.id == id)
            .ok_or_else(|| invalid("Status item no longer exists"))
    }
    async fn handle_command(&mut self, conn: &Connection, cmd: Command) -> Result<()> {
        match cmd {
            Command::OpenMenu { id } => {
                self.snapshot.menu = None;
                let item = self.item_at(&id)?;
                if item.status == "Passive" {
                    return Err(invalid("Status item not visible"));
                }
                let menu = read_menu(conn, item, true).await?;
                self.publish_menu(menu);
            }
            Command::OpenSubmenu {
                id,
                item_id,
                generation,
            } => {
                self.item_at(&id)?;
                let expected = self
                    .snapshot
                    .menu
                    .as_ref()
                    .filter(|menu| menu.item == id && menu.generation == generation)
                    .cloned()
                    .ok_or_else(|| invalid("Menu generation is no longer open"))?;
                if !submenu_actionable(&expected.entries, item_id) {
                    return Err(invalid("Menu submenu is hidden, disabled or missing"));
                }
                let item = read_item(conn, id.clone()).await?;
                if item.status == "Passive"
                    || item.menu_path.as_deref() != Some(expected.path.as_str())
                {
                    self.snapshot.menu = None;
                    return Err(invalid("Menu path or visibility changed"));
                }
                let observed = read_menu(conn, &item, false).await?;
                if !expected.same_wire_content(&observed) {
                    self.publish_menu(observed);
                    return Err(invalid("Menu changed; choose a current entry"));
                }
                // Actual DBusMenu lazy submenu preparation only; no clicked Event.
                conn.call_method(
                    Some(id.owner.as_str()),
                    expected.path.as_str(),
                    Some(MENU),
                    "AboutToShow",
                    &(item_id,),
                )
                .await?;
                let observed = read_menu(conn, &item, false).await?;
                if !expected.same_wire_content(&observed) {
                    self.publish_menu(observed);
                }
            }
            Command::MenuEvent {
                id,
                item_id,
                generation,
            } => {
                self.item_at(&id)?;
                let expected = self
                    .snapshot
                    .menu
                    .as_ref()
                    .filter(|menu| menu.item == id && menu.generation == generation)
                    .cloned()
                    .ok_or_else(|| invalid("Menu generation is no longer open"))?;
                if !actionable(&expected.entries, item_id) {
                    return Err(invalid(
                        "Menu entry is hidden, disabled, missing or a submenu",
                    ));
                }
                // A user click gets one fresh read from the exact unique
                // producer. No polling and no replay after an ambiguous write.
                let item = read_item(conn, id.clone()).await?;
                if item.status == "Passive"
                    || item.menu_path.as_deref() != Some(expected.path.as_str())
                {
                    self.snapshot.menu = None;
                    return Err(invalid("Menu path or visibility changed"));
                }
                let observed = read_menu(conn, &item, false).await?;
                if !expected.same_wire_content(&observed) {
                    self.publish_menu(observed);
                    return Err(invalid("Menu changed; choose a current entry"));
                }
                // The DBusMenu Event signature has no revision field. This
                // prevents observed staleness, but remote owners can still
                // change immediately after the read; no atomic claim.
                conn.call_method(
                    Some(id.owner.as_str()),
                    expected.path.as_str(),
                    Some(MENU),
                    "Event",
                    &(item_id, "clicked", zbus::zvariant::Value::I32(0), 0_u32),
                )
                .await?;
                self.snapshot.menu = None;
            }
            Command::CloseMenuGeneration { generation } => {
                if self
                    .snapshot
                    .menu
                    .as_ref()
                    .is_some_and(|menu| menu.generation == generation)
                {
                    self.snapshot.menu = None;
                }
            }
            Command::CloseMenu => self.snapshot.menu = None,
            Command::Activate { ref id, x, y }
            | Command::SecondaryActivate { ref id, x, y }
            | Command::ContextMenu { ref id, x, y } => {
                let method = match &cmd {
                    Command::Activate { .. } => "Activate",
                    Command::SecondaryActivate { .. } => "SecondaryActivate",
                    _ => "ContextMenu",
                };
                self.item_at(id)?;
                conn.call_method(
                    Some(id.owner.as_str()),
                    id.path.as_str(),
                    Some(ITEM),
                    method,
                    &(x, y),
                )
                .await?;
            }
            Command::Stop => {}
        }
        Ok(())
    }
    async fn handle_signal(&mut self, conn: &Connection, msg: Message) -> Result<()> {
        let h = msg.header();
        let sender = h.sender().map(|v| v.as_str()).unwrap_or("");
        let interface = h.interface().map(|v| v.as_str()).unwrap_or("");
        let member = h.member().map(|v| v.as_str()).unwrap_or("");
        if interface == DBUS && member == "NameOwnerChanged" {
            let (name, old, new): (String, String, String) = msg.body().deserialize()?;
            if self.own_watcher && !old.is_empty() {
                let iface = conn
                    .object_server()
                    .interface::<_, Watcher>(WATCHER_PATH)
                    .await?;
                iface
                    .get_mut()
                    .await
                    .lost_owner(&name, &old, iface.signal_emitter())
                    .await?;
            }
            if name == WATCHER {
                if self.watcher_owner.as_deref() != Some(&new) {
                    return self.ensure_watcher(conn).await;
                }
            } else if self
                .registrations
                .iter()
                .any(|(id, service)| service == &name || id.owner == name)
            {
                return self.refresh(conn).await;
            }
        } else if interface == WATCHER
            && self.watcher_owner.as_deref() == Some(sender)
            && matches!(
                member,
                "StatusNotifierItemRegistered" | "StatusNotifierItemUnregistered"
            )
        {
            return self.refresh(conn).await;
        } else if (interface == ITEM || interface == PROPERTIES)
            && let Some(path) = h.path().map(|v| v.as_str())
        {
            let id = ItemId {
                owner: sender.into(),
                path: path.into(),
            };
            if self.registrations.contains_key(&id) {
                match read_item(conn, id.clone()).await {
                    Ok(item) => {
                        if let Some(slot) =
                            self.snapshot.items.iter_mut().find(|slot| slot.id == id)
                        {
                            *slot = item;
                        } else {
                            self.snapshot.items.push(item);
                        }
                        self.snapshot.error = None;
                    }
                    Err(error) => {
                        self.snapshot.items.retain(|slot| slot.id != id);
                        self.snapshot.error = Some(format!("Unreadable status item: {error}"));
                    }
                }
                if self.snapshot.menu.as_ref().is_some_and(|menu| {
                    menu.item == id
                        && !self.snapshot.items.iter().any(|item| {
                            item.id == id
                                && item.status != "Passive"
                                && item.menu_path.as_deref() == Some(menu.path.as_str())
                        })
                }) {
                    self.snapshot.menu = None;
                }
            }
        } else if interface == MENU
            && matches!(member, "LayoutUpdated" | "ItemsPropertiesUpdated")
            && let Some(open) = self.snapshot.menu.as_ref()
        {
            let item = self.item_at(&open.item)?;
            if item.id.owner == sender && item.menu_path.as_deref() == h.path().map(|p| p.as_str())
            {
                let fresh = read_menu(conn, item, false).await;
                self.snapshot.menu = None;
                self.publish_menu(fresh?);
            }
        }
        Ok(())
    }
}

async fn subscribe(
    conn: &Connection,
    interface: &str,
    member: Option<&str>,
    property: Option<&str>,
) -> Result<MessageStream> {
    let mut rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface(interface)?;
    if interface == DBUS {
        rule = rule.sender(DBUS)?;
    }
    if let Some(member) = member {
        rule = rule.member(member)?;
    }
    if let Some(property) = property {
        rule = rule.arg(0, property)?;
    }
    MessageStream::for_match_rule(rule.build(), conn, Some(128)).await
}

async fn run(
    address: Option<String>,
    states: Sender<Snapshot>,
    commands: Receiver<Command>,
) -> Result<()> {
    let builder = match address {
        Some(address) => ConnectionBuilder::address(address.as_str())?,
        None => ConnectionBuilder::session()?,
    };
    let conn = builder
        .method_timeout(Duration::from_secs(2))
        .build()
        .await?;
    let ownership = subscribe(&conn, DBUS, Some("NameOwnerChanged"), None).await?;
    let watcher = subscribe(&conn, WATCHER, None, None).await?;
    let items = subscribe(&conn, ITEM, None, None).await?;
    let properties = subscribe(&conn, PROPERTIES, Some("PropertiesChanged"), Some(ITEM)).await?;
    let menus = subscribe(&conn, MENU, None, None).await?;
    let mut signals = stream::or(
        stream::or(ownership, watcher),
        stream::or(stream::or(items, properties), menus),
    );
    static NEXT_HOST: AtomicU64 = AtomicU64::new(0);
    let host_name = format!(
        "org.kde.StatusNotifierHost-{}-{}",
        std::process::id(),
        NEXT_HOST.fetch_add(1, Ordering::Relaxed)
    );
    conn.request_name_with_flags(host_name.as_str(), RequestNameFlags::DoNotQueue.into())
        .await?;
    let mut host = Host::new(host_name);
    if let Err(error) = host.ensure_watcher(&conn).await {
        host.snapshot = Snapshot::unavailable(error.to_string());
    }
    let mut previous = host.snapshot.clone();
    let _ = states.force_send(previous.clone());

    enum Input {
        Signal(Option<Result<Message>>),
        Command(Option<Command>),
    }
    loop {
        if commands.is_closed() {
            break;
        }
        let event = future::race(async { Input::Signal(signals.next().await) }, async {
            Input::Command(commands.recv().await.ok())
        })
        .await;
        if commands.is_closed() {
            break;
        }
        match event {
            Input::Signal(None) => return Err(invalid("Session bus signal stream closed")),
            Input::Signal(Some(Err(error))) => return Err(error),
            Input::Signal(Some(Ok(signal))) => {
                let watcher_update = {
                    let h = signal.header();
                    h.interface().is_some_and(|v| v.as_str() == DBUS)
                        && signal
                            .body()
                            .deserialize::<(String, String, String)>()
                            .is_ok_and(|(name, _, _)| name == WATCHER)
                };
                if let Err(error) = host.handle_signal(&conn, signal).await {
                    if watcher_update {
                        host.snapshot = Snapshot::unavailable(error.to_string());
                    } else {
                        host.snapshot.error = Some(error.to_string());
                    }
                }
            }
            Input::Command(None | Some(Command::Stop)) => break,
            Input::Command(Some(cmd)) => {
                host.snapshot.error = host
                    .handle_command(&conn, cmd)
                    .await
                    .err()
                    .map(|error| error.to_string());
            }
        }
        if previous != host.snapshot {
            previous = host.snapshot.clone();
            if states.force_send(previous.clone()).is_err() {
                break;
            }
        }
    }
    // Drop scoped session connection, releasing host/watcher names and all
    // match rules. No unrelated bus names or host configuration are modified.
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_registration_identity_and_paths() {
        assert_eq!(
            split_registration("org.example.Test").unwrap(),
            ("org.example.Test", ITEM_PATH)
        );
        assert_eq!(
            split_registration(":1.42/MenuItem").unwrap(),
            (":1.42", "/MenuItem")
        );
        assert!(split_registration("/NoOwner").is_err());
        assert!(split_registration("org.example.Test/bad-path").is_err());
    }
    #[test]
    fn only_visible_enabled_leaf_is_actionable() {
        let leaf = |id, visible, enabled| MenuEntry {
            id,
            label: String::new(),
            visible,
            enabled,
            separator: false,
            toggle_state: None,
            toggle_type: String::new(),
            icon_name: String::new(),
            has_submenu: false,
            children: vec![],
        };
        assert!(actionable(&[leaf(5, true, true)], 5));
        assert!(!actionable(&[leaf(5, false, true)], 5));
        assert!(!actionable(&[leaf(5, true, false)], 5));
        let mut parent = leaf(1, true, false);
        parent.children.push(leaf(5, true, true));
        assert!(!actionable(&[parent], 5));
    }
}

#[cfg(test)]
mod peer_tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicI32, Ordering},
    };
    use zbus::{Guid, connection::socket::Channel, zvariant::Value};

    const PATH: &str = "/StatusNotifierItem";
    const MENU_PATH: &str = "/Menu";
    struct WireItem {
        calls: Arc<AtomicI32>,
    }
    #[zbus::interface(name = "org.kde.StatusNotifierItem")]
    impl WireItem {
        #[zbus(property)]
        fn title(&self) -> &str {
            "Wire title"
        }
        #[zbus(property)]
        fn status(&self) -> &str {
            "Active"
        }
        #[zbus(property)]
        fn icon_name(&self) -> &str {
            "network"
        }
        #[zbus(property)]
        fn menu(&self) -> OwnedObjectPath {
            OwnedObjectPath::try_from(MENU_PATH).unwrap()
        }
        #[zbus(property)]
        fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
            vec![
                (1, 1, vec![128, 12, 34, 56]),
                (2, 3, vec![0; 9]),
                (-1, 1, vec![]),
            ]
        }
        fn activate(&self, x: i32, y: i32) {
            self.calls.store(x + y, Ordering::Release);
        }
        fn secondary_activate(&self, x: i32, y: i32) {
            self.calls.store(x - y, Ordering::Release);
        }
        fn context_menu(&self, x: i32, y: i32) {
            self.calls.store(x * y, Ordering::Release);
        }
    }
    struct WireMenu {
        events: Arc<AtomicI32>,
        revision: Arc<std::sync::atomic::AtomicU32>,
    }
    #[zbus::interface(name = "com.canonical.dbusmenu")]
    impl WireMenu {
        fn about_to_show(&self, id: i32) -> bool {
            assert_eq!(id, 0);
            false
        }
        fn get_layout(&self, id: i32, _depth: i32, _properties: Vec<String>) -> (u32, Layout) {
            assert_eq!(id, 0);
            let revision = self.revision.load(Ordering::Acquire);
            let p = HashMap::from([(
                "label".to_owned(),
                OwnedValue::try_from(Value::from(if revision == 1 {
                    "Wire entry"
                } else {
                    "Replacement"
                }))
                .unwrap(),
            )]);
            let child = (7_i32, p, Vec::<OwnedValue>::new());
            (
                revision,
                (
                    0,
                    HashMap::new(),
                    vec![OwnedValue::try_from(Value::new(child)).unwrap()],
                ),
            )
        }
        fn event(&self, id: i32, event: &str, _data: OwnedValue, _timestamp: u32) {
            assert_eq!(event, "clicked");
            self.events.store(id, Ordering::Release);
        }
    }
    #[test]
    fn actual_peer_item_property_action_and_menu_wire() {
        async_io::block_on(async {
            let (a, b) = Channel::pair();
            let guid = Guid::generate();
            let calls = Arc::new(AtomicI32::new(0));
            let events = Arc::new(AtomicI32::new(0));
            let revision = Arc::new(std::sync::atomic::AtomicU32::new(1));
            let server = ConnectionBuilder::authenticated_socket(a, guid.clone())
                .unwrap()
                .p2p()
                .unique_name(":1.2")
                .unwrap()
                .method_timeout(Duration::from_secs(2))
                .serve_at(
                    PATH,
                    WireItem {
                        calls: calls.clone(),
                    },
                )
                .unwrap()
                .serve_at(
                    MENU_PATH,
                    WireMenu {
                        events: events.clone(),
                        revision: revision.clone(),
                    },
                )
                .unwrap()
                .build()
                .await
                .unwrap();
            let client = ConnectionBuilder::authenticated_socket(b, guid)
                .unwrap()
                .p2p()
                .unique_name(":1.3")
                .unwrap()
                .method_timeout(Duration::from_secs(2))
                .build()
                .await
                .unwrap();
            let id = ItemId {
                owner: ":1.2".into(),
                path: PATH.into(),
            };
            let item = read_item(&client, id.clone()).await.unwrap();
            assert_eq!(item.title, "Wire title");
            assert_eq!(item.icon_name, "network");
            assert_eq!(item.icon_pixmap.unwrap().rgba, [12, 34, 56, 128]);
            let mut host = Host::new("org.kde.StatusNotifierHost-Tests".into());
            host.snapshot.availability = Availability::Ready;
            host.snapshot
                .items
                .push(read_item(&client, id.clone()).await.unwrap());
            host.handle_command(
                &client,
                Command::Activate {
                    id: id.clone(),
                    x: 10,
                    y: 20,
                },
            )
            .await
            .unwrap();
            assert_eq!(calls.load(Ordering::Acquire), 30);
            host.handle_command(
                &client,
                Command::SecondaryActivate {
                    id: id.clone(),
                    x: 15,
                    y: 7,
                },
            )
            .await
            .unwrap();
            assert_eq!(calls.load(Ordering::Acquire), 8);
            host.handle_command(
                &client,
                Command::ContextMenu {
                    id: id.clone(),
                    x: 2,
                    y: 11,
                },
            )
            .await
            .unwrap();
            assert_eq!(calls.load(Ordering::Acquire), 22);
            host.handle_command(&client, Command::OpenMenu { id: id.clone() })
                .await
                .unwrap();
            let generation = host.snapshot.menu.as_ref().unwrap().generation;
            assert_eq!(
                host.snapshot.menu.as_ref().unwrap().entries[0].label,
                "Wire entry"
            );
            assert!(
                host.handle_command(
                    &client,
                    Command::MenuEvent {
                        id: id.clone(),
                        item_id: 99,
                        generation,
                    }
                )
                .await
                .is_err()
            );
            // The remote menu can replace the label/meaning at the same id
            // before its signal is dispatched by our worker. Re-query rejects
            // the old displayed generation before sending an Event.
            revision.store(2, Ordering::Release);
            assert!(
                host.handle_command(
                    &client,
                    Command::MenuEvent {
                        id: id.clone(),
                        item_id: 7,
                        generation,
                    }
                )
                .await
                .is_err()
            );
            assert_eq!(events.load(Ordering::Acquire), 0);
            let current = host.snapshot.menu.as_ref().unwrap();
            assert_eq!(current.revision, 2);
            assert_eq!(current.entries[0].label, "Replacement");
            assert_ne!(current.generation, generation);
            let current_generation = current.generation;
            host.handle_command(&client, Command::CloseMenuGeneration { generation })
                .await
                .unwrap();
            assert_eq!(
                host.snapshot.menu.as_ref().unwrap().generation,
                current_generation
            );
            assert!(
                host.handle_command(
                    &client,
                    Command::MenuEvent {
                        id: id.clone(),
                        item_id: 7,
                        generation,
                    }
                )
                .await
                .is_err()
            );
            assert_eq!(events.load(Ordering::Acquire), 0);
            host.handle_command(
                &client,
                Command::MenuEvent {
                    id: id.clone(),
                    item_id: 7,
                    generation: current_generation,
                },
            )
            .await
            .unwrap();
            assert_eq!(events.load(Ordering::Acquire), 7);
            assert!(host.snapshot.menu.is_none());
            host.snapshot.items.clear();
            assert!(
                host.handle_command(&client, Command::Activate { id, x: 1, y: 2 })
                    .await
                    .is_err()
            );
            drop(server);
        });
    }
}

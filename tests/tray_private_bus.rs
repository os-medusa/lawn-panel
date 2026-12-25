#![cfg(feature = "tray")]
// SPDX-License-Identifier: MIT
//! Actual SNI and DBusMenu fake applications on private dbus-daemon sockets.
use lawn_panel::tray::{Availability, Command, Snapshot, Tray};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader},
    process::{Child, Command as Process, Stdio},
    sync::{
        Arc,
        atomic::{AtomicI32, AtomicU64, Ordering},
    },
    time::Duration,
};
use zbus::{
    Connection,
    connection::Builder,
    zvariant::{OwnedObjectPath, OwnedValue, Value},
};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/Menu";

struct PrivateBus {
    child: Child,
    address: String,
}
impl PrivateBus {
    fn launch() -> Self {
        let mut child = Process::new("dbus-daemon")
            .args([
                "--session",
                "--nofork",
                "--print-address=1",
                "--address=unix:tmpdir=/tmp",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("dbus-daemon for isolated test");
        let mut address = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        if !address.starts_with("unix:") {
            let _ = child.kill();
            let _ = child.wait();
            panic!("isolated bus address absent");
        }
        Self {
            child,
            address: address.trim().to_string(),
        }
    }
    async fn connect(&self) -> Connection {
        Builder::address(self.address.as_str())
            .unwrap()
            .method_timeout(Duration::from_secs(2))
            .build()
            .await
            .unwrap()
    }
}
impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct FakeItem {
    title: String,
    activations: Arc<AtomicI32>,
}
#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl FakeItem {
    #[zbus(property)]
    fn status(&self) -> String {
        "Active".into()
    }
    #[zbus(property)]
    fn title(&self) -> String {
        self.title.clone()
    }
    #[zbus(property)]
    fn id(&self) -> String {
        "example".into()
    }
    #[zbus(property)]
    fn icon_name(&self) -> String {
        "application-x-executable".into()
    }
    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<(i32, i32, Vec<u8>)> {
        vec![(1, 1, vec![255, 12, 23, 34])]
    }
    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from(MENU_PATH).unwrap()
    }
    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }
    fn activate(&self, x: i32, y: i32) {
        self.activations.store(x + y, Ordering::Release);
    }
    fn secondary_activate(&self, x: i32, y: i32) {
        self.activations.store(x - y, Ordering::Release);
    }
    fn context_menu(&self, x: i32, y: i32) {
        self.activations.store(x * y, Ordering::Release);
    }
    #[zbus(signal)]
    async fn new_title(emitter: &zbus::object_server::SignalEmitter<'_>) -> zbus::Result<()>;
}
type Layout = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

struct FakeMenu {
    events: Arc<AtomicI32>,
}
#[zbus::interface(name = "com.canonical.dbusmenu")]
impl FakeMenu {
    fn about_to_show(&self, id: i32) -> bool {
        assert_eq!(id, 0);
        false
    }
    fn get_layout(&self, parent_id: i32, _depth: i32, _properties: Vec<String>) -> (u32, Layout) {
        assert_eq!(parent_id, 0);
        let mut p = HashMap::new();
        p.insert(
            "label".to_string(),
            OwnedValue::try_from(Value::from("Open example")).unwrap(),
        );
        let child = (7_i32, p, Vec::<OwnedValue>::new());
        (
            1,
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

async fn await_snapshot(tray: &Tray, predicate: impl Fn(&Snapshot) -> bool) -> Snapshot {
    futures_lite::future::race(
        async {
            loop {
                let snapshot = tray
                    .states
                    .recv()
                    .await
                    .expect("tray worker unexpectedly stopped");
                if predicate(&snapshot) {
                    return snapshot;
                }
                if let Some(error) = snapshot.error {
                    eprintln!("tray diagnostic: {error}");
                }
            }
        },
        async {
            async_io::Timer::after(Duration::from_secs(10)).await;
            panic!("tray state not delivered");
        },
    )
    .await
}

async fn wait_action(value: &AtomicI32, wanted: i32) {
    futures_lite::future::race(
        async {
            while value.load(Ordering::Acquire) != wanted {
                async_io::Timer::after(Duration::from_millis(5)).await;
            }
        },
        async {
            async_io::Timer::after(Duration::from_secs(5)).await;
            panic!(
                "action not delivered: wanted {wanted}, got {}",
                value.load(Ordering::Acquire)
            );
        },
    )
    .await;
}

#[test]
#[ignore = "requires socket-enabled private dbus-daemon; never uses real session bus"]
fn private_bus_registration_signals_activation_menu_and_owner_loss() {
    let bus = PrivateBus::launch();
    async_io::block_on(async {
        let tray = Tray::start_at_address(bus.address.clone());
        await_snapshot(&tray, |s| {
            s.availability == Availability::Ready && s.items.is_empty()
        })
        .await;

        let conn = bus.connect().await;
        let activations = Arc::new(AtomicI32::new(0));
        let events = Arc::new(AtomicI32::new(0));
        conn.object_server()
            .at(
                ITEM_PATH,
                FakeItem {
                    title: "First title".into(),
                    activations: activations.clone(),
                },
            )
            .await
            .unwrap();
        conn.object_server()
            .at(
                MENU_PATH,
                FakeMenu {
                    events: events.clone(),
                },
            )
            .await
            .unwrap();
        conn.call_method(
            Some(WATCHER),
            WATCHER_PATH,
            Some(WATCHER),
            "RegisterStatusNotifierItem",
            &(ITEM_PATH,),
        )
        .await
        .unwrap();
        let ready = await_snapshot(&tray, |s| {
            s.items.first().is_some_and(|i| i.title == "First title")
        })
        .await;
        let item = &ready.items[0];
        let id = item.id.clone();
        assert_eq!(item.icon_pixmap.as_ref().unwrap().rgba, [12, 23, 34, 255]);
        assert_eq!(id.owner, conn.unique_name().unwrap().as_str());

        let iface = conn
            .object_server()
            .interface::<_, FakeItem>(ITEM_PATH)
            .await
            .unwrap();
        iface.get_mut().await.title = "New title".into();
        FakeItem::new_title(iface.signal_emitter()).await.unwrap();
        await_snapshot(&tray, |s| {
            s.items.first().is_some_and(|i| i.title == "New title")
        })
        .await;

        tray.commands
            .send(Command::Activate {
                id: id.clone(),
                x: 2,
                y: 3,
            })
            .await
            .unwrap();
        wait_action(&activations, 5).await;
        tray.commands
            .send(Command::SecondaryActivate {
                id: id.clone(),
                x: 12,
                y: 1,
            })
            .await
            .unwrap();
        wait_action(&activations, 11).await;
        tray.commands
            .send(Command::ContextMenu {
                id: id.clone(),
                x: 2,
                y: 8,
            })
            .await
            .unwrap();
        wait_action(&activations, 16).await;

        tray.commands
            .send(Command::OpenMenu { id: id.clone() })
            .await
            .unwrap();
        let menu = await_snapshot(&tray, |s| s.menu.is_some())
            .await
            .menu
            .unwrap();
        assert_eq!(menu.entries[0].label, "Open example");
        tray.commands
            .send(Command::MenuEvent {
                id: id.clone(),
                item_id: 7,
                generation: menu.generation,
            })
            .await
            .unwrap();
        wait_action(&events, 7).await;
        drop(iface);
        conn.close().await.unwrap();
        await_snapshot(&tray, |s| {
            s.availability == Availability::Ready && s.items.is_empty()
        })
        .await;
        tray.commands
            .send(Command::Activate { id, x: 10, y: 20 })
            .await
            .unwrap();
        let error = await_snapshot(&tray, |s| {
            s.error
                .as_deref()
                .is_some_and(|e| e.contains("no longer exists"))
        })
        .await;
        assert!(error.items.is_empty());
    });
}

#[derive(Default)]
struct ExternalWatcher {
    hosts: Arc<AtomicU64>,
}
#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl ExternalWatcher {
    fn register_status_notifier_host(&self, _name: &str) {
        self.hosts.fetch_add(1, Ordering::Relaxed);
    }
    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        Vec::new()
    }
    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        self.hosts.load(Ordering::Relaxed) > 0
    }
    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }
}
#[test]
#[ignore = "requires socket-enabled private dbus-daemon; never uses real session bus"]
fn existing_watcher_is_not_stolen_then_replaced_when_owner_leaves() {
    let bus = PrivateBus::launch();
    async_io::block_on(async {
        let existing = bus.connect().await;
        let host_count = Arc::new(AtomicU64::new(0));
        existing
            .object_server()
            .at(
                WATCHER_PATH,
                ExternalWatcher {
                    hosts: host_count.clone(),
                },
            )
            .await
            .unwrap();
        existing.request_name(WATCHER).await.unwrap();
        let probe = bus.connect().await;
        let dbus = zbus::fdo::DBusProxy::new(&probe).await.unwrap();
        let tray = Tray::start_at_address(bus.address.clone());
        await_snapshot(&tray, |s| s.availability == Availability::Ready).await;
        let current = dbus
            .get_name_owner(WATCHER.try_into().unwrap())
            .await
            .unwrap();
        assert_eq!(current.as_str(), existing.unique_name().unwrap().as_str());
        assert_eq!(host_count.load(Ordering::Relaxed), 1);

        existing.close().await.unwrap();
        // Another independent probe can watch acquisition of the absent name.
        let signal = dbus.receive_name_owner_changed().await.unwrap();
        futures_lite::future::race(
            async {
                use futures_lite::StreamExt;
                let mut signal = signal;
                loop {
                    if dbus
                        .name_has_owner(WATCHER.try_into().unwrap())
                        .await
                        .unwrap()
                    {
                        break;
                    }
                    let _ = signal.next().await.expect("bus disappeared");
                }
            },
            async {
                async_io::Timer::after(Duration::from_secs(10)).await;
                panic!("watcher name never adopted");
            },
        )
        .await;
        let new = dbus
            .get_name_owner(WATCHER.try_into().unwrap())
            .await
            .unwrap();
        assert_ne!(current, new);
    });
}

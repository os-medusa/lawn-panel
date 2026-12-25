// SPDX-License-Identifier: MIT
//! Standard notifications exercised through a real, isolated bus daemon.
#![cfg(feature = "tray")]
use futures_lite::{StreamExt, future};
use lawn_panel::notifications::{Command, Notifications, Snapshot};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader},
    process::{Child, Command as Process, Stdio},
    time::Duration,
};
use zbus::{Connection, Proxy, connection::Builder, zvariant::OwnedValue};
const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
struct Bus {
    child: Child,
    address: String,
}
impl Bus {
    fn new() -> Self {
        let mut child = Process::new("dbus-daemon")
            .args([
                "--session",
                "--nofork",
                "--print-address=1",
                "--address=unix:tmpdir=/tmp",
            ])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut address = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        assert!(address.starts_with("unix:"));
        Self {
            child,
            address: address.trim().into(),
        }
    }
    async fn connect(&self) -> Connection {
        Builder::address(self.address.as_str())
            .unwrap()
            .method_timeout(Duration::from_secs(3))
            .build()
            .await
            .unwrap()
    }
}
impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
async fn snapshot(owner: &Notifications, predicate: impl Fn(&Snapshot) -> bool) -> Snapshot {
    future::race(
        async {
            loop {
                let s = owner.states.recv().await.unwrap();
                if predicate(&s) {
                    break s;
                }
            }
        },
        async {
            async_io::Timer::after(Duration::from_secs(5)).await;
            panic!("notification state timeout")
        },
    )
    .await
}
async fn notify(p: &Proxy<'_>, replace: u32, summary: &str, timeout: i32) -> u32 {
    p.call(
        "Notify",
        &(
            "Example App",
            replace,
            "",
            summary,
            "Example body",
            vec!["open", "Open"],
            HashMap::<String, OwnedValue>::new(),
            timeout,
        ),
    )
    .await
    .unwrap()
}
#[test]
fn deliveries_replacement_sender_isolation_action_expiry_and_clear() {
    async_io::block_on(async {
        let bus = Bus::new();
        let owner = Notifications::start_at_address(bus.address.clone());
        snapshot(&owner, |s| s.unavailable.is_none()).await;
        let c = bus.connect().await;
        let p = Proxy::new(&c, NAME, PATH, NAME).await.unwrap();
        let capabilities: Vec<String> = p.call("GetCapabilities", &()).await.unwrap();
        assert!(capabilities.contains(&"actions".into()));
        let info: (String, String, String, String) =
            p.call("GetServerInformation", &()).await.unwrap();
        assert_eq!(info.3, "1.2");
        let mut close_events = p.receive_signal("NotificationClosed").await.unwrap();
        let mut actions = p.receive_signal("ActionInvoked").await.unwrap();
        let id = notify(&p, 0, "one", 0).await;
        let first = snapshot(&owner, |s| s.entries.len() == 1 && s.entries[0].id == id).await;
        assert_eq!(notify(&p, id, "replacement", 0).await, id);
        snapshot(&owner, |s| s.entries[0].summary == "replacement").await;
        owner
            .commands
            .send(Command::Dismiss(id, first.entries[0].generation))
            .await
            .unwrap();
        let c2 = bus.connect().await;
        let p2 = Proxy::new(&c2, NAME, PATH, NAME).await.unwrap();
        assert!(
            p2.call::<_, _, ()>("CloseNotification", &(id,))
                .await
                .is_err()
        );
        let other = notify(&p2, id, "another sender", 0).await;
        assert_ne!(other, id);
        let current = snapshot(&owner, |s| s.entries.len() == 2).await;
        let generation = current
            .entries
            .iter()
            .find(|e| e.id == id)
            .unwrap()
            .generation;
        owner
            .commands
            .send(Command::Invoke(id, generation, "open".into()))
            .await
            .unwrap();
        let action = future::race(async { actions.next().await.unwrap() }, async {
            async_io::Timer::after(Duration::from_secs(3)).await;
            panic!("missing action")
        })
        .await;
        assert_eq!(
            action.body().deserialize::<(u32, String)>().unwrap(),
            (id, "open".into())
        );
        let close = future::race(async { close_events.next().await.unwrap() }, async {
            async_io::Timer::after(Duration::from_secs(3)).await;
            panic!("missing dismiss")
        })
        .await;
        assert_eq!(close.body().deserialize::<(u32, u32)>().unwrap(), (id, 2));
        p2.call::<_, _, ()>("CloseNotification", &(other,))
            .await
            .unwrap();
        snapshot(&owner, |s| s.entries.is_empty()).await;
        let short = notify(&p, 0, "short", 20).await;
        let expired = snapshot(&owner, |s| {
            s.entries
                .iter()
                .any(|n| n.id == short && !n.live && n.actions.is_empty())
        })
        .await;
        owner
            .commands
            .send(Command::Clear(
                expired
                    .entries
                    .iter()
                    .map(|e| (e.id, e.generation))
                    .collect(),
            ))
            .await
            .unwrap();
        snapshot(&owner, |s| s.entries.is_empty()).await;
        let locked = notify(&p, 0, "before lock", 0).await;
        snapshot(&owner, |s| s.entries.iter().any(|e| e.id == locked)).await;
        owner.set_allowed(false);
        snapshot(&owner, |s| s.entries.is_empty() && s.unavailable.is_some()).await;
        let rejected = p
            .call::<_, _, u32>(
                "Notify",
                &(
                    "Example App",
                    0u32,
                    "",
                    "locked",
                    "",
                    Vec::<String>::new(),
                    HashMap::<String, OwnedValue>::new(),
                    0i32,
                ),
            )
            .await;
        assert!(rejected.is_err());
        owner.set_allowed(true);
        snapshot(&owner, |s| s.entries.is_empty() && s.unavailable.is_none()).await;
    });
}
#[test]
fn existing_name_is_never_replaced_and_preview_never_claims() {
    async_io::block_on(async {
        let bus = Bus::new();
        let c = bus.connect().await;
        c.request_name(NAME).await.unwrap();
        let original = zbus::fdo::DBusProxy::new(&c)
            .await
            .unwrap()
            .get_name_owner(NAME.try_into().unwrap())
            .await
            .unwrap();
        let owner = Notifications::start_at_address(bus.address.clone());
        snapshot(&owner, |s| {
            s.unavailable
                .as_ref()
                .is_some_and(|e| e.contains("existing owner"))
        })
        .await;
        let actual = zbus::fdo::DBusProxy::new(&c)
            .await
            .unwrap()
            .get_name_owner(NAME.try_into().unwrap())
            .await
            .unwrap();
        assert_eq!(actual, original);
        let preview = Notifications::start(false);
        snapshot(&preview, |s| {
            s.unavailable
                .as_ref()
                .is_some_and(|e| e.contains("preview"))
        })
        .await;
    });
}

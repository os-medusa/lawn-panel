// SPDX-License-Identifier: MIT
//! Session-only notification history and non-replacing freedesktop service.
//! Never reads another notification daemon's private data, or persists bodies.
use async_channel::{Receiver, Sender};
use std::{
    collections::{HashMap, VecDeque},
    future::{Future, poll_fn},
    sync::{Arc, Mutex},
    task::Poll,
    time::{Duration, Instant},
};
use zbus::{
    Connection,
    fdo::{DBusProxy, Error, RequestNameFlags, RequestNameReply},
    message::Header,
    object_server::SignalEmitter,
    zvariant::OwnedValue,
};

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const CAPACITY: usize = 128;
const MAX_ACTIONS: usize = 12;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub id: u32,
    pub generation: u64,
    pub app: String,
    /// Validated icon-theme name, never an app-supplied path or URI.
    pub app_icon: String,
    pub summary: String,
    pub body: String,
    pub actions: Vec<(String, String)>,
    pub live: bool,
    pub received: std::time::SystemTime,
    pub owner: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub entries: Vec<Notice>,
    pub unavailable: Option<String>,
}
#[derive(Clone, Debug)]
pub enum Command {
    Dismiss(u32, u64),
    Clear(Vec<(u32, u64)>),
    Invoke(u32, u64, String),
}
struct Entry {
    notice: Notice,
    deadline: Option<Instant>,
    transient: bool,
    resident: bool,
}
#[derive(Default)]
struct Model {
    entries: VecDeque<Entry>,
    next_id: u32,
    generation: u64,
    authority_epoch: u64,
    active: bool,
    allowed: bool,
}
impl Model {
    fn epoch(&self) -> Option<u64> {
        (self.active && self.allowed).then_some(self.authority_epoch)
    }
    fn advance_authority(&mut self) {
        if let Some(next) = self.authority_epoch.checked_add(1) {
            self.authority_epoch = next;
        } else {
            // Never reuse an epoch. Exhaustion retires the service forever.
            self.active = false;
            self.allowed = false;
        }
        if self.epoch().is_none() {
            self.entries.clear();
        }
    }
    fn set_allowed(&mut self, allowed: bool) -> bool {
        if self.allowed == allowed {
            return false;
        }
        self.allowed = allowed;
        self.advance_authority();
        true
    }
    fn set_active(&mut self, active: bool) {
        if self.active != active {
            self.active = active;
            self.advance_authority();
        }
    }
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            entries: if self.active && self.allowed {
                self.entries.iter().map(|e| e.notice.clone()).collect()
            } else {
                vec![]
            },
            unavailable: (!self.active || !self.allowed)
                .then(|| "Notification service inactive".into()),
        }
    }
    fn fresh_id(&mut self) -> Result<u32, Error> {
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or_else(|| Error::LimitsExceeded("Notification IDs exhausted".into()))?;
        Ok(self.next_id)
    }
    fn close(&mut self, id: u32, retain: bool) -> Option<String> {
        let index = self.entries.iter().position(|e| e.notice.id == id)?;
        let owner = self.entries[index]
            .notice
            .live
            .then(|| self.entries[index].notice.owner.clone());
        if retain && !self.entries[index].transient {
            let entry = &mut self.entries[index];
            entry.notice.live = false;
            entry.notice.actions.clear();
            entry.deadline = None;
        } else {
            self.entries.remove(index);
        }
        owner
    }
}
fn limited(s: &str, max: usize) -> String {
    s.chars().filter(|c| *c != '\0').take(max).collect()
}
fn icon_theme_name(value: String) -> String {
    if !value.is_empty()
        && value.len() <= 256
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-'))
    {
        value
    } else {
        String::new()
    }
}
fn hint_bool(hints: &HashMap<String, OwnedValue>, key: &str) -> bool {
    hints
        .get(key)
        .and_then(|v| bool::try_from(v).ok())
        .unwrap_or(false)
}
#[derive(Clone)]
struct State {
    model: Arc<Mutex<Model>>,
    updates: Sender<Snapshot>,
    wake: Sender<()>,
}
impl State {
    fn changed(&self, model: &Model) {
        let _ = self.updates.force_send(model.snapshot());
        let _ = self.wake.try_send(());
    }
    fn set_allowed(&self, allowed: bool) {
        let mut model = self.model.lock().unwrap();
        if model.set_allowed(allowed) {
            self.changed(&model);
        }
    }
    /// A selection is not permission to send forever. Recheck at the first
    /// nonblocking poll of the signal, under the same mutex as revocation.
    /// Release the mutex before waiting on the transport. An already admitted
    /// send must finish: canceling a partial D-Bus message could corrupt the
    /// connection, and an admitted signal cannot be recalled from its peer.
    /// No previously selected signal starts in a later or revoked epoch.
    async fn emit_current(
        &self,
        epoch: u64,
        still_valid: impl Fn(&Model) -> bool,
        future: impl Future<Output = zbus::Result<()>>,
    ) -> zbus::Result<bool> {
        let mut future = std::pin::pin!(future);
        let admitted = poll_fn(|cx| {
            let model = self.model.lock().unwrap();
            if model.epoch() != Some(epoch) || !still_valid(&model) {
                Poll::Ready(None)
            } else {
                // Poll once only; never hold the model mutex across .await.
                Poll::Ready(Some(future.as_mut().poll(cx)))
            }
        })
        .await;
        match admitted {
            None => Ok(false),
            Some(Poll::Ready(result)) => result.map(|()| true),
            Some(Poll::Pending) => future.await.map(|()| true),
        }
    }
}
struct Wire {
    state: State,
}
#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Wire {
    #[zbus(name = "GetCapabilities")]
    fn get_capabilities(&self) -> Vec<&str> {
        vec!["body", "actions", "persistence"]
    }
    #[zbus(
        name = "GetServerInformation",
        out_args("name", "vendor", "version", "spec_version")
    )]
    fn get_server_information(&self) -> (&str, &str, &str, &str) {
        ("Lawn", "Medusium", env!("CARGO_PKG_VERSION"), "1.2")
    }
    #[allow(clippy::too_many_arguments)]
    #[zbus(name = "Notify")]
    async fn notify(
        &self,
        #[zbus(header)] header: Header<'_>,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<u32> {
        let owner = header
            .sender()
            .ok_or_else(|| Error::AccessDenied("Missing sender".into()))?
            .to_string();
        let (epoch, id, evicted) = {
            let mut model = self.state.model.lock().unwrap();
            let epoch = model
                .epoch()
                .ok_or_else(|| Error::AccessDenied("Notification service not active".into()))?;
            model.generation = model
                .generation
                .checked_add(1)
                .ok_or_else(|| Error::LimitsExceeded("Notification generation exhausted".into()))?;
            let generation = model.generation;
            let replace = model.entries.iter().position(|e| {
                e.notice.id == replaces_id && e.notice.live && e.notice.owner == owner
            });
            let id = if let Some(i) = replace {
                model.entries.remove(i).unwrap().notice.id
            } else {
                model.fresh_id()?
            };
            let deadline = match expire_timeout {
                0 => None,
                t if t > 0 => Some(Instant::now() + Duration::from_millis(t as u64)),
                _ => Some(Instant::now() + Duration::from_secs(5)),
            };
            let actions = actions
                .as_chunks::<2>()
                .0
                .iter()
                .take(MAX_ACTIONS)
                .filter(|p| !p[0].is_empty() && p[0].len() <= 256)
                .map(|p| (p[0].clone(), limited(&p[1], 100)))
                .collect();
            model.entries.push_front(Entry {
                notice: Notice {
                    id,
                    generation,
                    app: limited(&app_name, 128),
                    app_icon: icon_theme_name(app_icon),
                    summary: limited(&summary, 256),
                    body: limited(&body, 4096),
                    actions,
                    live: true,
                    received: std::time::SystemTime::now(),
                    owner,
                },
                deadline,
                transient: hint_bool(&hints, "transient"),
                resident: hint_bool(&hints, "resident"),
            });
            let evicted = if model.entries.len() > CAPACITY {
                model
                    .entries
                    .pop_back()
                    .filter(|e| e.notice.live)
                    .map(|e| (e.notice.id, e.notice.owner))
            } else {
                None
            };
            self.state.changed(&model);
            (epoch, id, evicted)
        };
        if let Some((evicted, owner)) = evicted {
            let destination =
                emitter.set_destination(owner.as_str().try_into().map_err(zbus::Error::from)?);
            self.state
                .emit_current(
                    epoch,
                    |_| true,
                    Self::notification_closed(&destination, evicted, 4),
                )
                .await?;
        }
        Ok(id)
    }
    #[zbus(name = "CloseNotification")]
    async fn close_notification(
        &self,
        id: u32,
        #[zbus(header)] header: Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        let sender = header
            .sender()
            .ok_or_else(|| Error::AccessDenied("Missing sender".into()))?;
        let epoch =
            {
                let mut model = self.state.model.lock().unwrap();
                let epoch = model
                    .epoch()
                    .ok_or_else(|| Error::AccessDenied("Notification service not active".into()))?;
                if !model.entries.iter().any(|e| {
                    e.notice.id == id && e.notice.live && e.notice.owner == sender.as_str()
                }) {
                    return Err(Error::InvalidArgs(
                        "No open notification owned by caller".into(),
                    ));
                }
                model.close(id, false);
                self.state.changed(&model);
                epoch
            };
        let destination =
            emitter.set_destination(sender.as_str().try_into().map_err(zbus::Error::from)?);
        self.state
            .emit_current(
                epoch,
                |_| true,
                Self::notification_closed(&destination, id, 3),
            )
            .await?;
        Ok(())
    }
    #[zbus(signal, name = "NotificationClosed")]
    async fn notification_closed(
        emitter: &SignalEmitter<'_>,
        id: u32,
        reason: u32,
    ) -> zbus::Result<()>;
    #[zbus(signal, name = "ActionInvoked")]
    async fn action_invoked(
        emitter: &SignalEmitter<'_>,
        id: u32,
        action_key: &str,
    ) -> zbus::Result<()>;
}
pub struct Notifications {
    pub states: Receiver<Snapshot>,
    pub commands: Sender<Command>,
    state: Option<State>,
}
impl Notifications {
    pub fn start(native: bool) -> Self {
        Self::start_inner(native, None)
    }
    pub fn start_at_address(address: String) -> Self {
        Self::start_inner(true, Some(address))
    }
    fn start_inner(native: bool, address: Option<String>) -> Self {
        let (updates, states) = async_channel::bounded(1);
        let (commands, rx) = async_channel::bounded(32);
        let unavailable = |s: &str| Snapshot {
            entries: vec![],
            unavailable: Some(s.into()),
        };
        if !native {
            let _ = updates.force_send(unavailable("Notification service inactive in preview"));
            return Self {
                states,
                commands,
                state: None,
            };
        }
        let _ = updates.force_send(unavailable("Connecting to notification service"));
        let errors = updates.clone();
        let (wake, wakes) = async_channel::bounded(1);
        let state = State {
            model: Arc::new(Mutex::new(Model {
                allowed: true,
                ..Default::default()
            })),
            updates: updates.clone(),
            wake,
        };
        let worker = state.clone();
        if std::thread::Builder::new().name("lawn-notifications".into()).spawn(move || {
            async_io::block_on(async {
                if run(address, worker.clone(), wakes, rx).await.is_err() {
                    let mut model=worker.model.lock().unwrap(); model.set_active(false);
                    let _=updates.force_send(unavailable("Notification service unavailable (existing owner or connection failure)"));
                }
            });
            updates.close();
        }).is_err() {
            let _=errors.force_send(unavailable("Cannot start notification service"));
            errors.close();
        }
        Self {
            states,
            commands,
            state: Some(state),
        }
    }
    /// No historical contents remain on revocation; new calls and stale UI actions
    /// are denied until the same supervised panel becomes active again.
    pub fn set_allowed(&self, allowed: bool) {
        if let Some(s) = &self.state {
            s.set_allowed(allowed);
        }
    }
    /// A previously received, nonempty UI snapshot can be in flight when a
    /// revoke/re-admit pair happens. Do not show it after reauthorization.
    /// Empty snapshots contain no private history, including startup errors.
    pub fn accepts_snapshot(&self, snapshot: &Snapshot) -> bool {
        snapshot.entries.is_empty()
            || self.state.as_ref().is_some_and(|state| {
                let model = state.model.lock().unwrap();
                model.epoch().is_some() && model.snapshot() == *snapshot
            })
    }
}
impl Drop for Notifications {
    fn drop(&mut self) {
        self.set_allowed(false);
        self.commands.close();
    }
}
enum Event {
    Command(Result<Command, async_channel::RecvError>),
    Wake,
    Deadline,
}
async fn run(
    address: Option<String>,
    state: State,
    wakes: Receiver<()>,
    commands: Receiver<Command>,
) -> zbus::Result<()> {
    let builder = match address {
        Some(a) => zbus::connection::Builder::address(a.as_str())?,
        None => zbus::connection::Builder::session()?,
    };
    let connection: Connection = builder
        .serve_at(
            PATH,
            Wire {
                state: state.clone(),
            },
        )?
        .build()
        .await?;
    // Publish object before claiming the name. No replacement or queue.
    let dbus = DBusProxy::new(&connection).await?;
    let reply = dbus
        .request_name(NAME.try_into()?, RequestNameFlags::DoNotQueue.into())
        .await?;
    if reply != RequestNameReply::PrimaryOwner {
        return Err(zbus::Error::Failure("Notification name occupied".into()));
    }
    let emitter = SignalEmitter::new(&connection, PATH)?;
    {
        let mut model = state.model.lock().unwrap();
        model.set_active(true);
        state.changed(&model);
    }
    loop {
        let deadline = state
            .model
            .lock()
            .unwrap()
            .entries
            .iter()
            .filter_map(|e| e.deadline)
            .min();
        let message = async { Event::Command(commands.recv().await) };
        let changed = async {
            let _ = wakes.recv().await;
            Event::Wake
        };
        let timer = async {
            if let Some(d) = deadline {
                async_io::Timer::at(d).await;
            } else {
                std::future::pending::<()>().await;
            }
            Event::Deadline
        };
        let event =
            futures_lite::future::race(futures_lite::future::race(message, changed), timer).await;
        let (epoch, closes, action) = {
            let mut model = state.model.lock().unwrap();
            if matches!(&event, Event::Command(Err(_))) {
                break;
            }
            let Some(epoch) = model.epoch() else {
                continue;
            };
            let mut closes = vec![];
            let mut action = None;
            match event {
                Event::Command(Err(_)) => break,
                Event::Wake => continue,
                Event::Deadline => {
                    let now = Instant::now();
                    let ids: Vec<_> = model
                        .entries
                        .iter()
                        .filter(|e| e.deadline.is_some_and(|d| d <= now))
                        .map(|e| e.notice.id)
                        .collect();
                    for id in ids {
                        if let Some(owner) = model.close(id, true) {
                            closes.push((id, 1, owner));
                        }
                    }
                }
                Event::Command(Ok(Command::Dismiss(id, generation))) => {
                    if model
                        .entries
                        .iter()
                        .any(|e| e.notice.id == id && e.notice.generation == generation)
                        && let Some(owner) = model.close(id, false)
                    {
                        closes.push((id, 2, owner));
                    }
                }
                Event::Command(Ok(Command::Clear(ids))) => {
                    for (id, generation) in ids {
                        if model
                            .entries
                            .iter()
                            .any(|e| e.notice.id == id && e.notice.generation == generation)
                            && let Some(owner) = model.close(id, false)
                        {
                            closes.push((id, 2, owner));
                        }
                    }
                }
                Event::Command(Ok(Command::Invoke(id, generation, key))) => {
                    if let Some(e) = model.entries.iter().find(|e| {
                        e.notice.id == id
                            && e.notice.generation == generation
                            && e.notice.live
                            && e.notice.actions.iter().any(|(k, _)| *k == key)
                    }) {
                        let resident = e.resident;
                        action = Some((id, generation, key, e.notice.owner.clone(), resident));
                        if !resident && let Some(owner) = model.close(id, false) {
                            closes.push((id, 2, owner));
                        }
                    }
                }
            }
            state.changed(&model);
            (epoch, closes, action)
        };
        if let Some((id, generation, key, owner, resident)) = action {
            let destination = emitter.clone().set_destination(owner.as_str().try_into()?);
            // For a resident notice, a replacement may have occurred since
            // selection. A nonresident was already removed and its ID is
            // never reused, so the selected generation cannot be retargeted.
            state
                .emit_current(
                    epoch,
                    |model| {
                        !resident
                            || model.entries.iter().any(|e| {
                                e.notice.id == id
                                    && e.notice.generation == generation
                                    && e.notice.live
                                    && e.notice.owner == owner
                                    && e.notice.actions.iter().any(|(k, _)| *k == key)
                            })
                    },
                    Wire::action_invoked(&destination, id, &key),
                )
                .await?;
        }
        for (id, reason, owner) in closes {
            let destination = emitter.clone().set_destination(owner.as_str().try_into()?);
            state
                .emit_current(
                    epoch,
                    |_| true,
                    Wire::notification_closed(&destination, id, reason),
                )
                .await?;
        }
    }
    let mut model = state.model.lock().unwrap();
    model.set_active(false);
    state.changed(&model);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn active_state() -> State {
        let (updates, _) = async_channel::bounded(1);
        let (wake, _) = async_channel::bounded(1);
        let mut model = Model {
            allowed: true,
            ..Default::default()
        };
        model.set_active(true);
        State {
            model: Arc::new(Mutex::new(model)),
            updates,
            wake,
        }
    }

    #[test]
    fn signal_selected_before_revoke_cannot_start_after_re_admission() {
        let state = active_state();
        let epoch = state.model.lock().unwrap().epoch().unwrap();
        state.set_allowed(false);
        state.set_allowed(true);
        let polled = Cell::new(false);
        let started = async_io::block_on(state.emit_current(epoch, |_| true, async {
            polled.set(true);
            Ok(())
        }))
        .unwrap();
        assert!(!started && !polled.get());
        let current = state.model.lock().unwrap().epoch().unwrap();
        assert_ne!(epoch, current);
        assert!(
            async_io::block_on(state.emit_current(current, |_| true, async {
                polled.set(true);
                Ok(())
            }))
            .unwrap()
        );
        assert!(polled.get());
    }

    #[test]
    fn emission_rechecks_live_generation_and_does_not_hold_mutex_on_pending() {
        let state = active_state();
        let epoch = state.model.lock().unwrap().epoch().unwrap();
        let polled = Cell::new(0);
        assert!(
            !async_io::block_on(state.emit_current(epoch, |_| false, async {
                polled.set(1);
                Ok(())
            }))
            .unwrap()
        );
        assert_eq!(polled.get(), 0);
        let emission = poll_fn(|cx| {
            let polls = polled.get();
            polled.set(polls + 1);
            if polls == 0 {
                cx.waker().wake_by_ref();
                Poll::Pending
            } else {
                // This is an already admitted transport operation. Revocation
                // can take the mutex without waiting for transport completion.
                assert!(state.model.try_lock().is_ok());
                state.set_allowed(false);
                Poll::Ready(Ok(()))
            }
        });
        assert!(async_io::block_on(state.emit_current(epoch, |_| true, emission)).unwrap());
        assert_eq!(polled.get(), 2);
        assert!(state.model.lock().unwrap().epoch().is_none());
    }

    #[test]
    fn notification_icons_are_theme_names_only() {
        for valid in ["firefox", "org.example.App", "volume-high_2"] {
            assert_eq!(icon_theme_name(valid.into()), valid);
        }
        for invalid in [
            "",
            ".",
            "..",
            "/tmp/file.svg",
            "../../icon",
            "file:///tmp/x",
            "icon name",
            "сеть",
        ] {
            assert!(icon_theme_name(invalid.into()).is_empty());
        }
        assert!(icon_theme_name("x".repeat(257)).is_empty());
    }
}

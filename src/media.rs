// SPDX-FileCopyrightText: 2026 Reion Wong <reionwong@gmail.com>
// SPDX-License-Identifier: BSD-3-Clause
//! MPRIS projection for the source Control Center. It uses the existing
//! Toolkit session transport and its executor; no timer or second bus.
use crate::services::Availability;
use async_channel::{Receiver, Sender};
use futures_lite::{StreamExt, future};
use lawn_toolkit::base::{
    dbus::{Connection, MatchRule, Message, Proxy, Slot},
    dbus_types::{Variant, VariantMap},
};
use std::{
    collections::{BTreeMap, HashMap},
    time::Duration,
};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const ROOT: &str = "org.mpris.MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const DAEMON: &str = "org.freedesktop.DBus";
const MAX_PLAYERS: usize = 64;
const TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    service: String,
    owner: String,
    generation: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Previous,
    Play,
    Pause,
    Next,
}
impl Action {
    fn method(self) -> &'static str {
        match self {
            Self::Previous => "Previous",
            Self::Play => "Play",
            Self::Pause => "Pause",
            Self::Next => "Next",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaState {
    pub target: Target,
    pub playing: bool,
    pub title: String,
    pub identity: String,
    pub artist: String,
    can_control: bool,
    can_previous: bool,
    can_next: bool,
    can_play: bool,
    can_pause: bool,
}
impl MediaState {
    pub fn allows(&self, action: Action) -> bool {
        self.can_control
            && match action {
                Action::Previous => self.can_previous,
                Action::Next => self.can_next,
                Action::Play => !self.playing && self.can_play,
                Action::Pause => self.playing && self.can_pause,
            }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Playback {
    Stopped,
    Paused,
    Playing,
}
#[derive(Clone, Debug)]
struct Player {
    playback: Playback,
    media: MediaState,
}
fn text(value: Option<&Variant>) -> String {
    let value = value.and_then(|v| <&str>::try_from(v).ok()).unwrap_or("");
    // MPRIS metadata is untrusted text, not markup or a file/network request.
    value
        .chars()
        .take(512)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}
fn flag(properties: &VariantMap, name: &str) -> bool {
    properties
        .get(name)
        .and_then(|v| bool::try_from(v).ok())
        .unwrap_or(false)
}
fn decode(target: Target, root: &VariantMap, player: &VariantMap) -> Result<Player, String> {
    let playback = match player
        .get("PlaybackStatus")
        .and_then(|v| <&str>::try_from(v).ok())
    {
        Some("Playing") => Playback::Playing,
        Some("Paused") => Playback::Paused,
        Some("Stopped") => Playback::Stopped,
        _ => return Err("MPRIS PlaybackStatus unavailable".into()),
    };
    let metadata = player
        .get("Metadata")
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| HashMap::<String, Variant>::try_from(v).ok())
        .unwrap_or_default();
    let artist = metadata
        .get("xesam:artist")
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| Vec::<String>::try_from(v).ok())
        .map(|names| names.into_iter().take(16).collect::<Vec<_>>().join(", "))
        .unwrap_or_else(|| text(metadata.get("xesam:artist")));
    let artist = artist
        .chars()
        .take(512)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    Ok(Player {
        playback,
        media: MediaState {
            target,
            playing: playback == Playback::Playing,
            title: text(metadata.get("xesam:title")),
            identity: text(root.get("Identity")),
            artist,
            can_control: flag(player, "CanControl"),
            can_previous: flag(player, "CanGoPrevious"),
            can_next: flag(player, "CanGoNext"),
            can_play: flag(player, "CanPlay"),
            can_pause: flag(player, "CanPause"),
        },
    })
}
fn proxy(bus: &Connection, owner: &str, path: &str, interface: &str) -> Proxy {
    let mut proxy = bus.proxy(owner, path, interface);
    proxy.set_timeout(TIMEOUT);
    proxy
}
fn daemon(bus: &Connection) -> Proxy {
    proxy(bus, DAEMON, "/org/freedesktop/DBus", DAEMON)
}
async fn owner_of(bus: &Connection, service: &str) -> Result<Option<String>, String> {
    match daemon(bus)
        .call::<_, String>("GetNameOwner", &(service,))
        .await
    {
        Ok(owner) if owner.starts_with(':') => Ok(Some(owner)),
        Ok(_) => Err("MPRIS service lacks a unique owner".into()),
        Err(e) if e.name == "org.freedesktop.DBus.Error.NameHasNoOwner" => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}
async fn read_player(bus: &Connection, target: &Target) -> Result<Player, String> {
    let root = proxy(bus, &target.owner, PATH, ROOT);
    let player = proxy(bus, &target.owner, PATH, PLAYER);
    let (root, player) = future::zip(root.get_all(), player.get_all()).await;
    decode(
        target.clone(),
        &root.map_err(|e| e.to_string())?,
        &player.map_err(|e| e.to_string())?,
    )
}
async fn send_action(bus: &Connection, target: &Target, action: Action) -> Result<(), String> {
    let player = proxy(bus, &target.owner, PATH, PLAYER);
    player
        .call::<_, ()>(action.method(), &())
        .await
        .map_err(|e| e.to_string())
}
fn service_name(name: &str) -> bool {
    name.starts_with(PREFIX) && name.len() > PREFIX.len() && name.len() <= 255
}
struct Entry {
    target: Target,
    player: Option<Player>,
    active: u64,
}
#[derive(Default)]
struct Selection {
    entries: BTreeMap<String, Entry>,
    current: Option<String>,
    clock: u64,
}
impl Selection {
    fn tick(&mut self) -> u64 {
        self.clock = self.clock.saturating_add(1);
        self.clock
    }
    fn current_player(&self) -> Option<&Player> {
        let key = self.current.as_ref()?;
        self.entries.get(key)?.player.as_ref()
    }
    fn choose(&mut self) {
        // Source MprisManager::choose: a currently playing player is sticky;
        // otherwise the last player that started playing wins. A paused
        // current player remains until another player plays or is discovered.
        if self
            .current_player()
            .is_some_and(|p| p.playback == Playback::Playing)
        {
            return;
        }
        let playing = self
            .entries
            .values()
            .filter(|e| {
                e.player
                    .as_ref()
                    .is_some_and(|p| p.playback == Playback::Playing)
            })
            .max_by_key(|e| e.active);
        if let Some(e) = playing {
            self.current = Some(e.target.service.clone());
        } else if self.current_player().is_none() {
            self.current = self
                .entries
                .values()
                .filter(|e| e.player.is_some())
                .max_by_key(|e| e.active)
                .map(|e| e.target.service.clone());
        }
    }
    fn install(&mut self, service: String, owner: String) -> Target {
        let generation = self.tick();
        let target = Target {
            service: service.clone(),
            owner,
            generation,
        };
        if !self
            .current_player()
            .is_some_and(|p| p.playback == Playback::Playing)
        {
            self.current = Some(service.clone());
        }
        self.entries.insert(
            service,
            Entry {
                target: target.clone(),
                player: None,
                active: generation,
            },
        );
        target
    }
    fn update(&mut self, target: &Target, player: Option<Player>) {
        let Some(e) = self.entries.get(&target.service) else {
            return;
        };
        if e.target != *target {
            return;
        }
        let started = player
            .as_ref()
            .is_some_and(|p| p.playback == Playback::Playing)
            && !e
                .player
                .as_ref()
                .is_some_and(|p| p.playback == Playback::Playing);
        let activity = started.then(|| self.tick());
        if let Some(e) = self.entries.get_mut(&target.service) {
            e.player = player;
            if let Some(activity) = activity {
                e.active = activity;
            }
        }
        self.choose();
    }
    fn remove(&mut self, service: &str) {
        self.entries.remove(service);
        self.choose();
    }
    fn snapshot(&self) -> Availability<Option<MediaState>> {
        if let Some(p) = self.current_player()
            && p.playback != Playback::Stopped
        {
            return Availability::Ready(Some(p.media.clone()));
        }
        // Never claim "Not Playing" from a failed/unfinished property read.
        if self.entries.values().any(|e| e.player.is_none()) {
            Availability::Unavailable("MPRIS player properties unavailable".into())
        } else {
            Availability::Ready(None)
        }
    }
    fn authorized(&self, target: &Target, action: Action) -> bool {
        matches!(self.snapshot(), Availability::Ready(Some(p)) if p.target == *target && p.allows(action))
    }
    async fn sync_name(
        &mut self,
        bus: &Connection,
        service: &str,
        owner_event: bool,
    ) -> Result<(), String> {
        // Reconcile ownership on both sides of the property fetch. A
        // replaced owner can remain connected and answer old calls; never
        // publish its late state as the current well-known player.
        for attempt in 0..3 {
            let Some(owner) = owner_of(bus, service).await? else {
                self.remove(service);
                return Ok(());
            };
            if !self.entries.contains_key(service) && self.entries.len() >= MAX_PLAYERS {
                return Err("Too many MPRIS players".into());
            }
            // Even a release/reacquire by the same connection changes the
            // generation whenever the broker signals an ownership transition.
            let target = match self.entries.get(service) {
                Some(e) if !owner_event && attempt == 0 && e.target.owner == owner => {
                    e.target.clone()
                }
                _ => self.install(service.into(), owner),
            };
            let result = read_player(bus, &target).await.ok();
            if owner_of(bus, service).await?.as_deref() == Some(target.owner.as_str()) {
                self.update(&target, result);
                return Ok(());
            }
            self.remove(service);
        }
        Err("MPRIS owner changing too quickly".into())
    }
    async fn command(
        &mut self,
        bus: &Connection,
        target: &Target,
        action: Action,
    ) -> Result<(), String> {
        if !self.authorized(target, action) {
            return Err("MPRIS selection or capability changed".into());
        }
        if owner_of(bus, &target.service).await?.as_deref() != Some(target.owner.as_str()) {
            self.sync_name(bus, &target.service, true).await?;
            return Err("MPRIS player owner changed".into());
        }
        // Re-read actual playback/capabilities: a queued UI press cannot use
        // stale CanControl, CanPause, etc. or be redirected to another player.
        self.update(target, read_player(bus, target).await.ok());
        if !self.authorized(target, action) {
            return Err("MPRIS selection or capability changed".into());
        }
        if owner_of(bus, &target.service).await?.as_deref() != Some(target.owner.as_str()) {
            self.sync_name(bus, &target.service, true).await?;
            return Err("MPRIS player owner changed".into());
        }
        send_action(bus, target, action).await?;
        // Source state, not an optimistic playback toggle. No periodic poll.
        self.sync_name(bus, &target.service, false).await?;
        Ok(())
    }
}
fn changed_owner(message: &Message) -> Option<String> {
    if message.header().sender().map(|s| s.as_str()) != Some(DAEMON) {
        return None;
    }
    let (service, _, _): (String, String, String) = message.body().deserialize().ok()?;
    service_name(&service).then_some(service)
}
fn property_sender(message: &Message) -> Option<String> {
    let sender = message.header().sender()?.as_str().to_owned();
    if !sender.starts_with(':') {
        return None;
    }
    let (interface, changed, invalidated): (String, VariantMap, Vec<String>) =
        message.body().deserialize().ok()?;
    let relevant = |key: &str| match interface.as_str() {
        ROOT => key == "Identity",
        PLAYER => matches!(
            key,
            "Metadata"
                | "PlaybackStatus"
                | "CanControl"
                | "CanGoPrevious"
                | "CanGoNext"
                | "CanPlay"
                | "CanPause"
        ),
        _ => false,
    };
    (changed.keys().any(|key| relevant(key)) || invalidated.iter().any(|key| relevant(key)))
        .then_some(sender)
}
#[derive(Debug)]
pub(crate) enum Update {
    State(Availability<Option<MediaState>>),
    Error(String),
}
pub(crate) struct Monitor {
    commands: Sender<(Target, Action)>,
    _task: Slot,
}
impl Monitor {
    pub(crate) fn start(bus: Connection, publish: impl FnMut(Update) + Send + 'static) -> Self {
        let (commands, incoming) = async_channel::bounded(16);
        let task_bus = bus.clone();
        let _task = bus.spawn(run(task_bus, incoming, publish));
        Self { commands, _task }
    }
    pub(crate) fn request(&self, target: Target, action: Action) -> Result<(), String> {
        self.commands
            .try_send((target, action))
            .map_err(|e| e.to_string())
    }
}
async fn run(
    bus: Connection,
    commands: Receiver<(Target, Action)>,
    mut publish: impl FnMut(Update) + Send,
) {
    let result = run_events(&bus, commands, &mut publish).await;
    if let Err(error) = result {
        publish(Update::State(Availability::Unavailable(error)));
    }
}
async fn run_events(
    bus: &Connection,
    commands: Receiver<(Target, Action)>,
    publish: &mut (impl FnMut(Update) + Send),
) -> Result<(), String> {
    // Subscribe before enumerating; reconcile all owner events against the
    // live broker. A delayed acquisition signal cannot resurrect an old owner.
    let mut names = bus
        .subscribe(&MatchRule {
            sender: DAEMON.into(),
            path: "/org/freedesktop/DBus".into(),
            interface: DAEMON.into(),
            member: "NameOwnerChanged".into(),
            ..Default::default()
        })
        .await
        .map_err(|e| e.to_string())?;
    let mut properties = bus
        .subscribe(&MatchRule {
            path: PATH.into(),
            interface: "org.freedesktop.DBus.Properties".into(),
            member: "PropertiesChanged".into(),
            ..Default::default()
        })
        .await
        .map_err(|e| e.to_string())?;
    let names_initial = daemon(bus)
        .call::<_, Vec<String>>("ListNames", &())
        .await
        .map_err(|e| e.to_string())?;
    let mut model = Selection::default();
    let mut last = None;
    let mut publish_state = |model: &Selection, publish: &mut dyn FnMut(Update)| {
        let state = model.snapshot();
        if last.as_ref() != Some(&state) {
            last = Some(state.clone());
            publish(Update::State(state));
        }
    };
    for name in names_initial.into_iter().filter(|name| service_name(name)) {
        model.sync_name(bus, &name, false).await?;
    }
    publish_state(&model, publish);
    enum Event {
        Name(Option<Message>),
        Property(Option<Message>),
        Command(Option<(Target, Action)>),
    }
    loop {
        let event = future::race(
            async { Event::Command(commands.recv().await.ok()) },
            future::race(
                async { Event::Name(names.next().await.and_then(Result::ok)) },
                async { Event::Property(properties.next().await.and_then(Result::ok)) },
            ),
        )
        .await;
        match event {
            Event::Name(Some(message)) => {
                if let Some(service) = changed_owner(&message) {
                    model.sync_name(bus, &service, true).await?;
                }
            }
            Event::Property(Some(message)) => {
                if let Some(owner) = property_sender(&message) {
                    let targets: Vec<_> = model
                        .entries
                        .values()
                        .filter(|entry| entry.target.owner == owner)
                        .map(|entry| entry.target.clone())
                        .collect();
                    for target in targets {
                        // Never merge untrusted/possibly pre-GetAll queued
                        // signal values into a later snapshot. Read current
                        // properties from the live verified owner instead.
                        model.sync_name(bus, &target.service, false).await?;
                    }
                }
            }
            Event::Command(Some((target, action))) => {
                if let Err(error) = model.command(bus, &target, action).await {
                    publish(Update::Error(error));
                }
            }
            Event::Command(None) => return Ok(()),
            Event::Name(None) | Event::Property(None) => {
                return Err("MPRIS session bus disconnected".into());
            }
        }
        publish_state(&model, publish);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader},
        process::{Child, Command, Stdio},
        sync::{Arc, Mutex},
    };
    use zbus::zvariant::{OwnedValue, Value};
    fn variant<T>(value: T) -> Variant
    where
        Value<'static>: From<T>,
    {
        Value::from(value).try_to_owned().unwrap()
    }
    fn root() -> VariantMap {
        VariantMap::from([("Identity".into(), variant(String::from("Example player")))])
    }
    fn props(status: &str, control: bool) -> VariantMap {
        VariantMap::from([
            ("PlaybackStatus".into(), variant(status.to_owned())),
            ("CanControl".into(), control.into()),
            ("CanPlay".into(), true.into()),
            ("CanPause".into(), true.into()),
            ("CanGoPrevious".into(), false.into()),
            ("CanGoNext".into(), false.into()),
        ])
    }
    #[test]
    fn current_playing_is_sticky_and_stale_generation_cannot_control() {
        let mut model = Selection::default();
        assert_eq!(model.snapshot(), Availability::Ready(None));
        let a = model.install("org.mpris.MediaPlayer2.a".into(), ":1.1".into());
        assert!(matches!(model.snapshot(), Availability::Unavailable(_)));
        model.update(
            &a,
            Some(decode(a.clone(), &root(), &props("Playing", true)).unwrap()),
        );
        let b = model.install("org.mpris.MediaPlayer2.b".into(), ":1.2".into());
        model.update(
            &b,
            Some(decode(b.clone(), &root(), &props("Playing", true)).unwrap()),
        );
        assert!(model.authorized(&a, Action::Pause));
        assert!(!model.authorized(&a, Action::Play));
        assert!(!model.authorized(&b, Action::Pause));
        model.update(
            &a,
            Some(decode(a.clone(), &root(), &props("Paused", true)).unwrap()),
        );
        assert!(model.authorized(&b, Action::Pause));
        assert!(!model.authorized(&a, Action::Play));
        let replacement = model.install(b.service.clone(), ":1.3".into());
        model.update(
            &replacement,
            Some(decode(replacement.clone(), &root(), &props("Paused", true)).unwrap()),
        );
        assert!(!model.authorized(&b, Action::Pause));
        assert!(model.authorized(&replacement, Action::Play));
        assert!(!model.authorized(&replacement, Action::Next));
        model.update(
            &replacement,
            Some(decode(replacement.clone(), &root(), &props("Stopped", true)).unwrap()),
        );
        assert_eq!(model.snapshot(), Availability::Ready(None));
        assert!(decode(replacement, &root(), &props("bogus", true)).is_err());
    }

    struct Bus {
        child: Child,
        address: String,
    }
    impl Bus {
        fn new() -> Self {
            let mut child = Command::new("dbus-daemon")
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
    }
    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    struct FakeRoot;
    #[zbus::interface(name = "org.mpris.MediaPlayer2")]
    impl FakeRoot {
        #[zbus(property)]
        fn identity(&self) -> &str {
            "Real fixture player"
        }
    }
    #[derive(Clone)]
    struct FakePlayer {
        status: Arc<Mutex<String>>,
        calls: Sender<Action>,
    }
    #[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
    impl FakePlayer {
        #[zbus(property)]
        fn playback_status(&self) -> String {
            self.status.lock().unwrap().clone()
        }
        #[zbus(property)]
        fn can_control(&self) -> bool {
            true
        }
        #[zbus(property)]
        fn can_play(&self) -> bool {
            true
        }
        #[zbus(property)]
        fn can_pause(&self) -> bool {
            true
        }
        #[zbus(property)]
        fn can_go_previous(&self) -> bool {
            false
        }
        #[zbus(property)]
        fn can_go_next(&self) -> bool {
            false
        }
        #[zbus(property)]
        fn metadata(&self) -> HashMap<String, OwnedValue> {
            HashMap::from([
                (
                    "xesam:title".into(),
                    variant(String::from("Synthetic track")),
                ),
                (
                    "xesam:artist".into(),
                    variant(vec![String::from("Artist A"), String::from("Artist B")]),
                ),
                // Never fetch this untrusted value.
                (
                    "mpris:artUrl".into(),
                    variant(String::from("https://invalid.invalid/album")),
                ),
            ])
        }
        fn play(&self) {
            *self.status.lock().unwrap() = "Playing".into();
            self.calls.try_send(Action::Play).unwrap();
        }
        fn pause(&self) {
            *self.status.lock().unwrap() = "Paused".into();
            self.calls.try_send(Action::Pause).unwrap();
        }
        fn next(&self) {
            self.calls.try_send(Action::Next).unwrap();
        }
    }
    // Real typed in-memory peer, independent of named PF_UNIX sockets.
    // The full actor's ListNames/owner transitions remain exercised by the
    // separate actual broker test below (no simulated broker claims).
    #[test]
    fn actual_typed_memory_peer_reads_metadata_and_sends_exact_action() {
        async_io::block_on(async {
            let (a, b) = zbus::connection::socket::Channel::pair();
            let guid = zbus::Guid::generate();
            let (calls, received) = async_channel::bounded(4);
            let _server = zbus::connection::Builder::authenticated_socket(a, guid.clone())
                .unwrap()
                .p2p()
                .unique_name(":1.2")
                .unwrap()
                .serve_at(PATH, FakeRoot)
                .unwrap()
                .serve_at(
                    PATH,
                    FakePlayer {
                        status: Arc::new(Mutex::new("Playing".into())),
                        calls,
                    },
                )
                .unwrap()
                .build()
                .await
                .unwrap();
            let client = zbus::connection::Builder::authenticated_socket(b, guid)
                .unwrap()
                .p2p()
                .unique_name(":1.3")
                .unwrap()
                .build()
                .await
                .unwrap();
            let bus = Connection::from_native(client);
            let target = Target {
                service: TEST_SERVICE.into(),
                owner: ":1.2".into(),
                generation: 1,
            };
            let active = read_player(&bus, &target).await.unwrap();
            assert_eq!(
                (active.media.title.as_str(), active.media.artist.as_str()),
                ("Synthetic track", "Artist A, Artist B")
            );
            assert!(active.media.allows(Action::Pause));
            assert!(!active.media.allows(Action::Next));
            send_action(&bus, &target, Action::Pause).await.unwrap();
            assert_eq!(received.try_recv().unwrap(), Action::Pause);
            let paused = read_player(&bus, &target).await.unwrap();
            assert_eq!(paused.playback, Playback::Paused);
            assert!(paused.media.allows(Action::Play));
            assert!(!paused.media.allows(Action::Pause));
        });
    }

    const TEST_SERVICE: &str = "org.mpris.MediaPlayer2.panel_fixture";
    async fn player(bus: &Bus, calls: Sender<Action>, status: &str) -> zbus::Connection {
        zbus::connection::Builder::address(bus.address.as_str())
            .unwrap()
            .name(TEST_SERVICE)
            .unwrap()
            .serve_at(PATH, FakeRoot)
            .unwrap()
            .serve_at(
                PATH,
                FakePlayer {
                    status: Arc::new(Mutex::new(status.into())),
                    calls,
                },
            )
            .unwrap()
            .build()
            .await
            .unwrap()
    }
    async fn until<T>(f: impl Future<Output = T>) -> T {
        future::race(f, async {
            async_io::Timer::after(Duration::from_secs(5)).await;
            panic!("MPRIS fixture timeout")
        })
        .await
    }
    async fn state(
        updates: &Receiver<Update>,
        predicate: impl Fn(&Availability<Option<MediaState>>) -> bool,
    ) -> Availability<Option<MediaState>> {
        until(async {
            loop {
                if let Update::State(s) = updates.recv().await.unwrap()
                    && predicate(&s)
                {
                    return s;
                }
            }
        })
        .await
    }
    async fn error(updates: &Receiver<Update>) {
        until(async {
            loop {
                if let Update::Error(_) = updates.recv().await.unwrap() {
                    return;
                }
            }
        })
        .await
    }
    #[test]
    fn real_private_bus_enumeration_capabilities_metadata_and_replacement() {
        async_io::block_on(async {
            let bus = Bus::new();
            let monitor_bus = Connection::address(&bus.address).await.unwrap();
            let (out, updates) = async_channel::unbounded();
            let monitor = Monitor::start(monitor_bus, move |u| {
                out.try_send(u).unwrap();
            });
            state(&updates, |s| matches!(s, Availability::Ready(None))).await;
            let (calls, received) = async_channel::bounded(4);
            let old = player(&bus, calls, "Playing").await;
            let Availability::Ready(Some(active)) = state(
                &updates,
                |s| matches!(s, Availability::Ready(Some(p)) if p.playing),
            )
            .await
            else {
                panic!("missing active player")
            };
            assert_eq!(active.title, "Synthetic track");
            assert_eq!(active.identity, "Real fixture player");
            assert_eq!(active.artist, "Artist A, Artist B");
            assert!(active.allows(Action::Pause));
            assert!(!active.allows(Action::Next));
            monitor
                .request(active.target.clone(), Action::Next)
                .unwrap();
            error(&updates).await;
            assert!(received.try_recv().is_err());
            monitor
                .request(active.target.clone(), Action::Pause)
                .unwrap();
            assert_eq!(until(received.recv()).await.unwrap(), Action::Pause);
            state(
                &updates,
                |s| matches!(s, Availability::Ready(Some(p)) if !p.playing),
            )
            .await;
            old.release_name(TEST_SERVICE).await.unwrap();
            state(&updates, |s| matches!(s, Availability::Ready(None))).await;
            let (new_calls, new_received) = async_channel::bounded(4);
            let _new = player(&bus, new_calls, "Paused").await;
            let Availability::Ready(Some(replacement)) = state(&updates, |s| matches!(s, Availability::Ready(Some(p)) if p.target.owner != active.target.owner)).await else { panic!("missing replacement") };
            assert_ne!(active.target.generation, replacement.target.generation);
            monitor.request(active.target, Action::Play).unwrap();
            error(&updates).await;
            assert!(received.try_recv().is_err());
            assert!(new_received.try_recv().is_err());
            monitor.request(replacement.target, Action::Play).unwrap();
            assert_eq!(until(new_received.recv()).await.unwrap(), Action::Play);
        });
    }
}

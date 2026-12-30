// SPDX-License-Identifier: MIT
//! Panel-specific projection of the shared Lawn clients. The clients and all
//! Rc models live on one blocking Lawn EventLoop; GPUI sees owned snapshots.
use async_channel::{Receiver, Sender};
use lawn_clients::{
    accounts::UserAccount,
    appearance::Appearance,
    bluez::Manager,
    networkmanager::{
        ACTIVE, WIRELESS,
        model::{Model, Type},
        monitor::Monitor,
        vpn::Plugins,
    },
    powerprofiles::PowerProfiles,
    timedate::TimeDate,
    upower::{DISPLAY_DEVICE, Device, SERVICE as UPOWER},
};
use lawn_toolkit::base::{
    dbus::{Connection, Match, NameWatch, Slot},
    dbus_types::{Variant, VariantMap},
    event_loop::{EventLoop, LoopHandle},
    file_watcher::FileWatch,
    signal::{Signal, Subscription},
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::{Rc, Weak},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Availability<T> {
    #[default]
    Loading,
    Ready(T),
    Unavailable(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    pub state: Option<u32>,
    pub on_battery: Option<bool>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetworkChoice {
    pub key: String,
    pub name: String,
    pub signal: u8,
    pub profile: String,
    pub device: String,
    pub access_point: String,
    pub active: bool,
    pub can_activate: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    pub owner: String,
    pub wifi: Option<bool>,
    pub hardware_wifi: Option<bool>,
    pub wired_available: bool,
    pub wired: bool,
    pub hotspot: bool,
    pub wireless_signal: Option<u8>,
    pub active: Vec<String>,
    pub choices: Vec<NetworkChoice>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BluetoothDevice {
    pub path: String,
    pub name: String,
    pub connected: bool,
    pub busy: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bluetooth {
    pub enabled: bool,
    pub connected: Vec<String>,
    pub paired: Vec<BluetoothDevice>,
    pub error: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Power {
    pub owner: String,
    pub active: String,
    pub profiles: Vec<String>,
    pub degraded: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppearanceState {
    pub owner: String,
    pub dark: bool,
    pub reduce_transparency: bool,
    pub icon_theme: String,
    pub font_family: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyboardLayout {
    pub owner: String,
    pub current: String,
    pub layouts: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub user_name: String,
    pub icon_file: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayBrightness {
    pub id: String,
    pub percent: u8,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Brightness {
    pub owner: String,
    pub displays: Vec<DisplayBrightness>,
    pub unavailable: Vec<(String, String)>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Audio {
    pub generation: u64,
    pub id: u32,
    pub serial: String,
    pub name: String,
    pub percent: u16,
    pub muted: bool,
    pub writable: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub bar: crate::bar::Preferences,
    pub account: Option<Account>,
    pub audio: Availability<Audio>,
    pub media: Availability<Option<crate::media::MediaState>>,
    pub battery: Availability<Battery>,
    pub network: Availability<Network>,
    pub bluetooth: Availability<Bluetooth>,
    pub power: Availability<Power>,
    pub brightness: Availability<Brightness>,
    pub appearance: Availability<AppearanceState>,
    pub keyboard: Availability<KeyboardLayout>,
    pub timezone: Availability<String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Command {
    Media {
        target: crate::media::Target,
        action: crate::media::Action,
    },
    #[cfg(feature = "audio")]
    AudioVolume {
        generation: u64,
        id: u32,
        serial: String,
        percent: u16,
    },
    #[cfg(feature = "audio")]
    AudioMuted {
        generation: u64,
        id: u32,
        serial: String,
        muted: bool,
    },
    Wifi {
        owner: String,
        enabled: bool,
    },
    WifiScan {
        owner: String,
    },
    WifiConnection {
        owner: String,
        key: String,
        connect: bool,
    },
    Bluetooth {
        enabled: bool,
    },
    BluetoothDevice {
        path: String,
        connect: bool,
    },
    PowerProfile {
        owner: String,
        profile: String,
    },
    DarkMode {
        owner: String,
        dark: bool,
    },
    KeyboardLayout {
        owner: String,
        layout: String,
    },
    Brightness {
        owner: String,
        id: String,
        percent: u8,
    },
}

type SharedHandle = Arc<Mutex<Option<LoopHandle>>>;
pub struct Services {
    pub updates: Receiver<Snapshot>,
    handle: SharedHandle,
    stop: Arc<AtomicBool>,
}
impl Services {
    /// Isolated opt-in visual fixture: no bus, worker, hardware or app launch.
    #[cfg(feature = "visual-capture")]
    pub fn visual_fixture() -> Self {
        let (_, updates) = async_channel::bounded(1);
        Self {
            updates,
            handle: Arc::new(Mutex::new(None)),
            stop: Arc::new(AtomicBool::new(true)),
        }
    }
    pub fn start() -> Self {
        Self::launch(
            || (Connection::system().ok(), Connection::session().ok()),
            true,
            Some(lawn_toolkit::base::paths::config_home().join("cutefish")),
        )
    }
    fn launch(
        buses: impl FnOnce() -> (Option<Connection>, Option<Connection>) + Send + 'static,
        enable_audio: bool,
        config_root: Option<PathBuf>,
    ) -> Self {
        let (out, updates) = async_channel::bounded(1);
        let handle = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let (thread_handle, thread_stop) = (handle.clone(), stop.clone());
        let error_out = out.clone();
        if let Err(e) = std::thread::Builder::new()
            .name("lawn-panel-services".into())
            .spawn(move || {
                let ev = match EventLoop::new() {
                    Ok(ev) => ev,
                    Err(e) => {
                        let _ = out.force_send(unavailable_all(&format!("Event loop: {e}")));
                        return;
                    }
                };
                *thread_handle.lock().expect("service handle") = Some(ev.handle());
                let (system, session) = buses();
                if thread_stop.load(Ordering::Acquire) {
                    return;
                }
                let worker =
                    Worker::new(ev.clone(), system, session, out, enable_audio, config_root);
                WORKER.with(|slot| *slot.borrow_mut() = Rc::downgrade(&worker));
                worker.start();
                if !thread_stop.load(Ordering::Acquire)
                    && let Err(err) = ev.run()
                {
                    let _ = worker.out.force_send(unavailable_all(&format!(
                        "Service event loop stopped: {err}"
                    )));
                }
                WORKER.with(|slot| *slot.borrow_mut() = Weak::new());
                *thread_handle.lock().expect("service handle") = None;
            })
        {
            let _ = error_out.force_send(unavailable_all(&format!("Service thread: {e}")));
        }
        Self {
            updates,
            handle,
            stop,
        }
    }
    pub fn request(&self, cmd: Command) -> Result<(), String> {
        let handle = self
            .handle
            .lock()
            .map_err(|_| "Service thread failed")?
            .clone()
            .ok_or("Services not started")?;
        if handle.post(move |_| with_worker(|w| w.command(cmd))) {
            Ok(())
        } else {
            Err("Service thread stopped".into())
        }
    }
}
impl Drop for Services {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Ok(guard) = self.handle.lock()
            && let Some(handle) = &*guard
        {
            handle.post(|ev| ev.quit(0));
        }
    }
}

fn unavailable_all(reason: &str) -> Snapshot {
    Snapshot {
        bar: Default::default(),
        account: None,
        audio: Availability::Unavailable(reason.into()),
        media: Availability::Unavailable(reason.into()),
        battery: Availability::Unavailable(reason.into()),
        network: Availability::Unavailable(reason.into()),
        bluetooth: Availability::Unavailable(reason.into()),
        power: Availability::Unavailable(reason.into()),
        brightness: Availability::Unavailable(reason.into()),
        appearance: Availability::Unavailable(reason.into()),
        keyboard: Availability::Unavailable(reason.into()),
        timezone: Availability::Unavailable(reason.into()),
        error: None,
    }
}
thread_local! { static WORKER: RefCell<Weak<Worker>> = const { RefCell::new(Weak::new()) }; }
fn with_worker(f: impl FnOnce(&Rc<Worker>)) {
    WORKER.with(|slot| {
        if let Some(w) = slot.borrow().upgrade() {
            f(&w)
        }
    });
}
struct Source<T> {
    model: Rc<T>,
    _subscriptions: Vec<Subscription>,
}
#[derive(Clone, Copy)]
enum ServiceKind {
    Battery,
    Account,
    Power,
    Appearance,
    Keyboard,
    Time,
    Brightness,
}
const CORE: &str = "org.cutefish.Services";
const KEYBOARD: &str = "ru.medusium.lawn.Keyboard1";
const KEYBOARD_PATH: &str = "/ru/medusium/lawn/Keyboard";
const BRIGHT: &str = "org.cutefish.Services.Brightness";
const BRIGHT_PATH: &str = "/org/cutefish/Services/Brightness";
struct Worker {
    ev: Rc<EventLoop>,
    #[cfg(feature = "audio")]
    audio: RefCell<Option<Rc<crate::audio::AudioBridge>>>,
    #[cfg(feature = "audio")]
    enable_audio: bool,
    system: Option<Connection>,
    session: Option<Connection>,
    media: RefCell<Option<crate::media::Monitor>>,
    out: Sender<Snapshot>,
    last: RefCell<Option<Snapshot>>,
    state: RefCell<Snapshot>,
    battery: RefCell<Option<Source<Device>>>,
    battery_owner: RefCell<String>,
    battery_power: Cell<Option<bool>>,
    battery_power_call: RefCell<Slot>,
    battery_power_match: RefCell<Match>,
    account: RefCell<Option<Source<UserAccount>>>,
    local_account: Option<Account>,
    config_root: Option<PathBuf>,
    config_watches: RefCell<Vec<FileWatch>>,
    power: RefCell<Option<Source<PowerProfiles>>>,
    network: RefCell<Option<Source<Monitor>>>,
    network_model: RefCell<Model>,
    plugins: Plugins,
    bluetooth: RefCell<Option<Source<Manager>>>,
    appearance: RefCell<Option<Source<Appearance>>>,
    appearance_owner: RefCell<String>,
    keyboard_owner: RefCell<String>,
    keyboard_matches: RefCell<Vec<Slot>>,
    time: RefCell<Option<Source<TimeDate>>>,
    owner_watches: RefCell<Vec<NameWatch>>,
    bright_matches: RefCell<Vec<Match>>,
    bright_owner: RefCell<String>,
    power_owner: RefCell<String>,
}
impl Worker {
    fn new(
        ev: Rc<EventLoop>,
        system: Option<Connection>,
        session: Option<Connection>,
        out: Sender<Snapshot>,
        enable_audio: bool,
        config_root: Option<PathBuf>,
    ) -> Rc<Self> {
        let mut state = Snapshot::default();
        let local_account = config_root.as_ref().map(|_| Account {
            user_name: current_login_name(),
            icon_file: String::new(),
        });
        state.account = local_account.clone();
        if let Some(root) = &config_root {
            state.bar = crate::bar::Preferences::read(
                &root.join("shell.conf"),
                &root.join("services.conf"),
            );
        }
        if !cfg!(feature = "audio") || !enable_audio {
            state.audio = Availability::Unavailable(
                "Native audio unavailable in this build or fixture".into(),
            );
        }

        if system.is_none() {
            state.battery = Availability::Unavailable("UPower / system bus unavailable".into());
            state.network =
                Availability::Unavailable("NetworkManager / system bus unavailable".into());
            state.bluetooth = Availability::Unavailable("BlueZ / system bus unavailable".into());
            state.power =
                Availability::Unavailable("PowerProfiles / system bus unavailable".into());
            state.timezone = Availability::Unavailable("TimeDate / system bus unavailable".into());
        }
        if session.is_none() {
            state.media = Availability::Unavailable("MPRIS / session bus unavailable".into());
            state.brightness =
                Availability::Unavailable("Brightness / session bus unavailable".into());
            state.appearance =
                Availability::Unavailable("Appearance / session bus unavailable".into());
            state.keyboard = Availability::Unavailable("Keyboard / session bus unavailable".into());
        }
        let plugins = if system.is_some() {
            Plugins::system()
        } else {
            Plugins::default()
        };
        Rc::new(Self {
            ev,
            #[cfg(feature = "audio")]
            audio: Default::default(),
            #[cfg(feature = "audio")]
            enable_audio,
            system,
            session,
            media: Default::default(),
            out,
            state: RefCell::new(state),
            last: Default::default(),
            battery: Default::default(),
            battery_owner: Default::default(),
            battery_power: Default::default(),
            battery_power_call: Default::default(),
            battery_power_match: Default::default(),
            account: Default::default(),
            local_account,
            config_root,
            config_watches: Default::default(),
            power: Default::default(),
            network: Default::default(),
            network_model: Default::default(),
            plugins,
            bluetooth: Default::default(),
            appearance: Default::default(),
            appearance_owner: Default::default(),
            keyboard_owner: Default::default(),
            keyboard_matches: Default::default(),
            time: Default::default(),
            owner_watches: Default::default(),
            bright_matches: Default::default(),
            bright_owner: Default::default(),
            power_owner: Default::default(),
        })
    }
    fn publish(&self) {
        let value = self.state.borrow().clone();
        if self.last.borrow().as_ref() != Some(&value) {
            self.last.replace(Some(value.clone()));
            let _ = self.out.force_send(value);
        }
    }
    fn update(&self, f: impl FnOnce(&mut Snapshot)) {
        f(&mut self.state.borrow_mut());
        self.publish();
    }
    fn connect<T: 'static>(self: &Rc<Self>, signal: &Signal<T>, f: fn(&Worker)) -> Subscription {
        let w = Rc::downgrade(self);
        signal.connect(move |_| {
            if let Some(w) = w.upgrade() {
                f(&w)
            }
        })
    }
    fn watch(self: &Rc<Self>, bus: &Connection, name: &str, kind: ServiceKind) {
        let handle = self.ev.handle();
        match async_io::block_on(bus.watch_name(name, move |owner| {
            let owner = owner.to_owned();
            handle.post(move |_| with_worker(|w| w.owner(kind, owner)));
        })) {
            Ok(watch) => self.owner_watches.borrow_mut().push(watch),
            Err(err) => {
                self.owner(kind, String::new());
                self.update(|s| s.error = Some(format!("Watch {name}: {err}")));
            }
        }
    }
    fn start(self: &Rc<Self>) {
        self.publish();
        if let Some(root) = &self.config_root {
            for path in [root.join("shell.conf"), root.join("services.conf")] {
                let weak = Rc::downgrade(self);
                if let Ok(watch) = FileWatch::file(&self.ev, path, move || {
                    if let Some(w) = weak.upgrade() {
                        w.refresh_bar();
                    }
                }) {
                    self.config_watches.borrow_mut().push(watch);
                }
            }
        }
        #[cfg(feature = "audio")]
        if self.enable_audio {
            let weak = Rc::downgrade(self);
            let bridge = crate::audio::AudioBridge::start(self.ev.clone(), move |audio| {
                if let Some(s) = weak.upgrade() {
                    s.update(|state| state.audio = audio);
                }
            });
            self.audio.replace(Some(bridge));
        }
        if let Some(bus) = &self.system {
            self.watch(bus, UPOWER, ServiceKind::Battery);
            self.watch(bus, lawn_clients::accounts::SERVICE, ServiceKind::Account);
            self.watch(
                bus,
                lawn_clients::powerprofiles::SERVICE,
                ServiceKind::Power,
            );
            self.watch(bus, lawn_clients::timedate::SERVICE, ServiceKind::Time);
            match async_io::block_on(Monitor::new(&self.ev, bus.clone())) {
                Ok(m) => {
                    let mut subscriptions = vec![self.connect(&m.changed, Self::update_network)];
                    let w = Rc::downgrade(self);
                    subscriptions.push(m.failed.connect(move |error| {
                        if let Some(w) = w.upgrade() {
                            w.update(|s| {
                                if !matches!(s.network, Availability::Ready(_)) {
                                    s.network = Availability::Unavailable(error.clone());
                                }
                                s.error = Some(error)
                            });
                        }
                    }));
                    self.network.replace(Some(Source {
                        model: m,
                        _subscriptions: subscriptions,
                    }));
                    self.update_network();
                }
                Err(e) => self.update(|s| s.network = Availability::Unavailable(e.to_string())),
            }
            let m = Manager::new(&self.ev, Some(bus.clone()));
            let mut subscriptions = vec![
                self.connect(&m.changed, Self::update_bluetooth),
                self.connect(&m.ready_changed, Self::update_bluetooth),
                self.connect(&m.error_changed, Self::update_bluetooth),
            ];
            let w = Rc::downgrade(self);
            subscriptions.push(m.device_failed.connect(move |(_, message)| {
                if let Some(w) = w.upgrade() {
                    w.update(|s| s.error = Some(message))
                }
            }));
            self.bluetooth.replace(Some(Source {
                model: m,
                _subscriptions: subscriptions,
            }));
            self.update_bluetooth();
        }
        if let Some(bus) = &self.session {
            let handle = self.ev.handle();
            let monitor = crate::media::Monitor::start(bus.clone(), move |update| {
                handle.post(move |_| {
                    with_worker(|w| match update {
                        crate::media::Update::State(media) => w.update(|s| s.media = media),
                        crate::media::Update::Error(error) => w.update(|s| s.error = Some(error)),
                    })
                });
            });
            self.media.replace(Some(monitor));
            self.watch(bus, CORE, ServiceKind::Appearance);
            self.watch(bus, CORE, ServiceKind::Brightness);
            self.watch(bus, KEYBOARD, ServiceKind::Keyboard);
        }
    }
    fn owner(self: &Rc<Self>, kind: ServiceKind, owner: String) {
        let have = !owner.is_empty();
        match kind {
            ServiceKind::Battery => {
                self.battery_owner.replace(owner.clone());
                self.battery.replace(None);
                self.battery_power.set(None);
                *self.battery_power_match.borrow_mut() = Default::default();
                *self.battery_power_call.borrow_mut() = Default::default();
                self.update(|s| {
                    s.battery = if have {
                        Availability::Loading
                    } else {
                        Availability::Unavailable("UPower service unavailable".into())
                    }
                });
                if have {
                    let m = Device::new(&self.ev, DISPLAY_DEVICE, self.system.clone());
                    let subscriptions = vec![
                        self.connect(&m.ready_changed, Self::update_battery),
                        self.connect(&m.properties_changed, Self::update_battery),
                    ];
                    self.battery.replace(Some(Source {
                        model: m,
                        _subscriptions: subscriptions,
                    }));
                    self.watch_battery_power(owner);
                    self.update_battery();
                }
            }
            ServiceKind::Account => {
                self.account.take();
                self.update(|s| s.account = self.local_account.clone());
                if have {
                    let m = UserAccount::current(&self.ev, self.system.clone());
                    let subscriptions = vec![self.connect(&m.changed, Self::update_account)];
                    self.account.replace(Some(Source {
                        model: m,
                        _subscriptions: subscriptions,
                    }));
                    self.update_account();
                }
            }
            ServiceKind::Power => {
                self.power_owner.replace(owner.clone());
                self.power.replace(None);
                self.update(|s| {
                    s.power = if have {
                        Availability::Loading
                    } else {
                        Availability::Unavailable("PowerProfiles service unavailable".into())
                    }
                });
                if have {
                    let m = PowerProfiles::new(&self.ev, self.system.clone());
                    let subscriptions = vec![
                        self.connect(&m.ready_changed, Self::update_power),
                        self.connect(&m.profiles_changed, Self::update_power),
                        self.connect(&m.active_profile_changed, Self::update_power),
                        self.connect(&m.performance_degraded_changed, Self::update_power),
                    ];
                    self.power.replace(Some(Source {
                        model: m,
                        _subscriptions: subscriptions,
                    }));
                    self.update_power();
                }
            }
            ServiceKind::Appearance => {
                self.appearance_owner.replace(owner.clone());
                self.appearance.replace(None);
                self.update(|s| {
                    s.appearance = if have {
                        Availability::Loading
                    } else {
                        Availability::Unavailable("Appearance service unavailable".into())
                    }
                });
                if have {
                    let m = Appearance::new(&self.ev, self.session.clone());
                    let subscriptions = vec![self.connect(&m.changed, Self::update_appearance)];
                    self.appearance.replace(Some(Source {
                        model: m,
                        _subscriptions: subscriptions,
                    }));
                    self.update_appearance();
                }
            }
            ServiceKind::Keyboard => {
                self.keyboard_matches.borrow_mut().clear();
                self.keyboard_owner.replace(owner.clone());
                self.update(|s| {
                    s.keyboard = if have {
                        Availability::Loading
                    } else {
                        Availability::Unavailable("Keyboard service unavailable".into())
                    }
                });
                if have && let Some(bus) = &self.session {
                    let proxy = bus.proxy(&owner, KEYBOARD_PATH, KEYBOARD);
                    for member in ["layoutChanged", "layoutsChanged"] {
                        let handle = self.ev.handle();
                        let source = owner.clone();
                        match async_io::block_on(proxy.on_signal(member, move |_| {
                            let source = source.clone();
                            handle.post(move |_| {
                                with_worker(|worker| {
                                    if *worker.keyboard_owner.borrow() == source {
                                        worker.refresh_keyboard();
                                    }
                                })
                            });
                        })) {
                            Ok(slot) => self.keyboard_matches.borrow_mut().push(slot),
                            Err(error) => {
                                self.keyboard_matches.borrow_mut().clear();
                                self.update(|s| {
                                    s.keyboard = Availability::Unavailable(format!(
                                        "Keyboard signal subscription: {error}"
                                    ))
                                });
                                return;
                            }
                        }
                    }
                    self.refresh_keyboard();
                }
            }
            ServiceKind::Time => {
                self.time.replace(None);
                self.update(|s| {
                    s.timezone = if have {
                        Availability::Loading
                    } else {
                        Availability::Unavailable("TimeDate service unavailable".into())
                    }
                });
                if have {
                    let m = TimeDate::new(&self.ev, self.system.clone());
                    let subscriptions = vec![self.connect(&m.changed, Self::update_time)];
                    self.time.replace(Some(Source {
                        model: m,
                        _subscriptions: subscriptions,
                    }));
                    self.update_time();
                }
            }
            ServiceKind::Brightness => {
                self.bright_matches.borrow_mut().clear();
                self.bright_owner.replace(owner.clone());
                self.update(|s| {
                    s.brightness = if have {
                        Availability::Loading
                    } else {
                        Availability::Unavailable("Brightness service unavailable".into())
                    }
                });
                if have && let Some(bus) = &self.session {
                    let proxy = bus.proxy(&owner, BRIGHT_PATH, BRIGHT);
                    for member in ["displaysChanged", "displayBrightnessChanged"] {
                        let handle = self.ev.handle();
                        let source = owner.clone();
                        match async_io::block_on(proxy.on_signal(member, move |msg| {
                            let source = source.clone();
                            let value = if member == "displayBrightnessChanged" {
                                msg.body().deserialize::<(String, i32)>().ok()
                            } else {
                                None
                            };
                            handle.post(move |_| {
                                with_worker(|w| {
                                    if *w.bright_owner.borrow() != source {
                                        return;
                                    }
                                    if let Some((id, pct)) = value {
                                        w.update(|s| {
                                            apply_brightness_signal(
                                                &mut s.brightness,
                                                &source,
                                                &id,
                                                pct,
                                            )
                                        });
                                    } else {
                                        w.refresh_brightness();
                                    }
                                })
                            });
                        })) {
                            Ok(slot) => self.bright_matches.borrow_mut().push(slot),
                            Err(e) => {
                                self.bright_matches.borrow_mut().clear();
                                self.update(|s| {
                                    s.brightness = Availability::Unavailable(format!(
                                        "Brightness signal subscription: {e}"
                                    ))
                                });
                                return;
                            }
                        }
                    }
                    self.refresh_brightness();
                }
            }
        }
    }
    fn refresh_bar(&self) {
        if let Some(root) = &self.config_root {
            let value = crate::bar::Preferences::read(
                &root.join("shell.conf"),
                &root.join("services.conf"),
            );
            self.update(|s| s.bar = value);
        }
    }
    fn update_account(&self) {
        if let Some(source) = self.account.borrow().as_ref() {
            let user_name = source.model.user_name();
            let user_name = if user_name.is_empty() {
                self.local_account
                    .as_ref()
                    .map_or_else(String::new, |a| a.user_name.clone())
            } else {
                user_name
            };
            let value = Account {
                user_name,
                icon_file: source.model.icon_file_name(),
            };
            self.update(|s| s.account = Some(value));
        }
    }
    fn watch_battery_power(&self, owner: String) {
        let Some(bus) = &self.system else {
            return;
        };
        let proxy = bus.proxy(&owner, lawn_clients::upower::PATH, UPOWER);
        let handle = self.ev.handle();
        let current = owner.clone();
        if let Ok(watch) = async_io::block_on(proxy.on_properties_changed(move |props, invalid| {
            let changed = get::<bool>(props.get("OnBattery"));
            if changed.is_none() && !invalid.iter().any(|name| name == "OnBattery") {
                return;
            }
            let owner = current.clone();
            handle.post(move |_| {
                with_worker(|w| {
                    if *w.battery_owner.borrow() != owner {
                        return;
                    }
                    if let Some(value) = changed {
                        w.battery_power.set(Some(value));
                        w.update_battery();
                    } else {
                        w.refresh_battery_power();
                    }
                })
            });
        })) {
            drop(self.battery_power_match.replace(watch));
        }
        self.refresh_battery_power();
    }
    fn refresh_battery_power(&self) {
        let owner = self.battery_owner.borrow().clone();
        let Some(bus) = &self.system else {
            return;
        };
        if owner.is_empty() {
            return;
        }
        let proxy = bus.proxy(&owner, lawn_clients::upower::PATH, UPOWER);
        let handle = self.ev.handle();
        drop(self.battery_power_call.replace(proxy.get_property_async(
            "OnBattery",
            move |reply| {
                let value = reply.ok().and_then(|v| bool::try_from(v).ok());
                handle.post(move |_| {
                    with_worker(|w| {
                        if *w.battery_owner.borrow() == owner {
                            w.battery_power.set(value);
                            w.update_battery();
                        }
                    })
                });
            },
        )));
    }
    fn update_battery(&self) {
        if let Some(source) = self.battery.borrow().as_ref() {
            let m = &source.model;
            let mut value = if m.is_ready() {
                battery_from(&m.properties())
            } else {
                Availability::Loading
            };
            if let Availability::Ready(b) = &mut value {
                b.on_battery = self.battery_power.get();
            }
            self.update(|s| s.battery = value);
        }
    }
    fn update_network(&self) {
        if let Some(source) = self.network.borrow().as_ref() {
            let value = match source.model.snapshot() {
                Some(s) => {
                    let mut active: Vec<String> = s
                        .active_connections()
                        .iter()
                        .filter_map(|p| {
                            let state: u32 = get(s.property(p.as_str(), ACTIVE, "State"))?;
                            (state == 2)
                                .then(|| get(s.property(p.as_str(), ACTIVE, "Id")))
                                .flatten()
                        })
                        .collect();
                    active.sort();
                    active.dedup();
                    let mut model = self.network_model.borrow_mut();
                    model.rebuild(
                        &s,
                        &std::env::var("LANG").unwrap_or_default(),
                        &self.plugins,
                    );
                    let mut choices = Vec::new();
                    for r in model.list(Type::Wireless, |a, b| a.cmp(b)) {
                        choices.push(NetworkChoice {
                            key: r.key.clone(),
                            name: r.unique_name.clone(),
                            signal: r.signal,
                            profile: r.connection.clone(),
                            device: r.device.clone(),
                            access_point: r.access_point.clone(),
                            active: r.active_state == 2,
                            can_activate: r.can_activate,
                        });
                    }

                    let devices = s.devices();
                    let wired = devices
                        .iter()
                        .any(|d| s.device_type(d) == 1 && s.device_state(d) == 100);
                    let hotspot = devices.iter().any(|d| {
                        s.device_type(d) == 2
                            && s.device_state(d) == 100
                            && get::<u32>(s.property(d.as_str(), WIRELESS, "Mode")) == Some(3)
                    });
                    let wireless_signal =
                        choices.iter().filter(|n| n.active).map(|n| n.signal).max();
                    Availability::Ready(Network {
                        owner: s.owner.clone(),
                        wifi: get(s.manager("WirelessEnabled")),
                        hardware_wifi: get(s.manager("WirelessHardwareEnabled")),
                        wired_available: s.enabled_connections().wired_available,
                        wired,
                        hotspot,
                        wireless_signal,
                        active,
                        choices,
                    })
                }
                None => Availability::Unavailable("NetworkManager has no current snapshot".into()),
            };
            self.update(|s| s.network = value);
        }
    }
    fn update_bluetooth(&self) {
        if let Some(source) = self.bluetooth.borrow().as_ref() {
            let m = &source.model;
            let value = if !m.ready() {
                Availability::Loading
            } else if !m.available() {
                Availability::Unavailable(if m.error_text().is_empty() {
                    "No Bluetooth adapter / service".into()
                } else {
                    m.error_text()
                })
            } else {
                let mut connected: Vec<_> = m
                    .devices()
                    .iter()
                    .filter(|d| d.connected())
                    .map(|d| d.name())
                    .collect();
                connected.sort();
                connected.dedup();
                let mut paired: Vec<_> = m
                    .devices()
                    .iter()
                    .filter(|d| d.paired())
                    .map(|d| BluetoothDevice {
                        path: d.path.clone(),
                        name: d.name(),
                        connected: d.connected(),
                        busy: d.busy(),
                    })
                    .collect();
                paired.sort_by(|a, b| a.name.cmp(&b.name).then(a.path.cmp(&b.path)));

                Availability::Ready(Bluetooth {
                    enabled: m.enabled(),
                    connected,
                    paired,
                    error: m.error_text(),
                })
            };
            self.update(|s| s.bluetooth = value);
        }
    }
    fn update_power(&self) {
        if let Some(source) = self.power.borrow().as_ref() {
            let m = &source.model;
            let profiles = m.profiles();
            let active = m.active_profile();
            let value = if !m.is_ready() {
                Availability::Loading
            } else if profiles.is_empty() || active.is_empty() {
                Availability::Unavailable("Power profile data unavailable".into())
            } else {
                Availability::Ready(Power {
                    owner: self.power_owner.borrow().clone(),
                    active,
                    profiles,
                    degraded: m.performance_degraded(),
                })
            };
            self.update(|s| s.power = value);
        }
    }
    fn update_appearance(&self) {
        if let Some(source) = self.appearance.borrow().as_ref() {
            let m = &source.model;
            let v = if m.is_available() {
                Availability::Ready(AppearanceState {
                    owner: self.appearance_owner.borrow().clone(),
                    dark: m.dark_mode(),
                    reduce_transparency: m.reduce_transparency(),
                    icon_theme: m.icon_theme(),
                    font_family: m.font_family(),
                })
            } else {
                Availability::Unavailable("Appearance settings unavailable".into())
            };
            self.update(|s| s.appearance = v);
        }
    }
    fn update_time(&self) {
        if let Some(source) = self.time.borrow().as_ref() {
            let m = &source.model;
            let v = if m.is_available() && !m.timezone().is_empty() {
                Availability::Ready(m.timezone())
            } else {
                Availability::Unavailable("TimeDate settings unavailable".into())
            };
            self.update(|s| s.timezone = v);
        }
    }
    fn refresh_keyboard(&self) {
        let owner = self.keyboard_owner.borrow().clone();
        let Some(bus) = &self.session else {
            return;
        };
        if owner.is_empty() {
            return;
        }
        let proxy = bus.proxy(&owner, KEYBOARD_PATH, KEYBOARD);
        let result = async_io::block_on(read_keyboard(&proxy, owner));
        self.update(|s| {
            s.keyboard = match result {
                Ok(data) => Availability::Ready(data),
                Err(error) => Availability::Unavailable(error),
            }
        });
    }
    fn refresh_brightness(&self) {
        let owner = self.bright_owner.borrow().clone();
        let Some(bus) = &self.session else {
            return;
        };
        if owner.is_empty() {
            return;
        }
        let proxy = bus.proxy(&owner, BRIGHT_PATH, BRIGHT);
        let v = async_io::block_on(read_brightness(&proxy, owner));
        self.update(|s| {
            s.brightness = match v {
                Ok(b) => Availability::Ready(b),
                Err(e) => Availability::Unavailable(e.to_string()),
            }
        });
    }
    fn command(&self, cmd: Command) {
        let result: Result<(), String> = match cmd {
            Command::Media { target, action } => self
                .media
                .borrow()
                .as_ref()
                .ok_or_else(|| "MPRIS session unavailable".into())
                .and_then(|media| media.request(target, action)),
            #[cfg(feature = "audio")]
            Command::AudioVolume {
                generation,
                id,
                serial,
                percent,
            } => self
                .audio
                .borrow()
                .as_ref()
                .ok_or("Audio backend unavailable".to_owned())
                .and_then(|a| {
                    a.set_volume(generation, id, &serial, percent)
                        .map_err(|e| e.to_string())
                }),
            #[cfg(feature = "audio")]
            Command::AudioMuted {
                generation,
                id,
                serial,
                muted,
            } => self
                .audio
                .borrow()
                .as_ref()
                .ok_or("Audio backend unavailable".to_owned())
                .and_then(|a| {
                    a.set_muted(generation, id, &serial, muted)
                        .map_err(|e| e.to_string())
                }),
            Command::Wifi { owner, enabled } => (|| {
                let current = self.network.borrow();
                let client = current
                    .as_ref()
                    .and_then(|s| s.model.client())
                    .filter(|c| c.owner() == owner)
                    .ok_or("NetworkManager owner changed")?;
                async_io::block_on(client.set_wireless_enabled(enabled)).map_err(|e| e.to_string())
            })(),
            Command::WifiScan { owner } => (|| {
                let current = self.network.borrow();
                let m = current.as_ref().ok_or("NetworkManager unavailable")?;
                if !m.model.client().is_some_and(|c| c.owner() == owner) {
                    return Err("NetworkManager owner changed".into());
                }
                m.model.request_scan(None);
                Ok(())
            })(),
            Command::WifiConnection {
                owner,
                key,
                connect,
            } => (|| {
                use lawn_toolkit::base::dbus_types::OwnedObjectPath;
                let choice = match &self.state.borrow().network {
                    Availability::Ready(n) if n.owner == owner => {
                        n.choices.iter().find(|r| r.key == key).cloned()
                    }
                    _ => None,
                }
                .ok_or("Network or owner changed")?;
                let current = self.network.borrow();
                let monitor = &current.as_ref().ok_or("NetworkManager unavailable")?.model;
                let client = monitor
                    .client()
                    .filter(|c| c.owner() == owner)
                    .ok_or("NetworkManager owner changed")?;
                let profile = OwnedObjectPath::try_from(choice.profile.as_str())
                    .map_err(|_| "Select an already saved Wi-Fi connection")?;
                if profile.as_str() == "/" {
                    return Err("Select an already saved Wi-Fi connection".into());
                }
                if connect {
                    if choice.active || !choice.can_activate {
                        return Err("Network no longer connectable".into());
                    }
                    let device = OwnedObjectPath::try_from(choice.device.as_str())
                        .map_err(|_| "Wi-Fi device changed")?;
                    let ap = OwnedObjectPath::try_from(if choice.access_point.is_empty() {
                        "/"
                    } else {
                        choice.access_point.as_str()
                    })
                    .map_err(|_| "Access point changed")?;
                    async_io::block_on(monitor.activate_profile(&profile, &device, &ap))
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                } else {
                    let active = monitor
                        .snapshot()
                        .and_then(|s| s.active_for_profile(&profile))
                        .ok_or("Connection is no longer active")?;
                    async_io::block_on(client.deactivate(&active)).map_err(|e| e.to_string())
                }
            })(),
            Command::Bluetooth { enabled } => (|| {
                let current = self.bluetooth.borrow();
                let m = current
                    .as_ref()
                    .filter(|s| s.model.available())
                    .ok_or("Bluetooth unavailable")?;
                m.model.set_enabled(enabled);
                Ok(())
            })(),
            Command::BluetoothDevice { path, connect } => (|| {
                let current = self.bluetooth.borrow();
                let source = current
                    .as_ref()
                    .filter(|s| s.model.available())
                    .ok_or("Bluetooth unavailable")?;
                let device = source
                    .model
                    .object(&path)
                    .filter(|d| d.is_device() && d.paired() && !d.busy())
                    .ok_or("Paired device changed or busy")?;
                if connect && !device.connected() {
                    device.connect_to_device();
                } else if !connect && device.connected() {
                    device.disconnect_from_device();
                }
                Ok(())
            })(),
            Command::KeyboardLayout { owner, layout } => (|| {
                if owner != *self.keyboard_owner.borrow()
                    || !matches!(&self.state.borrow().keyboard,Availability::Ready(k) if k.owner==owner && k.layouts.contains(&layout))
                {
                    return Err("Keyboard layout or owner changed".into());
                }
                let bus = self.session.as_ref().ok_or("Session bus unavailable")?;
                let daemon = bus.proxy(
                    "org.freedesktop.DBus",
                    "/org/freedesktop/DBus",
                    "org.freedesktop.DBus",
                );
                let live: String = async_io::block_on(daemon.call("GetNameOwner", &(KEYBOARD,)))
                    .map_err(|e| e.to_string())?;
                if live != owner {
                    return Err("Keyboard owner changed".into());
                }
                let proxy = bus.proxy(&owner, KEYBOARD_PATH, KEYBOARD);
                // setLayout also accepts new entries in the source service.
                // The panel may only choose an already configured current member.
                let current = async_io::block_on(read_keyboard(&proxy, owner))?;
                if !current.layouts.contains(&layout) {
                    return Err("Keyboard layout no longer configured".into());
                }
                let ok: bool = async_io::block_on(proxy.call("setLayout", &(layout.as_str(),)))
                    .map_err(|e| e.to_string())?;
                if !ok {
                    return Err("Keyboard service rejected layout".into());
                }
                self.refresh_keyboard();
                Ok(())
            })(),
            Command::DarkMode { owner, dark } => (|| {
                if !appearance_owner_current(
                    &self.state.borrow().appearance,
                    &self.appearance_owner.borrow(),
                    &owner,
                ) {
                    return Err("Appearance owner changed".into());
                }
                let bus = self.session.as_ref().ok_or("Session bus unavailable")?;
                let daemon = bus.proxy(
                    "org.freedesktop.DBus",
                    "/org/freedesktop/DBus",
                    "org.freedesktop.DBus",
                );
                let live: String = async_io::block_on(daemon.call("GetNameOwner", &(CORE,)))
                    .map_err(|e| e.to_string())?;
                if live != owner {
                    return Err("Appearance owner changed".into());
                }
                // Preserve Framework's setDarkMode wire contract, but address
                // the verified unique owner rather than a recycled service.
                // No optimistic UI mutation: its model's signal remains authoritative.
                async_io::block_on(send_dark_mode(bus, &owner, dark)).map_err(|e| e.to_string())
            })(),
            Command::PowerProfile { owner, profile } => (|| {
                if owner != *self.power_owner.borrow()
                    || !matches!(&self.state.borrow().power, Availability::Ready(p) if p.profiles.contains(&profile))
                {
                    return Err("Power profile owner or choices changed".into());
                }
                let bus = self.system.as_ref().ok_or("System bus unavailable")?;
                let proxy = bus.proxy(
                    &owner,
                    lawn_clients::powerprofiles::PATH,
                    lawn_clients::powerprofiles::SERVICE,
                );
                // Framework's current setter is optimistic and does not surface the
                // method result. Keep its model as authority; await only the
                // original property write via the shared Toolkit transport.
                let value: Variant = lawn_toolkit::base::dbus_types::Value::from(profile.as_str())
                    .try_to_owned()
                    .map_err(|e| e.to_string())?;
                async_io::block_on(proxy.set_property("ActiveProfile", &value))
                    .map_err(|e| e.to_string())
            })(),
            Command::Brightness { owner, id, percent } => (|| {
                if percent > 100
                    || owner != *self.bright_owner.borrow()
                    || !matches!(&self.state.borrow().brightness,Availability::Ready(b) if b.displays.iter().any(|d|d.id==id))
                {
                    return Err("Display or owner changed".into());
                }
                let bus = self.session.as_ref().ok_or("Session bus unavailable")?;
                let proxy = bus.proxy(&owner, BRIGHT_PATH, BRIGHT);
                // Await the method acknowledgment; the property signal remains authoritative.
                async_io::block_on(
                    proxy.call::<_, ()>("setDisplayBrightness", &(id.as_str(), i32::from(percent))),
                )
                .map_err(|e| e.to_string())?;
                self.refresh_brightness();
                Ok(())
            })(),
        };
        self.update(|s| s.error = result.err());
    }
}
async fn read_brightness(
    proxy: &lawn_toolkit::base::dbus::Proxy,
    owner: String,
) -> lawn_toolkit::base::dbus::Reply<Brightness> {
    let ids = proxy.call::<_, Vec<String>>("displays", &()).await?;
    let mut displays = Vec::new();
    let mut unavailable = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for id in ids.into_iter().take(64) {
        if !seen.insert(id.clone()) {
            continue;
        }
        match proxy
            .call::<_, i32>("displayBrightness", &(id.as_str(),))
            .await
        {
            Ok(percent) if (0..=100).contains(&percent) => displays.push(DisplayBrightness {
                id,
                percent: percent as u8,
            }),
            Ok(_) => unavailable.push((id, "Brightness value unavailable".into())),
            Err(e) => unavailable.push((id, e.to_string())),
        }
    }
    Ok(Brightness {
        owner,
        displays,
        unavailable,
    })
}
// Source AppMenusView uses the logged-in Unix account to choose the real
// Framework fallback avatar color. This is not an authorization identity.
fn current_login_name() -> String {
    let mut buffer = vec![0u8; 16_384];
    loop {
        let mut pw = std::mem::MaybeUninit::<libc::passwd>::uninit();
        let mut result = std::ptr::null_mut();
        // SAFETY: getuid has no prerequisites; passwd, result and buffer
        // are writable for the duration of getpwuid_r.
        let code = unsafe {
            libc::getpwuid_r(
                libc::getuid(),
                pw.as_mut_ptr(),
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                &mut result,
            )
        };
        if code == 0 {
            return if result.is_null() {
                String::new()
            } else {
                // SAFETY: result is a live passwd record backed by buffer.
                unsafe { std::ffi::CStr::from_ptr((*result).pw_name) }
                    .to_string_lossy()
                    .into_owned()
            };
        };
        if code != libc::ERANGE || buffer.len() >= 1024 * 1024 {
            return String::new();
        }
        buffer.resize(buffer.len() * 2, 0);
    }
}
fn get<T: TryFrom<Variant>>(value: Option<&Variant>) -> Option<T> {
    T::try_from(value?.try_clone().ok()?).ok()
}
fn battery_from(props: &VariantMap) -> Availability<Battery> {
    let present = get::<bool>(props.get("IsPresent"));
    let kind = get::<u32>(props.get("Type"));
    let percent =
        get::<f64>(props.get("Percentage")).filter(|v| v.is_finite() && (0.0..=100.0).contains(v));
    if present == Some(true)
        && kind == Some(2)
        && let Some(p) = percent
    {
        Availability::Ready(Battery {
            percent: p.round() as u8,
            state: get(props.get("State")),
            on_battery: None,
        })
    } else {
        Availability::Unavailable(if present == Some(false) {
            "No battery".into()
        } else {
            "Battery data unavailable".into()
        })
    }
}
fn apply_brightness_signal(
    state: &mut Availability<Brightness>,
    owner: &str,
    id: &str,
    percent: i32,
) {
    if let Availability::Ready(b) = state
        && b.owner == owner
        && (0..=100).contains(&percent)
        && let Some(d) = b.displays.iter_mut().find(|d| d.id == id)
    {
        d.percent = percent as u8
    }
}

async fn read_keyboard(
    proxy: &lawn_toolkit::base::dbus::Proxy,
    owner: String,
) -> Result<KeyboardLayout, String> {
    let properties = proxy.get_all().await.map_err(|e| e.to_string())?;
    let current: String =
        get(properties.get("layout")).ok_or("Keyboard active layout unavailable")?;
    let layouts: Vec<String> =
        get(properties.get("layouts")).ok_or("Keyboard layouts unavailable")?;
    if layouts.len() > 128
        || layouts
            .iter()
            .any(|id| id.is_empty() || id.len() > 128 || id.chars().any(char::is_control))
        || !layouts.contains(&current)
    {
        return Err("Keyboard supplied an invalid layout snapshot".into());
    }
    Ok(KeyboardLayout {
        owner,
        current,
        layouts,
    })
}
fn appearance_owner_current(
    value: &Availability<AppearanceState>,
    tracked: &str,
    requested: &str,
) -> bool {
    !tracked.is_empty()
        && requested == tracked
        && matches!(value,Availability::Ready(state) if state.owner==requested)
}
async fn send_dark_mode(
    bus: &Connection,
    owner: &str,
    dark: bool,
) -> lawn_toolkit::base::dbus::Reply<()> {
    let proxy = bus.proxy(
        owner,
        lawn_clients::appearance::PATH,
        lawn_clients::appearance::INTERFACE,
    );
    proxy.send("setDarkMode", &(dark,)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_or_invalid_battery_is_not_zero_percent() {
        let mut p = VariantMap::new();
        assert!(matches!(battery_from(&p), Availability::Unavailable(_)));
        p.insert("IsPresent".into(), true.into());
        p.insert("Type".into(), 2u32.into());
        p.insert("Percentage".into(), f64::NAN.into());
        assert!(matches!(battery_from(&p), Availability::Unavailable(_)));
        p.insert("Percentage".into(), 53.4f64.into());
        assert_eq!(
            battery_from(&p),
            Availability::Ready(Battery {
                percent: 53,
                state: None,
                on_battery: None,
            })
        );
    }
    #[test]
    fn brightness_updates_only_live_owner_and_connector() {
        let mut s = Availability::Ready(Brightness {
            owner: ":1.2".into(),
            displays: vec![DisplayBrightness {
                id: "card0-eDP-1".into(),
                percent: 40,
            }],
            unavailable: vec![],
        });
        apply_brightness_signal(&mut s, ":1.1", "card0-eDP-1", 100);
        apply_brightness_signal(&mut s, ":1.2", "wrong", 100);
        apply_brightness_signal(&mut s, ":1.2", "card0-eDP-1", 101);
        assert!(matches!(&s,Availability::Ready(b) if b.displays[0].percent==40));
        apply_brightness_signal(&mut s, ":1.2", "card0-eDP-1", 55);
        assert!(matches!(&s,Availability::Ready(b) if b.displays[0].percent==55));
    }
    #[test]
    fn dark_mode_owner_must_match_current_authoritative_snapshot() {
        let ready = Availability::Ready(AppearanceState {
            owner: ":1.2".into(),
            dark: false,
            reduce_transparency: false,
            icon_theme: String::new(),
            font_family: String::new(),
        });
        assert!(appearance_owner_current(&ready, ":1.2", ":1.2"));
        assert!(!appearance_owner_current(&ready, ":1.3", ":1.2"));
        assert!(!appearance_owner_current(&ready, ":1.2", ":1.3"));
        assert!(!appearance_owner_current(
            &Availability::Loading,
            ":1.2",
            ":1.2"
        ));
    }
    struct FakeAppearance(std::sync::Arc<std::sync::atomic::AtomicBool>);
    #[zbus::interface(name = "org.cutefish.Services.Appearance")]
    impl FakeAppearance {
        #[zbus(name = "setDarkMode")]
        fn set_dark_mode(&self, dark: bool) {
            self.0.store(dark, Ordering::Release);
        }
    }
    #[test]
    fn actual_dark_mode_wire_targets_unique_memory_peer() {
        async_io::block_on(async {
            let (a, b) = zbus::connection::socket::Channel::pair();
            let guid = zbus::Guid::generate();
            let dark = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let _server = zbus::connection::Builder::authenticated_socket(a, guid.clone())
                .unwrap()
                .p2p()
                .unique_name(":1.2")
                .unwrap()
                .serve_at(lawn_clients::appearance::PATH, FakeAppearance(dark.clone()))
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
            send_dark_mode(&bus, ":1.2", true).await.unwrap();
            let end = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while !dark.load(Ordering::Acquire) {
                assert!(std::time::Instant::now() < end);
                async_io::Timer::after(std::time::Duration::from_millis(1)).await;
            }
        });
    }
    struct FakeKeyboard(std::sync::Mutex<String>);
    #[zbus::interface(name = "ru.medusium.lawn.Keyboard1")]
    impl FakeKeyboard {
        #[zbus(property, name = "layout")]
        fn layout(&self) -> String {
            self.0.lock().unwrap().clone()
        }
        #[zbus(property, name = "layouts")]
        fn layouts(&self) -> Vec<String> {
            vec!["us".into(), "ru".into()]
        }
        #[zbus(name = "setLayout")]
        async fn set_layout(
            &self,
            layout: String,
            #[zbus(signal_emitter)] emitter: zbus::object_server::SignalEmitter<'_>,
        ) -> zbus::fdo::Result<bool> {
            if !self.layouts().contains(&layout) {
                return Ok(false);
            }
            *self.0.lock().unwrap() = layout;
            Self::emit_layout_changed(&emitter)
                .await
                .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))?;
            Ok(true)
        }
        #[zbus(signal, name = "layoutChanged")]
        async fn emit_layout_changed(
            emitter: &zbus::object_server::SignalEmitter<'_>,
        ) -> zbus::Result<()>;
    }
    #[test]
    fn actual_keyboard_snapshot_and_selection_wire() {
        async_io::block_on(async {
            let (a, b) = zbus::connection::socket::Channel::pair();
            let guid = zbus::Guid::generate();
            let _server = zbus::connection::Builder::authenticated_socket(a, guid.clone())
                .unwrap()
                .p2p()
                .unique_name(":1.2")
                .unwrap()
                .serve_at(
                    "/ru/medusium/lawn/Keyboard",
                    FakeKeyboard(std::sync::Mutex::new("us".into())),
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
            assert_eq!(KEYBOARD, "ru.medusium.lawn.Keyboard1");
            assert_eq!(KEYBOARD_PATH, "/ru/medusium/lawn/Keyboard");
            let proxy = bus.proxy(":1.2", KEYBOARD_PATH, KEYBOARD);
            let changed = Arc::new(AtomicBool::new(false));
            let observed = changed.clone();
            let _watch = proxy
                .on_signal("layoutChanged", move |_| {
                    observed.store(true, Ordering::Release)
                })
                .await
                .unwrap();
            let snap = read_keyboard(&proxy, ":1.2".into()).await.unwrap();
            assert_eq!(snap.current, "us");
            assert_eq!(snap.layouts, ["us", "ru"]);
            let ok: bool = proxy.call("setLayout", &("ru",)).await.unwrap();
            assert!(ok);
            let end = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while !changed.load(Ordering::Acquire) {
                assert!(std::time::Instant::now() < end);
                async_io::Timer::after(std::time::Duration::from_millis(1)).await;
            }
            assert_eq!(
                read_keyboard(&proxy, ":1.2".into()).await.unwrap().current,
                "ru"
            );
            let unconfigured: bool = proxy.call("setLayout", &("de",)).await.unwrap();
            assert!(!unconfigured);
            assert_eq!(
                read_keyboard(&proxy, ":1.2".into()).await.unwrap().current,
                "ru"
            );
        });
    }
    struct FakeBrightness(std::sync::atomic::AtomicI32);
    #[zbus::interface(name = "org.cutefish.Services.Brightness")]
    impl FakeBrightness {
        #[zbus(name = "displays")]
        fn displays(&self) -> Vec<String> {
            vec!["card0-eDP-1".into(), "card0-HDMI-A-1".into()]
        }
        #[zbus(name = "displayBrightness")]
        fn display_brightness(&self, id: &str) -> zbus::fdo::Result<i32> {
            if id == "card0-eDP-1" {
                Ok(self.0.load(Ordering::Acquire))
            } else {
                Err(zbus::fdo::Error::Failed("DDC unavailable".into()))
            }
        }
        #[zbus(name = "setDisplayBrightness")]
        fn set_display_brightness(&self, id: &str, value: i32) -> zbus::fdo::Result<()> {
            if id != "card0-eDP-1" || !(0..=100).contains(&value) {
                return Err(zbus::fdo::Error::InvalidArgs("invalid display".into()));
            }
            self.0.store(value, Ordering::Release);
            Ok(())
        }
    }
    #[test]
    fn actual_brightness_wire_and_partial_failure_on_memory_peer() {
        async_io::block_on(async {
            let (a, b) = zbus::connection::socket::Channel::pair();
            let guid = zbus::Guid::generate();
            let _server = zbus::connection::Builder::authenticated_socket(a, guid.clone())
                .unwrap()
                .p2p()
                .unique_name(":1.2")
                .unwrap()
                .serve_at(
                    BRIGHT_PATH,
                    FakeBrightness(std::sync::atomic::AtomicI32::new(42)),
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
            let proxy = bus.proxy(":1.2", BRIGHT_PATH, BRIGHT);
            let first = read_brightness(&proxy, ":1.2".into()).await.unwrap();
            assert_eq!(
                first.displays,
                vec![DisplayBrightness {
                    id: "card0-eDP-1".into(),
                    percent: 42
                }]
            );
            assert_eq!(first.unavailable[0].0, "card0-HDMI-A-1");
            assert!(
                proxy
                    .call::<_, ()>("setDisplayBrightness", &("card0-eDP-1", 63i32))
                    .await
                    .is_ok()
            );
            assert_eq!(
                read_brightness(&proxy, ":1.2".into())
                    .await
                    .unwrap()
                    .displays[0]
                    .percent,
                63
            );
            assert!(
                proxy
                    .call::<_, ()>("setDisplayBrightness", &("card0-HDMI-A-1", 63i32))
                    .await
                    .is_err()
            );
        })
    }
    #[test]
    fn isolated_no_bus_worker_emits_unavailable_and_stops() {
        let svc = Services::launch(|| (None, None), false, None);
        let state = async_io::block_on(async {
            futures_lite::future::or(async { svc.updates.recv().await.ok() }, async {
                async_io::Timer::after(std::time::Duration::from_secs(3)).await;
                None
            })
            .await
        })
        .expect("service snapshot");
        assert!(matches!(state.audio, Availability::Unavailable(_)));
        assert!(matches!(state.battery, Availability::Unavailable(_)));
        assert!(matches!(state.network, Availability::Unavailable(_)));
        assert!(matches!(state.brightness, Availability::Unavailable(_)));
        assert!(matches!(state.bluetooth, Availability::Unavailable(_)));
    }
}

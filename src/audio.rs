// SPDX-License-Identifier: MIT
//! Existing Framework PipeWire session integrated with Toolkit's readiness
//! dispatcher. One owner, no periodic audio dispatch while connected.
use crate::services::{Audio, Availability};
use lawn_clients::audio::{AudioModel, AudioObject, Kind, Session};
use lawn_toolkit::base::event_loop::EventLoop;
use std::{
    cell::{Cell, RefCell},
    io,
    rc::Rc,
    time::{Duration, Instant},
};

pub(crate) struct AudioBridge {
    ev: Rc<EventLoop>,
    session: RefCell<Session>,
    output: RefCell<Rc<AudioModel>>,
    watch: Cell<Option<u64>>,
    retry: Cell<Option<u64>>,
    generation: Cell<u64>,
    out: Box<dyn Fn(Availability<Audio>)>,
}
impl AudioBridge {
    pub(crate) fn start(
        ev: Rc<EventLoop>,
        out: impl Fn(Availability<Audio>) + 'static,
    ) -> Rc<Self> {
        let session = Session::new(None);
        let output = session.model(Kind::Sink);
        let bridge = Rc::new(Self {
            ev,
            session: RefCell::new(session),
            output: RefCell::new(output),
            watch: Cell::new(None),
            retry: Cell::new(None),
            generation: Cell::new(0),
            out: Box::new(out),
        });
        bridge.dispatch(0);
        bridge
    }
    fn unwatch(&self) {
        if let Some(id) = self.watch.take() {
            self.ev.unwatch(id);
        }
    }
    fn stop_retry(&self) {
        if let Some(id) = self.retry.take() {
            self.ev.stop_timer(id);
        }
    }
    fn schedule(self: &Rc<Self>, delay: Duration) {
        self.stop_retry();
        let weak = Rc::downgrade(self);
        match self.ev.start_timer(delay, false, move |_| {
            if let Some(s) = weak.upgrade() {
                s.retry.set(None);
                s.dispatch(0);
            }
        }) {
            Ok(id) => self.retry.set(Some(id)),
            Err(err) => (self.out)(Availability::Unavailable(format!(
                "Audio retry timer: {err}"
            ))),
        }
    }
    fn dispatch(self: &Rc<Self>, flags: u32) {
        self.stop_retry();
        let result = self.session.borrow_mut().dispatch(Duration::ZERO);
        let connected = self.session.borrow().backend().is_some();
        // A hung-up descriptor must not remain registered and spin. Session
        // normally invalidates on BrokenPipe/reset; explicitly reset on HUP/ERR
        // if a backend remains attached, dropping the watched fd first.
        let terminal = flags & (libc::EPOLLHUP | libc::EPOLLERR) as u32 != 0;
        if terminal && connected {
            self.unwatch();
            let session = Session::new(None);
            self.output.replace(session.model(Kind::Sink));
            self.session.replace(session);
            (self.out)(Availability::Unavailable(
                "PipeWire connection closed".into(),
            ));
            self.schedule(Duration::from_secs(1));
            return;
        }
        if !connected {
            self.unwatch();
            (self.out)(Availability::Unavailable(
                result
                    .err()
                    .map_or_else(|| "PipeWire unavailable".into(), |e| e.to_string()),
            ));
            let retry = self
                .session
                .borrow()
                .retry_at()
                .unwrap_or_else(Instant::now);
            self.schedule(
                retry
                    .saturating_duration_since(Instant::now())
                    .max(Duration::from_millis(10)),
            );
            return;
        }
        if self.watch.get().is_none() {
            let weak = Rc::downgrade(self);
            let watch = {
                let session = self.session.borrow();
                let backend = session.backend().expect("connected");
                self.ev.watch(
                    backend.readiness_fd(),
                    libc::EPOLLIN as u32,
                    move |_, flags| {
                        if let Some(bridge) = weak.upgrade() {
                            bridge.dispatch(flags);
                        }
                    },
                )
            };
            match watch {
                Ok(id) => {
                    self.watch.set(Some(id));
                    self.generation.set(self.generation.get().wrapping_add(1));
                }
                Err(err) => {
                    let replacement = Session::new(None);
                    self.output.replace(replacement.model(Kind::Sink));
                    self.session.replace(replacement);
                    (self.out)(Availability::Unavailable(format!(
                        "PipeWire readiness watch: {err}"
                    )));
                    self.schedule(Duration::from_secs(1));
                    return;
                }
            }
        }
        if let Err(err) = result {
            (self.out)(Availability::Unavailable(format!("PipeWire: {err}")));
        } else {
            let value = self
                .output
                .borrow()
                .default_node()
                .as_ref()
                .map(|o| project(self.generation.get(), o))
                .unwrap_or_else(|| Availability::Unavailable("No default audio output".into()));
            (self.out)(value);
        }
    }
    fn checked_output(&self, generation: u64, id: u32, serial: &str) -> io::Result<AudioObject> {
        let node = self
            .output
            .borrow()
            .default_node()
            .ok_or(io::ErrorKind::NotFound)?;
        if !identity_matches(self.generation.get(), &node, generation, id, serial) {
            return Err(io::Error::other(
                "Default audio output changed or is not writable",
            ));
        }
        Ok(node)
    }
    pub(crate) fn set_volume(
        &self,
        generation: u64,
        id: u32,
        serial: &str,
        percent: u16,
    ) -> io::Result<()> {
        let node = self.checked_output(generation, id, serial)?;
        let previous = (node.volume() * 100.).round();
        // Do not amplify above normal level; allow reduction of an already
        // amplified output up to Framework's 150% representable limit.
        if percent > 100 && (percent > 150 || f64::from(percent) >= previous) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Volume request exceeds normal level",
            ));
        }
        let session = self.session.borrow();
        let backend = session.backend().ok_or(io::ErrorKind::NotConnected)?;
        backend.set_volume(node.id, f64::from(percent) / 100.)
    }
    pub(crate) fn set_muted(
        &self,
        generation: u64,
        id: u32,
        serial: &str,
        muted: bool,
    ) -> io::Result<()> {
        let node = self.checked_output(generation, id, serial)?;
        let session = self.session.borrow();
        let backend = session.backend().ok_or(io::ErrorKind::NotConnected)?;
        backend.set_muted(node.id, muted)
    }
}
impl Drop for AudioBridge {
    fn drop(&mut self) {
        self.unwatch();
        self.stop_retry();
    }
}
fn identity_matches(
    current: u64,
    node: &AudioObject,
    generation: u64,
    id: u32,
    serial: &str,
) -> bool {
    current == generation
        && node.id == id
        && !serial.is_empty()
        && node.property("object.serial") == serial
        && node.writable
        && !node.volumes.is_empty()
}
fn project(generation: u64, node: &AudioObject) -> Availability<Audio> {
    if node.volumes.is_empty() || !node.volumes.iter().all(|v| v.is_finite()) {
        return Availability::Unavailable("Audio output properties not yet available".into());
    }
    let serial = node.property("object.serial").to_owned();
    let name = node.description();
    Availability::Ready(Audio {
        generation,
        id: node.id,
        serial: serial.clone(),
        name: if name.is_empty() {
            node.name().to_owned()
        } else {
            name.to_owned()
        },
        percent: (node.volume() * 100.)
            .round()
            .clamp(0., f64::from(u16::MAX)) as u16,
        muted: node.muted,
        writable: node.writable && !serial.is_empty(),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sink() -> AudioObject {
        AudioObject::from_registry(
            17,
            "Node",
            [
                ("node.name".into(), "test-output".into()),
                ("object.serial".into(), "99".into()),
                ("media.class".into(), "Audio/Sink".into()),
            ]
            .into(),
        )
        .unwrap()
    }
    #[test]
    fn actual_framework_node_properties_not_fake_zero_and_identity_checked() {
        let mut node = sink();
        assert!(matches!(project(2, &node), Availability::Unavailable(_)));
        node.volumes = vec![0.125];
        node.writable = true;
        assert!(matches!(project(2,&node),Availability::Ready(a) if a.percent==50&&a.writable));
        assert!(identity_matches(2, &node, 2, 17, "99"));
        assert!(!identity_matches(2, &node, 1, 17, "99"));
        assert!(!identity_matches(2, &node, 2, 17, "98"));
        node.writable = false;
        assert!(!identity_matches(2, &node, 2, 17, "99"));
    }
}

// SPDX-License-Identifier: MIT
//! Fixed, verified Settings CLI page names. No shell interpolation or
//! ad-hoc privileged D-Bus dispatch. Do not guess modules when unavailable.
use std::{io, os::unix::fs::PermissionsExt, process::Command};

const EXEC: &str = "/usr/bin/cutefish-settings";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    About,
    DateTime,
    Sound,
    Wlan,
    Ethernet,
    Battery,
    Display,
    Keyboard,
    Bluetooth,
    Appearance,
    Power,
}
impl Page {
    pub const fn module(self) -> &'static str {
        match self {
            Self::About => "about",
            Self::DateTime => "datetime",
            Self::Sound => "sound",
            Self::Wlan => "wlan",
            Self::Ethernet => "ethernet",
            Self::Battery => "battery",
            Self::Display => "display",
            Self::Keyboard => "keyboard",
            Self::Bluetooth => "bluetooth",
            Self::Appearance => "appearance",
            Self::Power => "power",
        }
    }
}
pub fn installed() -> bool {
    std::fs::metadata(EXEC)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}
/// Starts the existing Settings application without waiting on the UI thread.
/// Returns spawn failure explicitly; process failure is reported on stderr.
/// Successful spawn isn't a guarantee the requested window has appeared.
pub fn launch(page: Page) -> io::Result<()> {
    launch_with(Some(page))
}
pub fn launch_general() -> io::Result<()> {
    launch_with(None)
}
fn launch_with(page: Option<Page>) -> io::Result<()> {
    let mut command = Command::new(EXEC);
    if let Some(page) = page {
        command.args(["-m", page.module()]);
    }
    let mut child = command.env_remove("WAYLAND_SOCKET").spawn()?;
    std::thread::spawn(move || match child.wait() {
        Ok(status) if status.success() => (),
        Ok(status) => eprintln!("Settings exited with {status}"),
        Err(err) => eprintln!(
            "Cannot wait for Settings {}: {err}",
            page.map_or("main", Page::module)
        ),
    });
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_registered_module_arguments() {
        assert_eq!(
            [
                Page::DateTime,
                Page::Sound,
                Page::Wlan,
                Page::Ethernet,
                Page::Battery,
                Page::Display,
                Page::Keyboard,
                Page::Bluetooth,
                Page::Appearance,
                Page::Power
            ]
            .map(Page::module),
            [
                "datetime",
                "sound",
                "wlan",
                "ethernet",
                "battery",
                "display",
                "keyboard",
                "bluetooth",
                "appearance",
                "power"
            ]
        );
    }
}

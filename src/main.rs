// SPDX-License-Identifier: MIT
#[cfg(all(feature = "gui", feature = "desktop"))]
pub use lawn_panel::symbols;
use lawn_panel::{APP_ID, Clock, ThemePreference};
use std::{env, io};

#[cfg(all(feature = "native-protocols", feature = "desktop"))]
mod application_menu;
#[cfg(feature = "gui")]
mod calendar;
#[cfg(all(feature = "gui", feature = "desktop"))]
mod control;
#[cfg(all(feature = "native-protocols", feature = "desktop"))]
mod keyboard_menu;
#[cfg(all(feature = "gui", feature = "tray"))]
mod notification_center;
#[cfg(feature = "gui")]
mod panel;
#[cfg(feature = "gui")]
mod pointer_popup;
#[cfg(all(feature = "gui", feature = "desktop"))]
mod session_menu;
#[cfg(all(feature = "gui", feature = "tray"))]
mod tray_menu;

fn main() {
    if let Err(err) = run() {
        eprintln!("lawn-panel: {err}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut mode = "panel";
    let mut theme = ThemePreference::FollowSystem;
    let mut args = env::args().skip(1);
    let mut mode_selected = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--version" => {
                println!("{APP_ID} {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "--help" => {
                println!(
                    "Lawn Panel\n  --panel              Native top-edge layer surface (default)\n  --preview            Ordinary GPUI preview window\n  --theme system|light|dark\n  --clock              Print local date and time, then exit\n  --version"
                );
                return Ok(());
            }
            "--panel" | "--preview" | "--clock" if !mode_selected => {
                mode = match arg.as_str() {
                    "--preview" => "preview",
                    "--clock" => "clock",
                    _ => "panel",
                };
                mode_selected = true;
            }
            "--theme" => {
                let raw = args
                    .next()
                    .ok_or_else(|| io::Error::other("--theme requires system, light, or dark"))?;
                theme = ThemePreference::parse(&raw)
                    .ok_or_else(|| io::Error::other("Unknown theme; use system, light, or dark"))?;
            }
            _ => {
                return Err(io::Error::other(format!(
                    "Unknown or conflicting argument: {arg}; see --help"
                ))
                .into());
            }
        }
    }
    if mode == "clock" {
        println!("{}", Clock::local_now().label(true));
        return Ok(());
    }
    #[cfg(feature = "gui")]
    {
        if env::var_os("WAYLAND_DISPLAY").is_none() && env::var_os("WAYLAND_SOCKET").is_none() {
            return Err(io::Error::other(
                "No Wayland session; run --clock for a headless clock sample",
            )
            .into());
        }
        panel::run(mode == "panel", theme)?;
    }
    #[cfg(not(feature = "gui"))]
    {
        let _ = theme;
        Err(io::Error::other("Built without GUI support; use --clock or rebuild with GUI").into())
    }
    #[cfg(feature = "gui")]
    Ok(())
}

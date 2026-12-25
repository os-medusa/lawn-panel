// SPDX-License-Identifier: MIT
use std::process::Command;

fn cli(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_lawn-panel"))
        .env("TZ", "Asia/Yekaterinburg")
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn actual_clock_entry_point_and_version() {
    let version = cli(&["--version"]);
    assert!(version.status.success());
    assert!(
        String::from_utf8(version.stdout)
            .unwrap()
            .contains("ru.medusium.lawn.Panel")
    );
    let timezone = jiff::tz::TimeZone::get("Asia/Yekaterinburg").unwrap();
    let before = jiff::ZonedDateTime::now().with_time_zone(timezone.clone());
    let clock = cli(&["--clock"]);
    assert!(clock.status.success());
    let output = String::from_utf8(clock.stdout).unwrap();
    let parts: Vec<_> = output.split_whitespace().collect();
    assert_eq!(parts.len(), 2);
    let date: jiff::civil::Date = parts[0].parse().unwrap();
    let time: jiff::civil::Time = format!("{}:00", parts[1]).parse().unwrap();
    let after = jiff::ZonedDateTime::now().with_time_zone(timezone);
    assert!(date == before.date() || date == after.date());
    assert!(time.hour() < 24 && time.minute() < 60);
}

#[test]
fn invalid_theme_and_conflicting_modes_fail() {
    assert!(!cli(&["--theme", "sepia"]).status.success());
    assert!(!cli(&["--clock", "--preview"]).status.success());
}

#[cfg(not(feature = "gui"))]
#[test]
fn headless_panel_does_not_fake_gui() {
    let result = cli(&["--panel"]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("without GUI"));
}

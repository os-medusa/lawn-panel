//! Opt-in offscreen validation of the production GPUI panel strip. The
//! fixture has fixed inputs and does not query any live D-Bus, clock, user
//! display, hardware, or compositor; it is not another panel implementation.
use gpui::{
    AnyElement, App, AppContext, AssetSource, Context, Entity, HeadlessAppContext, IntoElement,
    ParentElement, Render, Styled, Window, div, px, rgb, size,
};
use lawn_panel::{
    HEIGHT, Palette,
    bar::{self, Appearance, Fill},
    panel_strip::{self, EntryKind, StripStyle},
    symbols::{self, Network, Symbol, Volume},
};
use lawn_toolkit::ui::theme::Theme;
use std::{error::Error, fs, io, path::PathBuf, sync::Arc};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

struct CaptureSpec {
    logical_width: u32,
    logical_height: u32,
    scale: f32,
    output: PathBuf,
}
impl CaptureSpec {
    fn pixel_size(&self) -> io::Result<(u32, u32)> {
        if self.logical_width == 0
            || self.logical_height == 0
            || ![1.0, 1.5, 1.75, 2.0].contains(&self.scale)
            || self.logical_width > 4096
            || self.logical_height > 2160
            || self.output.extension().and_then(|ext| ext.to_str()) != Some("png")
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "capture needs bounded positive dimensions, PNG path and scale 1/1.5/1.75/2",
            ));
        }
        Ok((
            (self.logical_width as f32 * self.scale).round() as u32,
            (self.logical_height as f32 * self.scale).round() as u32,
        ))
    }
}

fn capture<V: Render + 'static>(
    spec: &CaptureSpec,
    assets: Arc<dyn AssetSource>,
    init: impl FnOnce(&mut App),
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> Result<image::RgbaImage> {
    let expected = spec.pixel_size()?;
    let mut app = HeadlessAppContext::with_platform(
        gpui_platform::current_text_system(),
        assets,
        gpui_platform::current_headless_renderer,
    );
    app.update(init);
    let window = app.open_window(
        size(
            px(spec.logical_width as f32),
            px(spec.logical_height as f32),
        ),
        build,
    )?;
    // GPUI's TestWindow starts at 2x, not 1x. Set every requested scale.
    app.simulate_window_scale_factor_change(window.into(), spec.scale);
    app.run_until_parked();
    app.update_window(window.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
    })?;
    let rgba = app.capture_screenshot(window.into())?;
    // Keep the real pixels even when a subsequent geometry/color proof fails.
    rgba.save(&spec.output)?;
    if rgba.dimensions() != expected || !rgba.pixels().any(|p| p.0[3] != 0) {
        return Err(io::Error::other(format!(
            "headless renderer produced unexpected/empty image {:?}, expected {:?}",
            rgba.dimensions(),
            expected
        ))
        .into());
    }
    Ok(rgba)
}

#[derive(Clone, Copy)]
struct Scenario {
    name: &'static str,
    appearance: Appearance,
    checked: bool,
}

fn scenarios() -> [Scenario; 10] {
    [
        Scenario {
            name: "opaque-light",
            appearance: Appearance::fallback(Palette::Light),
            checked: false,
        },
        Scenario {
            name: "opaque-dark",
            appearance: Appearance::fallback(Palette::Dark),
            checked: false,
        },
        Scenario {
            name: "checked-light",
            appearance: Appearance::fallback(Palette::Light),
            checked: true,
        },
        Scenario {
            name: "checked-dark",
            appearance: Appearance::fallback(Palette::Dark),
            checked: true,
        },
        Scenario {
            name: "maximized",
            appearance: Appearance::from_compositor(0, None, false, true, true),
            checked: false,
        },
        Scenario {
            name: "flat-light",
            appearance: Appearance::from_compositor(0xfff6f6f6, None, false, false, true),
            checked: false,
        },
        Scenario {
            name: "flat-dark",
            appearance: Appearance::from_compositor(0xff1e1e1e, None, true, false, true),
            checked: false,
        },
        Scenario {
            name: "gradient-light",
            appearance: Appearance::from_compositor(
                0xfff6f6f6,
                Some(0xfff6f6f6),
                false,
                false,
                true,
            ),
            checked: false,
        },
        Scenario {
            name: "gradient-dark",
            appearance: Appearance::from_compositor(
                0xff1e1e1e,
                Some(0xff1e1e1e),
                true,
                false,
                true,
            ),
            checked: false,
        },
        Scenario {
            name: "gradient-light-20",
            appearance: Appearance::from_compositor(
                0x33f6f6f6,
                Some(0x33f6f6f6),
                false,
                false,
                true,
            ),
            checked: false,
        },
    ]
}

struct FixtureStrip {
    style: StripStyle,
    checked: bool,
    clock: String,
    backdrop: u32,
}
impl Render for FixtureStrip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let style = &self.style;
        let leading = vec![
            panel_strip::avatar(style, 0x516b96, None, false).into_any_element(),
            panel_strip::menu(style, "Files", true, false).into_any_element(),
            panel_strip::menu(style, "File", false, false).into_any_element(),
            panel_strip::menu(style, "Edit", false, false).into_any_element(),
            panel_strip::menu(style, "View", false, false).into_any_element(),
        ];
        let symbol =
            |kind| symbols::symbol(kind, style.appearance.light_contents, style.scale_factor);
        let status = |child: AnyElement, checked, glyph_width| {
            panel_strip::entry_with_glyph(style, EntryKind::Status, checked, glyph_width, child)
                .into_any_element()
        };
        let battery = div()
            .flex()
            .items_center()
            .gap(px(bar::CONTENT_GAP))
            .child(symbol(Symbol::Battery {
                percent: 63,
                on_battery: true,
                power_saver: false,
            }))
            .child("63%")
            .into_any_element();
        let trailing = vec![
            status(
                symbol(Symbol::Volume(Volume::from_level(50, false))),
                false,
                Some(bar::ICON_SIZE),
            ),
            status(
                symbol(Symbol::Bluetooth { enabled: true }),
                false,
                Some(bar::ICON_SIZE),
            ),
            status(
                symbol(Symbol::Network(Network::Signal(66))),
                false,
                Some(bar::ICON_SIZE),
            ),
            status(battery, false, None),
            panel_strip::keyboard(&style, "US", false).into_any_element(),
            status(
                symbol(Symbol::ControlCenter),
                self.checked,
                Some(bar::ICON_SIZE),
            ),
            panel_strip::clock(style, &self.clock, false).into_any_element(),
        ];
        // GPUI Fast's native headless renderer clears an *opaque black* target
        // (WgpuHeadlessRenderer::render). Explicit backdrops let us measure real
        // compositing on both black and white; raw PNG alpha alone is no proof.
        div()
            .size_full()
            .bg(rgb(self.backdrop))
            .child(panel_strip::strip(style, leading, trailing))
    }
}

/// The middle of the known fixture is empty layout, so it samples the
/// actual background. For a subtle icon mismatch a whole-frame mean is not
/// enough: also prove actual content exists on both sides of the strip.
fn verify_image(
    image: &image::RgbaImage,
    white: Option<&image::RgbaImage>,
    scenario: Scenario,
    scale: f32,
) -> Result<()> {
    let (w, h) = image.dimensions();
    let center = w / 2;
    let pixel = |x, y| image.get_pixel(x, y).0;
    let close = |a: u8, b: u8, tolerance: u8| a.abs_diff(b) <= tolerance;
    match scenario.appearance.fill {
        Fill::Flat(rgba) => {
            let expected = rgba.to_be_bytes();
            for y in [0, h / 2, h - 1] {
                let observed = pixel(center, y);
                if (0..4).any(|i| !close(expected[i], observed[i], 2)) {
                    return Err(io::Error::other(format!(
                        "{} scale {scale}: flat pixel at y={y} {observed:?}, expected {expected:?}",
                        scenario.name
                    ))
                    .into());
                }
            }
        }
        Fill::Gradient(rgba) => {
            let white =
                white.ok_or_else(|| io::Error::other("gradient requires white evidence"))?;
            let fill = rgba.to_be_bytes();
            let top = fill[3];
            if white.dimensions() != image.dimensions() {
                return Err(io::Error::other("black/white evidence dimensions differ").into());
            }
            // GPU render over B=0 and B=255: C_black=F*A,
            // C_white=F*A+255*(1-A). This is an observed alpha measurement,
            // not a manufactured alpha PNG or a claim of raw RGBA readback.
            for y in 0..h {
                let a = (f32::from(top) * (1. - y as f32 / (h - 1) as f32)).round() as u8;
                let black = pixel(center, y);
                let white = white.get_pixel(center, y).0;
                for i in 0..3 {
                    let observed_alpha =
                        (255_i16 - i16::from(white[i]) + i16::from(black[i])).clamp(0, 255) as u8;
                    let expected_black = (f32::from(fill[i]) * f32::from(a) / 255.).round() as u8;
                    let expected_white = expected_black.saturating_add(255 - a);
                    if !close(observed_alpha, a, 4)
                        || !close(black[i], expected_black, 4)
                        || !close(white[i], expected_white, 4)
                    {
                        return Err(io::Error::other(format!(
                            "{} scale {scale}: row {y}, channel {i}, black={black:?} white={white:?}; measured alpha {observed_alpha} expected {a}, expected channel {expected_black}/{expected_white}",
                            scenario.name
                        )).into());
                    }
                }
            }
        }
    }
    let changed = |start: u32, end: u32| {
        (0..h)
            .flat_map(|y| (start..end).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                pixel(x, y)
                    .iter()
                    .zip(pixel(center, y))
                    .any(|(&a, b)| a.abs_diff(b) > 4)
            })
            .count()
    };
    if changed(0, w / 3) < 20 || changed(w * 2 / 3, w) < 20 {
        return Err(io::Error::other(format!(
            "{} scale {scale}: empty leading/trailing strip",
            scenario.name
        ))
        .into());
    }
    Ok(())
}

/// Source checked status plate: logical 34x24, device-width parity aligned
/// against the 16-pixel glyph. Compare actual unchecked/checked renders, not
/// the production layout function's dimensions with itself.
fn verify_checked_plate(
    unchecked: &image::RgbaImage,
    checked: &image::RgbaImage,
    scenario: Scenario,
    scale: f32,
) -> Result<()> {
    if unchecked.dimensions() != checked.dimensions() {
        return Err(io::Error::other("checked evidence dimensions differ").into());
    }
    let (w, h) = checked.dimensions();
    let mut bounds = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            let before = unchecked.get_pixel(x, y).0;
            let after = checked.get_pixel(x, y).0;
            if (0..3).any(|i| before[i].abs_diff(after[i]) > 4) {
                bounds.0 = bounds.0.min(x);
                bounds.1 = bounds.1.min(y);
                bounds.2 = bounds.2.max(x + 1);
                bounds.3 = bounds.3.max(y + 1);
            }
        }
    }
    let mut width = (34. * scale).round() as u32;
    let glyph = (16. * scale).round() as u32;
    if (width - glyph) % 2 != 0 {
        width -= 1;
    }
    let height = (24. * scale).round() as u32;
    let measured = (
        bounds.2.saturating_sub(bounds.0),
        bounds.3.saturating_sub(bounds.1),
    );
    if measured.0.abs_diff(width) > 2
        || measured.1.abs_diff(height) > 2
        || bounds.1.abs_diff((4. * scale).round() as u32) > 1
        || bounds.0 < w / 2
    {
        return Err(io::Error::other(format!(
            "{} scale {scale}: checked plate bounds {bounds:?}, expected {width}x{height} (AA tolerance 2px)",
            scenario.name
        )).into());
    }
    let x = (bounds.0 + bounds.2) / 2;
    let y = (5. * scale).round() as u32;
    let before = unchecked.get_pixel(x, y).0;
    let after = checked.get_pixel(x, y).0;
    let expected = if scenario.appearance.light_contents {
        (f32::from(before[0]) * 204. / 255. + 51.).round() as u8
    } else {
        (f32::from(before[0]) * 229. / 255.).round() as u8
    };
    if (0..3).any(|i| after[i].abs_diff(expected) > 3) {
        return Err(io::Error::other(format!(
            "{} scale {scale}: checked plate color {after:?}, expected RGB {expected} from {before:?}",
            scenario.name
        )).into());
    }
    println!(
        "{} @{scale}x checked plate actual {}x{} pixels at {},{}",
        scenario.name, measured.0, measured.1, bounds.0, bounds.1
    );
    Ok(())
}

/// Run only from the opt-in CLI, with an otherwise empty evidence directory.
/// Actual source-derived geometry, assets, status glyphs and clock formatting
/// are reused from the production model. The artificial service values and
/// theme overrides exist only here.
pub(crate) fn run(output: PathBuf) -> Result<()> {
    fs::create_dir_all(&output)?;
    if fs::read_dir(&output)?.next().is_some() {
        return Err(io::Error::other("visual evidence directory must be empty").into());
    }
    let prefs = bar::Preferences {
        time_locale: "en_US".into(),
        ..Default::default()
    };
    let fixed_time: jiff::ZonedDateTime = "2026-12-25T09:41:00+00:00[UTC]".parse()?;
    let clock = prefs.format_clock(&fixed_time, &prefs.clock_pattern());
    if clock.is_empty() {
        return Err(io::Error::other("fixed source locale produced empty clock").into());
    }
    let mut report = String::from(
        "fixture\tlogical_width\tlogical_height\tscale\tpixel_width\tpixel_height\tblack_capture\twhite_capture\n",
    );
    for scenario in scenarios() {
        for scale in [1., 1.5, 2.] {
            let theme = if scenario.appearance.light_contents {
                Theme::dark()
            } else {
                Theme::light()
            };
            let mut theme = theme;
            theme.font_family = "Noto Sans".to_owned();
            let filename = format!("{}-1440x32@{}x.png", scenario.name, scale);
            let render = |backdrop, filename: &str| {
                let theme = theme.clone();
                let fixture = FixtureStrip {
                    style: StripStyle {
                        appearance: scenario.appearance,
                        font_family: Some(theme.font_family.clone()),
                        small_radius: theme.small_radius as f32,
                        scale_factor: scale,
                    },
                    checked: scenario.checked,
                    clock: clock.clone(),
                    backdrop,
                };
                let spec = CaptureSpec {
                    logical_width: 1440,
                    logical_height: HEIGHT,
                    scale,
                    output: output.join(filename),
                };
                capture(
                    &spec,
                    Arc::new(()),
                    move |app| {
                        lawn_toolkit::ui::init(app);
                        Theme::set_current(theme, app);
                    },
                    move |_, app| app.new(|_| fixture),
                )
            };
            let image = render(0x000000, &filename)?;
            let white_filename = format!("{}-1440x32@{}x-white.png", scenario.name, scale);
            let white = match scenario.appearance.fill {
                Fill::Gradient(_) => Some(render(0xffffff, &white_filename)?),
                _ => None,
            };
            verify_image(&image, white.as_ref(), scenario, scale)?;
            if scenario.checked {
                let before_name = scenario.name.replace("checked-", "opaque-");
                let before =
                    image::open(output.join(format!("{before_name}-1440x32@{}x.png", scale)))?
                        .to_rgba8();
                verify_checked_plate(&before, &image, scenario, scale)?;
            }
            report.push_str(&format!(
                "{}\t1440\t{}\t{}\t{}\t{}\t{}\t{}\n",
                scenario.name,
                HEIGHT,
                scale,
                image.width(),
                image.height(),
                filename,
                if white.is_some() {
                    white_filename.as_str()
                } else {
                    "-"
                }
            ));
        }
    }
    fs::write(output.join("captures.tsv"), report)?;
    fs::write(
        output.join("fixture.txt"),
        format!(
            "Locale en_US, fixed timestamp {fixed_time}, clock {clock}, Noto Sans, source Cutefish b9331fe geometry, synthetic service state only. GPUI headless readback is opaque; gradient alpha inferred from actual black/white composites.\n"
        ),
    )?;
    println!(
        "PASS: 30 GPUI panel scenarios, 39 actual offscreen renders including 9 white-backdrop alpha measurements"
    );
    Ok(())
}

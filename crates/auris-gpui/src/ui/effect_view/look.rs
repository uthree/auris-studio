//! TEMPORARY AND NEVER COMMITTED: opens real windows off the screen and photographs them.

use std::time::Duration;

use auris_i18n::Language;
use auris_session::testkit::{UserDirectories, set_thread_directories, watched_effect};
use auris_session::{plugin_catalogue, prelude::*};
use gpui::{
    Application, Bounds, Context, Entity, Render, Window, WindowBounds, WindowKind, div, point,
    prelude::*, px, size,
};

use super::EffectPicture;
use crate::app::AurisApp;
use crate::ui::plugin_window::{PluginSubject, PluginWindow};

#[repr(C)]
#[derive(Default)]
struct BitmapInfo {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bits: u16,
    compression: u32,
    image: u32,
    x: i32,
    y: i32,
    used: u32,
    important: u32,
    colors: [u32; 4],
}

#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> isize;
    fn SetWindowPos(w: isize, after: isize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    fn PrintWindow(window: isize, dc: isize, flags: u32) -> i32;
    fn GetClientRect(window: isize, rect: *mut [i32; 4]) -> i32;
    fn GetDC(window: isize) -> isize;
    fn ReleaseDC(window: isize, dc: isize) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(dc: isize) -> isize;
    fn CreateCompatibleBitmap(dc: isize, width: i32, height: i32) -> isize;
    fn SelectObject(dc: isize, object: isize) -> isize;
    fn GetDIBits(
        dc: isize,
        bitmap: isize,
        start: u32,
        lines: u32,
        bits: *mut u8,
        info: *mut BitmapInfo,
        usage: u32,
    ) -> i32;
    fn DeleteObject(object: isize) -> i32;
    fn DeleteDC(dc: isize) -> i32;
}

fn photograph(window: isize, to: &std::path::Path) {
    let mut rect = [0; 4];
    unsafe {
        GetClientRect(window, &mut rect);
        let (width, height) = (rect[2], rect[3]);
        assert!(width > 0 && height > 0);
        let screen = GetDC(0);
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let old = SelectObject(dc, bitmap);
        // Only the client area, and what the compositor has of it.
        assert_ne!(PrintWindow(window, dc, 3), 0);
        SelectObject(dc, old);
        let mut info = BitmapInfo {
            size: 40,
            width,
            height: -height,
            planes: 1,
            bits: 32,
            ..Default::default()
        };
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        GetDIBits(
            dc,
            bitmap,
            0,
            height as u32,
            pixels.as_mut_ptr(),
            &mut info,
            0,
        );
        DeleteObject(bitmap);
        DeleteDC(dc);
        ReleaseDC(0, screen);
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
            pixel[3] = 255;
        }
        image::RgbaImage::from_raw(width as u32, height as u32, pixels)
            .unwrap()
            .save(to)
            .unwrap();
    }
}

struct Look(Entity<AurisApp>);

impl Render for Look {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.0.read(cx).theme.clone();
        let inside = self
            .0
            .update(cx, |app, cx| app.render_plugin_window(window, cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.text)
            .font(theme.font.clone())
            .text_sm()
            .children(inside)
    }
}

/// A plucked line with hits between, moving from side to side.
fn music(seconds: f32) -> AudioBuffer {
    const RATE: f32 = 48_000.0;
    let mut noise = 1u32;
    let (mut left, mut right) = (Vec::new(), Vec::new());
    for frame in 0..(seconds * RATE) as usize {
        let now = frame as f32 / RATE;
        let step = (now * 2.5) as usize;
        let since = now * 2.5 - step as f32;
        let pitch = [110.0, 164.8, 220.0, 277.2, 329.6][step % 5];
        let turn = now * pitch * std::f32::consts::TAU;
        let level = [0.8, 0.35, 0.6, 0.2, 0.7][step % 5] * (-since / 0.35).exp();
        let tone = level * (turn.sin() + 0.4 * (2.0 * turn).sin() + 0.2 * (3.0 * turn).sin()) / 1.6;
        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let hiss = (noise >> 8) as f32 / (1 << 23) as f32 - 1.0;
        let hit = 0.4 * hiss * (-since / 0.04).exp() + 0.0006 * hiss;
        let side = 0.5 + 0.35 * (now * 1.7).sin();
        left.push(1.2 * side * tone + hit);
        right.push(1.2 * (1.0 - side) * tone + 0.8 * hit);
    }
    AudioBuffer::from_planar(vec![left, right], RATE as f64).unwrap()
}

fn turned(id: &str) -> &'static [(&'static str, f32)] {
    match id {
        "auris.fx.compressor" => &[
            ("threshold_db", -24.0),
            ("ratio", 4.0),
            ("knee_db", 8.0),
            ("makeup_db", 4.0),
        ],
        "auris.fx.limiter" => &[("input_db", 6.0), ("ceiling_db", -3.0)],
        "auris.fx.gate" => &[
            ("threshold_db", -24.0),
            ("range_db", -40.0),
            ("hold_ms", 60.0),
            ("release_ms", 120.0),
        ],
        "auris.fx.transient" => &[("attack_db", 9.0), ("sustain_db", -8.0)],
        "auris.fx.delay" => &[("time_ms", 320.0), ("feedback", 0.55), ("ping_pong", 1.0)],
        "auris.fx.granular" => &[("mode", 1.0), ("spray", 400.0), ("density", 12.0)],
        "auris.fx.pitch_shift" => &[("semitones", 5.0)],
        "auris.fx.ring_mod" => &[("frequency", 180.0), ("mix", 0.7)],
        "auris.fx.distortion" => &[("drive_db", 14.0)],
        "auris.fx.guitar_amp" => &[("drive_db", 18.0), ("bass_db", 4.0), ("mid_db", -3.0)],
        "auris.fx.filter" => &[("cutoff", 900.0), ("resonance", 4.0)],
        "auris.fx.gain" => &[("pan", 0.3), ("width", 1.4)],
        _ => &[],
    }
}

#[test]
#[ignore]
fn look() {
    let var = |name: &str| std::env::var(name).ok();
    let out = std::path::PathBuf::from(var("LOOK_OUT").unwrap());
    let only = var("LOOK_ONLY");
    let state = var("LOOK_STATE").unwrap_or_else(|| "live".into());
    let suffix = var("LOOK_SUFFIX").unwrap_or_default();
    let (width, height) = var("LOOK_SIZE")
        .map(|text| {
            let (width, height) = text.split_once('x').unwrap();
            (
                width.parse::<f32>().unwrap(),
                height.parse::<f32>().unwrap(),
            )
        })
        .unwrap_or((1080.0, 760.0));
    let own = tempfile::tempdir().unwrap().keep();
    let directories = UserDirectories {
        config: own.join("config"),
        recovery: own.join("recovery"),
    };
    std::fs::create_dir_all(&directories.config).unwrap();
    std::fs::create_dir_all(&directories.recovery).unwrap();
    unsafe {
        std::env::set_var(auris_session::CONFIG_DIR_VAR, &directories.config);
        std::env::set_var(auris_session::RECOVERY_DIR_VAR, &directories.recovery);
    }
    set_thread_directories(Some(directories));
    let mut settings = auris_session::Settings::load();
    settings.language = Some(match var("LOOK_LANG").as_deref() {
        Some("ja") => Language::Japanese,
        _ => Language::English,
    });
    settings.save().unwrap();
    let mut appearance = crate::appearance::Appearance::load();
    if let Some(scheme) = var("LOOK_SCHEME") {
        appearance.scheme = scheme;
    }
    appearance.glass_effect = false;
    appearance.save().unwrap();

    let application = Application::new().with_assets(atelier::Assets::with_fallback(
        crate::ui::provider_logo::ProviderAssets,
    ));
    application.run(move |cx| {
        gpui_component::init(cx);
        appearance.theme().install(cx);
        let app = cx.new(AurisApp::new);
        let title = format!("auris-look-{}", std::process::id());
        let bounds = Bounds::new(point(px(40.0), px(40.0)), size(px(width), px(height)));
        let window = cx
            .open_window(
                gpui::WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    focus: false,
                    show: false,
                    kind: WindowKind::PopUp,
                    ..crate::titlebar::options(title.clone())
                },
                |_, cx| cx.new(|_| Look(app.clone())),
            )
            .unwrap();
        let wide: Vec<u16> = title.encode_utf16().chain([0]).collect();
        let native = unsafe { FindWindowW(std::ptr::null(), wide.as_ptr()) };
        assert_ne!(native, 0);
        // Far off to the left, shown without taking the keyboard, and behind everything.
        unsafe { SetWindowPos(native, 1, -20_000, 40, 0, 0, 0x0001 | 0x0010 | 0x0040) };
        cx.spawn(async move |cx| {
            let audio = music(5.0);
            let catalogue = plugin_catalogue();
            for (effect, picture) in EffectPicture::ALL {
                if only
                    .as_ref()
                    .is_some_and(|only| !only.split(',').any(|id| effect.ends_with(id)))
                {
                    continue;
                }
                let _ = catalogue.descriptor(effect).unwrap();
                let slot = app
                    .update(cx, |app, _| {
                        let slot = app.session.add_effect(None, effect).unwrap();
                        let descriptors = app.session.effect_descriptors(slot);
                        for (key, value) in turned(effect) {
                            let param = descriptors.iter().find(|p| p.key == *key).unwrap().id;
                            let subject = PluginSubject::Insert { track: None, slot };
                            app.session.set_param(subject.param_target(param), *value);
                        }
                        app.plugin_window = Some(PluginWindow {
                            subject: PluginSubject::Insert { track: None, slot },
                        });
                        if state == "bypassed" {
                            app.session.set_effect_enabled(None, slot, false);
                        }
                        slot
                    })
                    .unwrap();
                let frame = watched_effect(effect, turned(effect), &audio, 120.0).unwrap();
                assert_eq!(frame.kind, picture.kind());
                let mut writer = app
                    .update(cx, |app, _| app.session.stand_in_for_effect(slot))
                    .unwrap();
                for _ in 0..14 {
                    if state == "live" {
                        writer.publish(&frame);
                    }
                    app.update(cx, |_, cx| cx.notify()).unwrap();
                    window.update(cx, |_, _, cx| cx.notify()).unwrap();
                    cx.background_executor()
                        .timer(Duration::from_millis(40))
                        .await;
                }
                let name = effect.trim_start_matches("auris.fx.");
                photograph(native, &out.join(format!("{name}{suffix}.png")));
            }
            cx.update(|cx| cx.quit()).unwrap();
        })
        .detach();
    });
}

//! Worker-side dynamics. No stream is opened until a profile enables audio.
mod audio;
use asciify_core::interaction::{AudioMode, CursorMode, InteractionSettings};
use asciify_render::AsciiRenderer;
use audio::Loopback;
use eframe::egui;
use std::time::{Duration, Instant};
use windows::Win32::{Foundation::POINT, UI::WindowsAndMessaging::GetCursorPos};

pub fn show(ui: &mut egui::Ui, config: &mut InteractionSettings) {
    ui.scope(|ui| {
        ui.spacing_mut().slider_width = (ui.available_width() - 70.).max(60.);
        ui.label("Реакция на курсор");
        let cursors=[(CursorMode::Off,"Отключена"),(CursorMode::Push,"Отталкивание"),(CursorMode::Lens,"Лупа"),(CursorMode::Ripple,"Волны"),(CursorMode::Light,"Подсветка"),(CursorMode::Scatter,"Рассыпание")];
        egui::ComboBox::from_id_salt("cursor-mode").width(ui.available_width())
          .selected_text(cursors[config.cursor as usize].1).show_ui(ui,|ui|{
            for (mode,label) in cursors{ui.selectable_value(&mut config.cursor,mode,label);}
        });
        if config.cursor!=CursorMode::Off {
            ui.label("Радиус");
            ui.add(egui::Slider::new(&mut config.radius,40..=600).suffix(" px"));
            ui.label("Интенсивность");
            ui.add(egui::Slider::new(&mut config.strength,1..=100).suffix(" %"));
        }
        ui.add_space(6.);
        ui.label("Реакция на звук Windows");
        let modes=[(AudioMode::Off,"Отключена"),(AudioMode::Pulse,"Пульсация"),(AudioMode::Spectrum,"Цвет по частоте"),(AudioMode::Bass,"Масштаб от баса"),(AudioMode::Equalizer,"Эквалайзер"),(AudioMode::Wave,"Волны")];
        egui::ComboBox::from_id_salt("audio-mode").width(ui.available_width())
          .selected_text(modes[config.audio as usize].1).show_ui(ui,|ui|{
            for (mode,label) in modes{ui.selectable_value(&mut config.audio,mode,label);}
        });
        if config.audio!=AudioMode::Off {
            ui.label("Чувствительность");
            ui.add(egui::Slider::new(&mut config.sensitivity,10..=400).suffix(" %"));
            ui.small("Анализ звука с устройства вывода по умолчанию. Микрофон не используется. Звук не сохраняется.");
        }
        ui.small("Эффекты видны на рабочем столе после применения.");
    });
}

#[derive(Default)]
pub struct Runtime {
    tick_at: Option<Instant>,
    phase: f32,
    cursor: Option<(i32, i32)>,
    motion: Option<Instant>,
    envelope: f32,
    audio: Option<Loopback>,
    retry: Option<Instant>,
    levels: [f32; 9],
}

impl Runtime {
    fn sample_audio(&mut self, now: Instant) -> [f32; 9] {
        if self.retry.is_some_and(|t| t > now) {
            return [0.; 9];
        }
        let result = (|| -> anyhow::Result<_> {
            if self.audio.is_none() {
                self.audio = Some(Loopback::open()?);
                println!("[worker] audio loopback started");
            }
            self.audio.as_mut().unwrap().levels()
        })();
        match result {
            Ok(levels) => {
                self.retry = None;
                levels
            }
            Err(error) => {
                if self.retry.is_none() {
                    eprintln!("[worker] WARN: audio loopback failed: {error:#}; retrying");
                }
                self.audio = None;
                self.retry = Some(now + Duration::from_secs(5));
                [0.; 9]
            }
        }
    }

    pub fn tick(&mut self, config: &InteractionSettings, renderer: &mut AsciiRenderer) -> bool {
        if !config.enabled() {
            return false;
        }
        let now = Instant::now();
        let dt = self
            .tick_at
            .map_or(0.034, |prev| (now - prev).as_secs_f32());
        if dt < 0.032 {
            return false;
        }
        let first = self.tick_at.is_none();
        self.tick_at = Some(now);
        self.phase = (self.phase + dt) % std::f32::consts::TAU;
        let mut changed = first;
        let mut point = POINT::default();
        if config.cursor != CursorMode::Off && unsafe { GetCursorPos(&mut point) }.is_ok() {
            let pos = (point.x, point.y);
            if self.cursor != Some(pos) {
                self.cursor = Some(pos);
                self.motion = Some(now);
                changed = true;
            }
        }
        let target = if self
            .motion
            .is_some_and(|t| now - t < Duration::from_millis(450))
            || matches!(config.cursor, CursorMode::Lens | CursorMode::Light)
                && self.cursor.is_some()
        {
            1.
        } else {
            0.
        };
        let old = self.envelope;
        self.envelope = smooth(old, target, dt);
        changed |=
            old != self.envelope || (self.envelope > 0. && config.cursor == CursorMode::Ripple);
        let (x, y) = self.cursor.unwrap_or_default();
        if config.audio != AudioMode::Off {
            let raw = self.sample_audio(now);
            for (i, (dst, sample)) in self.levels.iter_mut().zip(raw).enumerate() {
                let gain = if i == 8 { 4.0 } else { 10.0 };
                let target =
                    (sample * gain * config.sensitivity.clamp(10, 400) as f32 / 100.).min(1.);
                let old = *dst;
                *dst = smooth(old, target, dt);
                changed |= old != *dst;
            }
        }
        let b = self.levels;
        changed |= config.audio == AudioMode::Wave && b[8] > 0.;
        if changed {
            renderer.set_dynamics(&[
                [
                    x as f32,
                    y as f32,
                    config.radius.clamp(40, 600) as f32,
                    self.envelope * config.strength.min(100) as f32 / 100.,
                ],
                [
                    config.cursor as u8 as f32,
                    config.audio as u8 as f32,
                    self.phase,
                    b[8],
                ],
                [
                    b[0].max(b[1]),
                    b[2].max(b[3]).max(b[4]),
                    b[5].max(b[6]).max(b[7]),
                    0.,
                ],
                [b[0], b[1], b[2], b[3]],
                [b[4], b[5], b[6], b[7]],
            ]);
        }
        changed
    }
}

fn smooth(old: f32, target: f32, dt: f32) -> f32 {
    let rate = if target > old { 24. } else { 7. };
    let value = target + (old - target) * (-dt * rate).exp();
    if (value - target).abs() < 0.002 {
        target
    } else {
        value
    }
}

#[test]
fn dynamics_return_to_idle() {
    let mut value = smooth(0., 1., 0.034);
    assert!(value > 0. && value < 1.);
    for _ in 0..40 {
        value = smooth(value, 0., 0.034);
    }
    assert_eq!(value, 0.);
}

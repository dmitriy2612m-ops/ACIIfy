use anyhow::{Context, Result};
use eframe::egui;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::logging;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayVisual {
    Running,
    Paused,
    Error,
    Idle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Open,
    TogglePause,
    Exit,
}

const OPEN_ID: &str = "asciify.open";
const PAUSE_ID: &str = "asciify.pause";
const EXIT_ID: &str = "asciify.exit";

/// Owns the Windows notification-area icon and its three primary commands.
/// Events are delivered through tray-icon/muda's channels and polled by egui.
pub struct Tray {
    _tray: TrayIcon,
    pause_item: MenuItem,
    cached_tooltip: String,
    cached_pause_label: String,
    cached_visual: Option<TrayVisual>,
}

impl Tray {
    pub fn new() -> Result<Self> {
        let menu = Menu::new();
        let open_item = MenuItem::with_id(OPEN_ID, "Открыть ASCIIfy", true, None);
        let pause_item = MenuItem::with_id(PAUSE_ID, "Пауза", true, None);
        let exit_item = MenuItem::with_id(EXIT_ID, "Выход", true, None);
        let separator_a = PredefinedMenuItem::separator();
        let separator_b = PredefinedMenuItem::separator();
        menu.append_items(&[
            &open_item,
            &separator_a,
            &pause_item,
            &separator_b,
            &exit_item,
        ])
        .context("не удалось собрать меню трея")?;
        let tray = TrayIconBuilder::new()
            .with_tooltip("ASCIIfy")
            .with_icon(icon(TrayVisual::Idle)?)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_menu_on_right_click(true)
            .build()
            .context("не удалось создать значок трея")?;
        logging::log("GUI: значок трея создан");
        Ok(Self {
            _tray: tray,
            pause_item,
            cached_tooltip: "ASCIIfy".into(),
            cached_pause_label: "Пауза".into(),
            cached_visual: None,
        })
    }

    pub fn poll(&mut self) -> Vec<TrayAction> {
        let mut actions = Vec::new();
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            match event.id.0.as_str() {
                OPEN_ID => actions.push(TrayAction::Open),
                PAUSE_ID => actions.push(TrayAction::TogglePause),
                EXIT_ID => actions.push(TrayAction::Exit),
                _ => {}
            }
        }
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            match event {
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
                | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } => actions.push(TrayAction::Open),
                _ => {}
            }
        }
        actions
    }

    pub fn update(&mut self, tooltip: &str, pause_label: &str, visual: TrayVisual) {
        if self.cached_tooltip != tooltip && self._tray.set_tooltip(Some(tooltip)).is_ok() {
            self.cached_tooltip = tooltip.to_string();
        }
        if self.cached_pause_label != pause_label {
            self.pause_item.set_text(pause_label);
            self.cached_pause_label = pause_label.to_string();
        }
        if self.cached_visual != Some(visual)
            && let Ok(new_icon) = icon(visual)
            && self._tray.set_icon(Some(new_icon)).is_ok()
        {
            self.cached_visual = Some(visual);
        }
    }
}

pub fn app_icon() -> egui::IconData {
    let image = image::load_from_memory(include_bytes!("../../../assets/icons/asciify.png"))
        .expect("embedded PNG")
        .into_rgba8();
    egui::IconData {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    }
}

fn tray_rgba(visual: TrayVisual) -> Vec<u8> {
    let img = image::load_from_memory(include_bytes!("../../../assets/icons/asciify.png"))
        .expect("embedded PNG")
        .resize_exact(32, 32, image::imageops::FilterType::Lanczos3);
    let mut pixels = img.into_rgba8();
    for p in pixels.pixels_mut() {
        let g = p[1];
        let tint = match visual {
            TrayVisual::Running => continue,
            TrayVisual::Paused => [255, 198, 62],
            TrayVisual::Error => [255, 99, 99],
            TrayVisual::Idle => [154, 154, 162],
        };
        for c in 0..3 {
            p[c] = (u16::from(g) * tint[c] / 255) as u8;
        }
    }
    pixels.into_raw()
}

fn icon(visual: TrayVisual) -> Result<Icon> {
    Icon::from_rgba(tray_rgba(visual), 32, 32).context("не удалось создать иконку трея")
}

#[test]
fn tray_states_have_distinct_colors() {
    let variants = [
        TrayVisual::Running,
        TrayVisual::Paused,
        TrayVisual::Error,
        TrayVisual::Idle,
    ];
    let images = variants.map(tray_rgba);
    for (i, pixels) in images.iter().enumerate() {
        assert_eq!(pixels.len(), 32 * 32 * 4);
        assert!(!images[..i].contains(pixels));
    }
}

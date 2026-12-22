use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use asciify_core::{
    AppSettings, AsciiStyle, ColorMode, DEFAULT_HOTKEY, FitMode, GlyphSet, PauseSettings, Profile,
};
use asciify_win::{GlobalHotkey, ShowEvent, SingleInstance, parse_hotkey};
use eframe::egui::{
    self, Align, Align2, Button, Color32, ColorImage, CornerRadius, FontFamily, FontId, Layout,
    Margin, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, TextureHandle,
    TextureOptions, Vec2, ViewportCommand,
};

use crate::logging;
use crate::preview::{PREVIEW_MAX_FPS, PreviewConfig, PreviewEvent, PreviewFrame, PreviewService};
use crate::service::{ServicePhase, WallpaperService};
use crate::storage;
use crate::tray::{Tray, TrayAction, TrayVisual};

mod cinema;
mod native;

// Sizes are outer dimensions in logical points. Never feed last frame's
// content width back into the next frame's preferred width.
fn sheet(
    ctx: &egui::Context,
    title: &'static str,
    open: &mut bool,
    size: [f32; 2],
    anchor: (Align2, Vec2),
    content: impl FnOnce(&mut egui::Ui),
) -> Option<egui::Response> {
    let bounds = ctx.content_rect().shrink(16.);
    let size = Vec2::from(size).min(bounds.size());
    popup(title, open)
        .title_bar(false)
        .frame(egui::Frame::window(&ctx.global_style()).inner_margin(0))
        .constrain_to(bounds)
        .fixed_size(size)
        .anchor(anchor.0, anchor.1)
        .show(ctx, |ui| {
            let (bar, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 48.), Sense::hover());
            let center = bar.right_center() - Vec2::new(29., 0.);
            let close = Rect::from_center_size(center, Vec2::splat(28.));
            let (pos, align) = if anchor.0 == Align2::RIGHT_BOTTOM {
                (bar.left_center() + Vec2::new(28., 0.), Align2::LEFT_CENTER)
            } else {
                (bar.center(), Align2::CENTER_CENTER)
            };
            ui.painter()
                .text(pos, align, title, FontId::new(18., cinema::heading()), TEXT);
            ui.painter()
                .hline(bar.x_range(), bar.bottom(), Stroke::new(1., BORDER));
            if close_button(ui, close).clicked() {
                ui.close_kind(egui::UiKind::Window);
            }
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .content_margin(Margin {
                    left: 18,
                    right: 18,
                    top: 10,
                    bottom: 14,
                })
                .show(ui, content);
        })
        .map(|w| w.response)
}

// Snap the shared midpoint of the diagonals to the physical pixel grid. Glyph side bearings
// and font baselines must not affect the close target at fractional DPI.
fn close_button(ui: &egui::Ui, rect: Rect) -> egui::Response {
    let response = ui
        .interact(rect, ui.scope_id().with("close"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Закрыть");
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), "Закрыть"));
    let p = ui.painter();
    let hot = ui.ctx().animate_bool_with_time(
        response.id,
        response.hovered() || response.has_focus(),
        0.16,
    );
    let fill = if response.is_pointer_button_down_on() {
        ACCENT_BG
    } else {
        INPUT.lerp_to_gamma(PANEL_ALT, hot)
    };
    let scale = p.pixels_per_point();
    let center = (rect.center().to_vec2() * scale).round() / scale;
    let center = center.to_pos2();
    let side = (rect.width() * 0.5 * scale).round() / scale;
    p.rect(
        Rect::from_center_size(center, Vec2::splat(side * 2.)),
        8.,
        fill,
        Stroke::new(1., BORDER.lerp_to_gamma(ACCENT_DIM, hot)),
        StrokeKind::Inside,
    );
    let d = (4.5 * scale).round() / scale;
    for delta in [Vec2::new(d, d), Vec2::new(d, -d)] {
        p.line_segment([center - delta, center + delta], Stroke::new(1.55, TEXT));
    }
    response
}

fn popup<'a>(title: &'static str, open: &'a mut bool) -> egui::Window<'a> {
    egui::Window::new(title)
        .id(egui::Id::unique(title))
        .enabled(*open)
        .open(open)
        .title_frame(
            egui::Frame::NONE
                .corner_radius(17.)
                .inner_margin(Margin {
                    left: 48,
                    right: 16,
                    top: 11,
                    bottom: 11,
                })
                .fill(PANEL),
        )
        .collapsible(false)
}

// Keep the dock accessible while resizing the two floating tools.
pub(crate) fn tool_window<'a>(
    ctx: &egui::Context,
    title: &'static str,
    open: &'a mut bool,
    size: [f32; 2],
) -> egui::Window<'a> {
    let mut bounds = ctx.content_rect().shrink(16.);
    bounds.max.y -= (ctx.content_rect().height() * 0.16).clamp(104., 144.) + 26.;
    let size = Vec2::from(size).min(bounds.size());
    popup(title, open)
        .constrain_to(bounds)
        .default_rect(Rect::from_center_size(bounds.center(), size))
        .min_size(Vec2::new(380., 220.).min(bounds.size()))
        .max_size(bounds.size())
}

fn dialog(
    ctx: &egui::Context,
    key: &'static str,
    open: bool,
    content: impl FnOnce(&mut egui::Ui),
) -> bool {
    let id = egui::Id::unique(key);
    let alpha = ctx.animate_bool_with_time(id.with("dialog"), open, 0.19);
    if alpha <= 0. {
        return false;
    }
    let response = egui::Modal::new(id)
        .area(egui::Modal::default_area(id).fade_in(false))
        .backdrop_color(Color32::from_black_alpha((116. * alpha) as u8))
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            ui.multiply_opacity(alpha);
            if !open {
                ui.disable();
            }
            egui::Frame::window(ui.style()).show(ui, |ui| {
                ui.set_width(362.);
                content(ui);
            });
        });
    response.should_close()
}

fn dialog_actions(ui: &mut egui::Ui, confirm: impl egui::Widget, enabled: bool) -> (bool, bool) {
    divider(ui, 10.);
    ui.horizontal(|ui| {
        let w = (ui.available_width() - ui.spacing().item_spacing.x) * 0.5;
        let cancel = ui.add_sized([w, 36.], secondary_button("Отмена")).clicked();
        let apply = ui
            .add_enabled_ui(enabled, |ui| ui.add_sized([w, 36.], confirm).clicked())
            .inner;
        (cancel, apply)
    })
    .inner
}

fn hotkey_row(ui: &mut egui::Ui, draft: &mut String) -> bool {
    ui.horizontal(|ui| {
        let button_width = 56.;
        let width = ui.available_width() - ui.spacing().item_spacing.x - button_width;
        ui.add_sized(
            [width, 32.],
            TextEdit::singleline(draft)
                .font(FontId::proportional(13.))
                .text_color(ACCENT),
        );
        ui.add_sized([button_width, 32.], secondary_button("ОК"))
            .clicked()
    })
    .inner
}

const BG: Color32 = Color32::from_rgb(9, 9, 11);
const PANEL: Color32 = Color32::from_rgb(34, 34, 37);
const PANEL_ALT: Color32 = Color32::from_rgb(52, 52, 56);
const INPUT: Color32 = Color32::from_rgb(21, 21, 24);
const BORDER: Color32 = Color32::from_rgb(64, 64, 69);
const BORDER_BRIGHT: Color32 = Color32::from_rgb(98, 98, 104);
const ACCENT: Color32 = Color32::from_rgb(245, 245, 247);
const ACCENT_HOVER: Color32 = Color32::WHITE;
const ACCENT_DIM: Color32 = Color32::from_rgb(132, 132, 142);
const ACCENT_BG: Color32 = Color32::from_rgb(63, 63, 69);
const ACCENT_INK: Color32 = Color32::from_rgb(20, 20, 23);
const TEXT: Color32 = Color32::from_rgb(244, 244, 246);
const DIM: Color32 = Color32::from_rgb(195, 195, 202);
const FAINT: Color32 = Color32::from_rgb(164, 164, 174);
const WARNING: Color32 = Color32::from_rgb(248, 203, 137);
const DANGER: Color32 = Color32::from_rgb(255, 144, 140);
const DANGER_BG: Color32 = Color32::from_rgb(58, 32, 35);

const PREVIEW_INTERVAL: Duration = Duration::from_millis(70);

static PROFILE_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(PartialEq, Eq, Clone, Copy)]
struct FileStamp {
    created: Option<SystemTime>,
    modified: Option<SystemTime>,
    bytes: u64,
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let file = path.metadata().ok().filter(|m| m.is_file())?;
    Some(FileStamp {
        created: file.created().ok(),
        modified: file.modified().ok(),
        bytes: file.len(),
    })
}

pub fn run(args: &[String]) -> Result<()> {
    let autostart_flag = args.iter().any(|arg| arg == "--autostart");
    if let Some(other) = args.iter().find(|arg| arg.as_str() != "--autostart") {
        bail!("неизвестный аргумент '{other}'; запустите без аргументов или с --autostart");
    }
    logging::init();
    logging::log("GUI: запуск");

    let instance = SingleInstance::acquire(r"Local\ASCIIfy.Controller.v1")?;
    let Some(_instance) = instance else {
        let signalled = asciify_win::signal_show_event();
        logging::log(format!(
            "GUI: уже запущен (второй экземпляр); окно активировано={signalled}"
        ));
        if !signalled {
            eprintln!("ASCIIfy уже запущен, но его окно недоступно.");
        }
        return Ok(());
    };
    let show_event = ShowEvent::create().context("не удалось создать событие показа окна")?;
    let (settings, warning) = storage::load_settings();
    let hidden_start = autostart_flag
        && settings
            .active_profile
            .as_ref()
            .is_some_and(|id| settings.profiles.iter().any(|profile| &profile.id == id));

    let size = native::initial_size();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ASCIIfy")
            .with_decorations(true)
            .with_resizable(true)
            .with_icon(crate::tray::app_icon())
            .with_app_id("ASCIIfy")
            .with_inner_size(size)
            .with_min_inner_size(size.min(Vec2::new(760., 460.)))
            .with_visible(!hidden_start),
        centered: true,
        ..Default::default()
    };
    let app_creator = move |cc: &eframe::CreationContext<'_>| -> std::result::Result<
        Box<dyn eframe::App>,
        Box<dyn std::error::Error + Send + Sync>,
    > {
        Ok(Box::new(AsciiFyApp::new(
            cc,
            settings,
            warning,
            hidden_start,
            show_event,
        )))
    };
    eframe::run_native("ASCIIfy", options, Box::new(app_creator))
        .map_err(|error| anyhow!("не удалось запустить графический интерфейс: {error}"))?;
    logging::log("GUI: главный цикл завершён");
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ToastKind {
    Info,
    Error,
}

#[derive(Clone, Debug)]
struct Toast {
    text: String,
    kind: ToastKind,
    expires_at: Instant,
}

struct ScreenshotHook {
    path: PathBuf,
    delay: Duration,
    started: Instant,
    requested: bool,
    done: Arc<AtomicBool>,
}

struct TestHooks {
    started: Instant,
    pause_after: Option<Duration>,
    resume_after: Option<Duration>,
    apply_after: Option<Duration>,
    step2_file: Option<PathBuf>,
    pause_done: bool,
    resume_done: bool,
    apply_done: bool,
}

impl TestHooks {
    fn from_env() -> Self {
        let millis = |name: &str| -> Option<Duration> {
            std::env::var(name)
                .ok()
                .and_then(|value| value.parse::<u64>().ok())
                .map(Duration::from_millis)
        };
        Self {
            started: Instant::now(),
            pause_after: millis("ASCIIFY_TEST_PAUSE_AFTER_MS"),
            resume_after: millis("ASCIIFY_TEST_RESUME_AFTER_MS"),
            apply_after: millis("ASCIIFY_TEST_APPLY_AFTER_MS"),
            step2_file: std::env::var_os("ASCIIFY_TEST_STEP2_FILE").map(PathBuf::from),
            pause_done: false,
            resume_done: false,
            apply_done: false,
        }
    }
}

struct AsciiFyApp {
    settings_open: bool,
    logo: TextureHandle,
    ctx: egui::Context,
    exe_path: PathBuf,
    settings: AppSettings,
    draft: Option<Profile>,
    draft_profile_index: Option<usize>,
    onboarding: bool,
    onboarding_step: u8,
    rename_open: bool,
    rename_focus: bool,
    rename_text: String,
    toast: Option<Toast>,
    preview: PreviewService,
    preview_texture: Option<TextureHandle>,
    thumbnails: std::collections::HashMap<String, (Profile, TextureHandle)>,
    cinema: cinema::Cinema,
    preview_current: Option<PreviewConfig>,
    preview_deadline: Option<Instant>,
    preview_error: Option<String>,
    preview_loading: bool,
    bg_hex_input: String,
    bg_hex_source: [u8; 3],
    fg_hex_input: String,
    fg_hex_source: [u8; 3],
    service: WallpaperService,
    active_stamp: Option<FileStamp>,
    draft_stamp: Option<FileStamp>,
    next_source_check: Instant,
    export: Option<crate::export::Export>,
    tray: Option<Tray>,
    window_visible: bool,
    initial_hide_pending: bool,
    frames_presented: u64,
    exiting: bool,
    hotkey: Option<GlobalHotkey>,
    hotkey_rx: Option<Receiver<()>>,
    hotkey_error: Option<String>,
    hotkey_draft: String,
    show_event: ShowEvent,
    screenshot: Option<ScreenshotHook>,
    test_hooks: TestHooks,
    autostart_registry_error: Option<String>,
}

impl AsciiFyApp {
    fn new(
        cc: &eframe::CreationContext<'_>,
        settings: AppSettings,
        startup_warning: Option<String>,
        hidden_start: bool,
        show_event: ShowEvent,
    ) -> Self {
        native::configure(cc);
        let mut app = Self::initial_state(cc.egui_ctx.clone(), settings, hidden_start, show_event);
        if let Some(warning) = startup_warning {
            app.push_toast(warning, ToastKind::Error);
        }
        match Tray::new() {
            Ok(tray) => app.tray = Some(tray),
            Err(error) => app.push_toast(format!("Трей недоступен: {error:#}"), ToastKind::Error),
        }
        app.sync_autostart_at_startup();
        app.install_startup_hotkey();
        if !app.onboarding {
            app.mark_preview_dirty(true);
            app.start_active_wallpaper();
        }
        if let Some(path) = app.test_hooks.step2_file.clone() {
            app.draft_stamp = file_stamp(&path);
            app.draft = Some(new_profile_from_path(path));
            app.draft_profile_index = None;
            app.onboarding = true;
            app.onboarding_step = 2;
            app.preview_error = None;
            app.preview_texture = None;
            app.bg_hex_input = "#000000".into();
            app.bg_hex_source = [0, 0, 0];
            app.fg_hex_input = "#FFFFFF".into();
            app.fg_hex_source = [255, 255, 255];
            app.mark_preview_dirty(true);
        }
        app
    }

    fn initial_state(
        ctx: egui::Context,
        settings: AppSettings,
        hidden_start: bool,
        show_event: ShowEvent,
    ) -> Self {
        install_style(&ctx);
        let exe_path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("asciify.exe"));

        let (draft, draft_profile_index) = if settings.profiles.is_empty() {
            (None, None)
        } else {
            let index = settings
                .active_profile
                .as_ref()
                .and_then(|active| settings.profiles.iter().position(|p| &p.id == active))
                .unwrap_or(0);
            (Some(settings.profiles[index].clone()), Some(index))
        };
        let (bg_hex_input, bg_hex_source) = draft
            .as_ref()
            .map(|profile| {
                (
                    hex_string(profile.style.background),
                    profile.style.background,
                )
            })
            .unwrap_or_else(|| ("#000000".into(), [0, 0, 0]));
        let (fg_hex_input, fg_hex_source) = draft
            .as_ref()
            .map(|profile| {
                (
                    hex_string(profile.style.foreground),
                    profile.style.foreground,
                )
            })
            .unwrap_or_else(|| ("#FFFFFF".into(), [255, 255, 255]));
        let onboarding = settings.profiles.is_empty();
        let hotkey_draft = settings.hotkey.clone();
        Self {
            settings_open: false,
            logo: ctx.load_texture(
                "asciify-logo",
                ColorImage::from_rgba_unmultiplied([256, 256], &crate::tray::app_icon().rgba),
                TextureOptions::LINEAR,
            ),
            preview: PreviewService::new(ctx.clone()),
            service: WallpaperService::new(ctx.clone()),
            active_stamp: None,
            draft_stamp: draft.as_ref().and_then(|d| file_stamp(&d.source)),
            next_source_check: Instant::now(),
            export: None,
            ctx,
            exe_path,
            settings,
            draft,
            draft_profile_index,
            onboarding,
            onboarding_step: 1,
            rename_open: false,
            rename_focus: false,
            rename_text: String::new(),
            toast: None,
            preview_texture: None,
            thumbnails: Default::default(),
            cinema: Default::default(),
            preview_current: None,
            preview_deadline: None,
            preview_error: None,
            preview_loading: false,
            bg_hex_input,
            bg_hex_source,
            fg_hex_input,
            fg_hex_source,
            tray: None,
            window_visible: !hidden_start,
            initial_hide_pending: hidden_start,
            frames_presented: 0,
            exiting: false,
            hotkey: None,
            hotkey_rx: None,
            hotkey_error: None,
            hotkey_draft,
            show_event,
            screenshot: screenshot_hook_from_env(),
            test_hooks: TestHooks::from_env(),
            autostart_registry_error: None,
        }
    }

    fn push_toast(&mut self, text: impl Into<String>, kind: ToastKind) {
        let text = text.into();
        logging::log(format!("GUI: {text}"));
        let duration = if kind == ToastKind::Error {
            Duration::from_secs(7)
        } else {
            Duration::from_secs(4)
        };
        self.toast = Some(Toast {
            text,
            kind,
            expires_at: Instant::now() + duration,
        });
    }

    fn sync_autostart_at_startup(&mut self) {
        if skip_autostart_registry() {
            return;
        }
        if let Err(error) = asciify_win::set_autostart(self.settings.autostart, &self.exe_path) {
            let message = format!("Не удалось настроить автозапуск: {error:#}");
            logging::log(format!("GUI: {message}"));
            self.autostart_registry_error = Some(message.clone());
            self.push_toast(message, ToastKind::Error);
        }
    }

    fn install_startup_hotkey(&mut self) {
        let wanted = self.settings.hotkey.clone();
        if self.try_register_hotkey(&wanted, false) {
            return;
        }
        let warning = self
            .hotkey_error
            .clone()
            .unwrap_or_else(|| "горячая клавиша недоступна".into());
        if self.try_register_hotkey(DEFAULT_HOTKEY, false) {
            self.settings.hotkey = DEFAULT_HOTKEY.into();
            self.hotkey_draft = DEFAULT_HOTKEY.into();
            let _ = storage::save_settings(&self.settings);
            self.push_toast(
                format!("{warning}. Назначена клавиша по умолчанию {DEFAULT_HOTKEY}."),
                ToastKind::Error,
            );
        } else {
            self.push_toast(
                format!("Горячая клавиша недоступна: {warning}"),
                ToastKind::Error,
            );
        }
    }

    fn try_register_hotkey(&mut self, text: &str, persist: bool) -> bool {
        let spec = match parse_hotkey(text) {
            Ok(spec) => spec,
            Err(message) => {
                self.hotkey_error = Some(message.clone());
                if persist {
                    self.push_toast(format!("Горячая клавиша: {message}"), ToastKind::Error);
                }
                return false;
            }
        };
        if self
            .hotkey
            .as_ref()
            .is_some_and(|hotkey| hotkey.canonical == spec.canonical)
        {
            self.hotkey_error = None;
            self.hotkey_draft = spec.canonical.clone();
            if persist && self.settings.hotkey != spec.canonical {
                self.settings.hotkey = spec.canonical;
                if !self.save_settings() {
                    return false;
                }
            }
            return true;
        }
        match GlobalHotkey::start(&spec) {
            Ok((hotkey, receiver)) => {
                logging::log(format!(
                    "GUI: горячая клавиша зарегистрирована: {}",
                    spec.canonical
                ));
                self.hotkey = Some(hotkey);
                self.hotkey_rx = Some(receiver);
                self.hotkey_error = None;
                self.hotkey_draft = spec.canonical.clone();
                if persist {
                    self.settings.hotkey = spec.canonical.clone();
                    if !self.save_settings() {
                        return false;
                    }
                    self.push_toast(
                        format!("Горячая клавиша сохранена: {}", spec.canonical),
                        ToastKind::Info,
                    );
                }
                true
            }
            Err(error) => {
                let message = format!("{error:#}");
                self.hotkey_error = Some(message.clone());
                if persist {
                    self.push_toast(
                        format!("Не удалось назначить горячую клавишу: {message}"),
                        ToastKind::Error,
                    );
                }
                false
            }
        }
    }

    fn save_settings(&mut self) -> bool {
        match storage::save_settings(&self.settings) {
            Ok(()) => true,
            Err(error) => {
                self.push_toast(
                    format!("Ошибка сохранения настроек: {error:#}"),
                    ToastKind::Error,
                );
                false
            }
        }
    }

    fn start_active_wallpaper(&mut self) {
        let Some(active_id) = self.settings.active_profile.clone() else {
            return;
        };
        let Some(profile) = self
            .settings
            .profiles
            .iter()
            .find(|profile| profile.id == active_id)
            .cloned()
        else {
            return;
        };
        self.active_stamp = file_stamp(&profile.source);
        if self.active_stamp.is_none() {
            self.detach_source(&profile);
            return;
        }
        if let Err(message) = validate_media_path(&profile.source) {
            self.push_toast(
                format!("Активный профиль «{}»: {message}", profile.name),
                ToastKind::Error,
            );
            return;
        }
        if let Err(error) = self.service.apply(&profile, &self.settings) {
            self.push_toast(
                format!("Не удалось запустить обои: {error:#}"),
                ToastKind::Error,
            );
        }
    }

    fn detach_source(&mut self, profile: &Profile) {
        self.service.stop_wallpaper();
        self.active_stamp = None;
        self.settings.active_profile = None;
        self.thumbnails
            .retain(|_, (p, _)| p.source != profile.source);
        self.initial_hide_pending = false;
        self.cinema.dismiss();
        self.show_window();
        if self
            .draft
            .as_ref()
            .is_some_and(|d| d.source == profile.source)
        {
            self.reset_preview_for_new_draft();
            self.draft_stamp = None;
        }
        self.push_toast(
            format!(
                "Обои «{}» сняты. Файл исчез или изменился. Укажите файл заново.",
                profile.name
            ),
            ToastKind::Error,
        );
        self.save_settings();
    }

    fn check_sources(&mut self) {
        if Instant::now() < self.next_source_check || self.exiting {
            return;
        }
        self.next_source_check = Instant::now() + Duration::from_millis(500);
        // Check the applied profile independently of the editor and decoder.
        // Cached GIFs, static frames and paused workers may have no open file.
        if let Some(id) = &self.settings.active_profile
            && let Some(profile) = self.settings.profiles.iter().find(|p| &p.id == id)
            && file_stamp(&profile.source) != self.active_stamp
        {
            self.detach_source(&profile.clone());
        }
        if let Some(draft) = &self.draft
            && self.draft_stamp.is_some()
            && file_stamp(&draft.source) != self.draft_stamp
        {
            self.thumbnails.remove(&draft.id);
            self.reset_preview_for_new_draft();
            self.draft_stamp = None;
        }
    }

    fn mark_preview_dirty(&mut self, immediate: bool) {
        // Throttle continuous drags without postponing every update until release.
        if !immediate && self.preview_deadline.is_some() {
            return;
        }
        let delay = if immediate {
            Duration::ZERO
        } else {
            PREVIEW_INTERVAL
        };
        self.preview_deadline = Some(Instant::now() + delay);
        self.ctx.request_repaint_after(delay);
    }

    fn reset_preview_for_new_draft(&mut self) {
        self.cinema.focus = false;
        self.preview.stop();
        self.preview_current = None;
        self.draft_stamp = self.draft.as_ref().and_then(|d| file_stamp(&d.source));
        self.preview_texture = None;
        self.cinema.size = None;
        self.preview_error = None;
        self.preview_loading = false;
        let colors = self
            .draft
            .as_ref()
            .map(|draft| (draft.style.background, draft.style.foreground));
        if let Some((background, foreground)) = colors {
            if background != self.bg_hex_source {
                self.bg_hex_source = background;
                self.bg_hex_input = hex_string(background);
            }
            if foreground != self.fg_hex_source {
                self.fg_hex_source = foreground;
                self.fg_hex_input = hex_string(foreground);
            }
        }
    }

    fn preview_suspended(&self) -> bool {
        self.service
            .status
            .as_ref()
            .is_some_and(|s| s.reasons.iter().any(|r| r != "manual"))
    }

    fn desired_preview(&self) -> Option<PreviewConfig> {
        if !self.window_visible
            || self.cinema.minimized
            || self.preview_suspended()
            || (self.onboarding && self.onboarding_step == 1)
        {
            return None;
        }
        let draft = self.draft.as_ref()?;
        if self.service.manual_pause
            && self.preview_texture.is_some()
            && self.settings.active_profile.as_ref() == Some(&draft.id)
            && self
                .draft_profile_index
                .and_then(|i| self.settings.profiles.get(i))
                == Some(draft)
        {
            return None;
        }
        Some(PreviewConfig {
            cache_mib: self.settings.gif_cache_mib.min(16),
            source: draft.source.clone(),
            style: draft.style.clone(),
            fps: preview_fps(draft),
            software_decode: self.settings.software_decode,
        })
    }

    fn sync_preview(&mut self) {
        if self.draft.is_some() && self.draft_stamp.is_none() {
            if self.preview_error.is_none() {
                self.preview_error =
                    Some("Файл недоступен или заменён. Укажите путь заново.".into());
            }
            return;
        }
        let desired = self.desired_preview();
        let Some(desired) = desired else {
            if self.preview_current.is_some()
                || self.preview_loading
                || self.preview_error.is_some()
            {
                self.preview.stop();
                self.preview_current = None;
                self.preview_deadline = None;
                self.preview_error = None;
                self.preview_loading = false;
            }
            return;
        };
        if self.preview_current.as_ref() == Some(&desired) {
            self.preview_deadline = None;
            return;
        }
        if self.preview_deadline.is_none() {
            self.preview_deadline = Some(Instant::now());
        }
        if self
            .preview_deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            self.preview.set_config(desired.clone());
            self.preview_current = Some(desired);
            self.preview_deadline = None;
            self.preview_error = None;
            self.preview_loading = true;
        }
    }

    fn drain_preview_events(&mut self) {
        while let Some(event) = self.preview.poll() {
            match event {
                PreviewEvent::Frame(frame) => self.accept_preview_frame(frame),
                PreviewEvent::Error { message, .. } => {
                    self.preview_error = Some(message);
                    self.preview_loading = false;
                    self.preview_texture = None;
                }
            }
        }
    }

    fn accept_preview_frame(&mut self, frame: PreviewFrame) {
        self.cinema.size = Some(frame.source_size);
        if self.preview_texture.is_none() {
            self.cinema.fade_in = Some(Instant::now());
        }
        // The rasterizer always emits opaque pixels.
        let image = ColorImage::from_rgba_premultiplied(
            [frame.width as usize, frame.height as usize],
            &frame.rgba,
        );
        // Use the first available frame, without opening additional decoders.
        if let Some(profile) = self
            .draft_profile_index
            .and_then(|i| self.settings.profiles.get(i))
            && self.draft.as_ref() == Some(profile)
            && self
                .preview_current
                .as_ref()
                .is_some_and(|c| c.source == profile.source && c.style == profile.style)
            && self
                .thumbnails
                .get(&profile.id)
                .is_none_or(|(saved, _)| saved != profile)
            && let Some(source) = image::RgbaImage::from_raw(frame.width, frame.height, frame.rgba)
        {
            self.thumbnails
                .retain(|id, _| self.settings.profiles.iter().any(|p| &p.id == id));
            let small = image::imageops::thumbnail(&source, 240, 135);
            let texture = self.ctx.load_texture(
                format!("thumb-{}", profile.id),
                ColorImage::from_rgba_unmultiplied([240, 135], small.as_raw()),
                TextureOptions::LINEAR,
            );
            self.thumbnails
                .insert(profile.id.clone(), (profile.clone(), texture));
        }
        if let Some(texture) = &mut self.preview_texture {
            texture.set(image, TextureOptions::LINEAR);
        } else {
            self.preview_texture = Some(self.ctx.load_texture(
                "asciify-live-preview",
                image,
                TextureOptions::LINEAR,
            ));
        }
        self.preview_error = None;
        self.preview_loading = false;
    }

    fn toggle_manual_pause(&mut self) {
        if self.service.phase() == ServicePhase::Stopped {
            return;
        }
        self.service.toggle_manual_pause();
        self.ctx.request_repaint();
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_path_buf())
                .collect::<Vec<_>>()
        });
        let Some(path) = dropped.into_iter().next() else {
            return;
        };
        self.accept_dropped_file(path);
    }

    fn accept_dropped_file(&mut self, path: PathBuf) {
        if let Err(message) = validate_media_path(&path) {
            self.push_toast(format!("Файл не подходит: {message}"), ToastKind::Error);
            return;
        }
        if self.onboarding && self.onboarding_step == 1 {
            self.draft = Some(new_profile_from_path(path));
            self.draft_profile_index = None;
            self.onboarding_step = 2;
            self.reset_preview_for_new_draft();
            self.mark_preview_dirty(true);
            return;
        }
        if self.draft.is_some() {
            if let Some(draft) = self.draft.as_mut() {
                draft.source = path;
            }
            self.preview_error = None;
            self.reset_preview_for_new_draft();
            self.mark_preview_dirty(true);
        }
    }

    fn handle_show_event(&mut self) {
        if self.show_event.was_signaled() && !self.window_visible && !self.exiting {
            self.show_window();
        }
    }

    fn poll_hotkey(&mut self) {
        let mut presses = 0usize;
        if let Some(receiver) = &self.hotkey_rx {
            while receiver.try_recv().is_ok() {
                presses += 1;
            }
        }
        for _ in 0..presses {
            self.toggle_manual_pause();
        }
    }

    fn poll_tray(&mut self) {
        let Some(tray) = self.tray.as_mut() else {
            return;
        };
        let actions = tray.poll();
        self.apply_tray_actions(actions);
    }

    fn apply_tray_actions(&mut self, actions: Vec<TrayAction>) {
        for action in actions {
            match action {
                TrayAction::Open => {
                    if !self.window_visible {
                        self.show_window();
                    } else {
                        self.ctx.send_viewport_cmd(ViewportCommand::Focus);
                    }
                }
                TrayAction::TogglePause => self.toggle_manual_pause(),
                TrayAction::Exit => self.request_exit(),
            }
        }
    }

    fn update_tray(&mut self) {
        let (tooltip, pause_label, visual) = self.tray_state();
        if let Some(tray) = self.tray.as_mut() {
            tray.update(&tooltip, pause_label, visual);
        }
    }

    fn tray_state(&self) -> (String, &'static str, TrayVisual) {
        let label = if self.service.manual_pause {
            "Снять ручную паузу"
        } else {
            "Пауза вручную"
        };
        if self.service.phase() == ServicePhase::Error {
            return (
                "ASCIIfy — ошибка. Откройте окно для подробностей".into(),
                label,
                TrayVisual::Error,
            );
        }
        if let Some(status) = &self.service.status
            && status.is_frozen()
        {
            let detail = if self.service.manual_pause {
                "пауза вручную".to_string()
            } else {
                format!("пауза: {}", localized_reasons(&status.reasons))
            };
            return (format!("ASCIIfy — {detail}"), label, TrayVisual::Paused);
        }
        if self.service.manual_pause && self.service.phase() != ServicePhase::Stopped {
            return ("ASCIIfy — пауза вручную".into(), label, TrayVisual::Paused);
        }
        match self.service.phase() {
            ServicePhase::Running => ("ASCIIfy — работают".into(), label, TrayVisual::Running),
            ServicePhase::Starting => ("ASCIIfy — запуск…".into(), label, TrayVisual::Idle),
            ServicePhase::Retrying => (
                "ASCIIfy — перезапуск worker…".into(),
                label,
                TrayVisual::Error,
            ),
            ServicePhase::Stopped => ("ASCIIfy — ждут профиль".into(), label, TrayVisual::Idle),
            ServicePhase::Error => unreachable!(),
        }
    }

    fn show_window(&mut self) {
        logging::log("GUI: окно показано из трея");
        self.window_visible = true;
        self.ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        self.ctx
            .send_viewport_cmd(ViewportCommand::Minimized(false));
        self.ctx.send_viewport_cmd(ViewportCommand::Focus);
        self.preview_current = None;
        self.mark_preview_dirty(true);
        self.ctx.request_repaint();
    }

    fn hide_window(&mut self) {
        logging::log("GUI: окно скрыто в трей; превью остановлено");
        self.window_visible = false;
        self.preview.stop();
        self.preview_current = None;
        self.preview_deadline = None;
        self.preview_loading = false;
        self.preview_texture = None;
        self.cinema.size = None;
        self.ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        if let Some(tray) = &self.tray {
            let _ = tray;
        } else {
            self.push_toast(
                "Окно скрыто, но значок трея недоступен. Откройте ASCIIfy повторным запуском.",
                ToastKind::Error,
            );
        }
        self.ctx.request_repaint();
    }

    fn request_exit(&mut self) {
        if self.exiting {
            return;
        }
        self.exiting = true;
        logging::log("GUI: запрошен полный выход");
        self.preview.stop();
        self.service.shutdown();
        self.hotkey = None;
        self.hotkey_rx = None;
        self.tray = None;
        self.ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn choose_new_file(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Выберите фото, GIF или видео")
            .add_filter(
                "Медиафайлы ASCIIfy",
                &["jpg", "jpeg", "png", "webp", "gif", "mp4", "m4v", "mov"],
            )
            .pick_file()
        else {
            return;
        };
        if let Err(message) = validate_media_path(&path) {
            self.push_toast(format!("Файл не подходит: {message}"), ToastKind::Error);
            return;
        }
        self.draft = Some(new_profile_from_path(path));
        self.draft_profile_index = None;
        self.onboarding = true;
        self.onboarding_step = 2;
        self.reset_preview_for_new_draft();
        self.mark_preview_dirty(true);
    }

    fn choose_replace_file(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Заменить источник")
            .add_filter(
                "Медиафайлы ASCIIfy",
                &["jpg", "jpeg", "png", "webp", "gif", "mp4", "m4v", "mov"],
            )
            .pick_file()
        else {
            return;
        };
        if let Err(message) = validate_media_path(&path) {
            self.push_toast(format!("Файл не подходит: {message}"), ToastKind::Error);
            return;
        }
        if let Some(draft) = self.draft.as_mut() {
            draft.source = path;
            self.preview_error = None;
            self.reset_preview_for_new_draft();
            self.mark_preview_dirty(true);
        }
    }

    fn select_profile(&mut self, index: usize) {
        let Some(profile) = self.settings.profiles.get(index).cloned() else {
            return;
        };
        self.onboarding = false;
        self.onboarding_step = 1;
        self.draft = Some(profile);
        self.draft_profile_index = Some(index);
        self.reset_preview_for_new_draft();
        self.mark_preview_dirty(true);
    }

    fn select_alternative_profile(&mut self) {
        let Some(target) = self.alternative_profile_index() else {
            return;
        };
        self.select_profile(target);
    }

    fn alternative_profile_index(&self) -> Option<usize> {
        let current = self.draft_profile_index?;
        if self.settings.profiles.len() <= 1 {
            return None;
        }
        if let Some(active_index) = self
            .settings
            .active_profile
            .as_ref()
            .and_then(|id| self.settings.profiles.iter().position(|p| &p.id == id))
            && active_index != current
        {
            return Some(active_index);
        }
        (0..self.settings.profiles.len()).find(|&index| index != current)
    }

    fn apply_draft(&mut self) -> bool {
        let Some(draft) = self.draft.clone() else {
            self.push_toast("Сначала выберите файл", ToastKind::Error);
            return false;
        };
        if let Err(message) = validate_media_path(&draft.source) {
            self.preview_error = Some(message.clone());
            self.push_toast(message, ToastKind::Error);
            return false;
        }
        if self.draft_stamp.is_none() || self.draft_stamp != file_stamp(&draft.source) {
            self.push_toast("Укажите файл заново", ToastKind::Error);
            return false;
        }
        if let Some(error) = &self.preview_error {
            self.push_toast(
                format!("Профиль не применён: источник не читается ({error})"),
                ToastKind::Error,
            );
            return false;
        }
        let mut candidate = draft.clone();
        candidate.name = candidate.name.trim().to_string();
        if candidate.name.is_empty() {
            candidate.name = "Без имени".into();
        }
        if candidate.style.validate().is_err() || candidate.target_fps == 0 {
            self.push_toast("Параметры профиля вне допустимых границ", ToastKind::Error);
            return false;
        }
        let previous_settings = self.settings.clone();
        let existing_index = self.draft_profile_index;
        if let Some(index) = existing_index {
            let Some(existing) = self.settings.profiles.get_mut(index) else {
                self.push_toast("Выбранный профиль больше не существует", ToastKind::Error);
                return false;
            };
            let old_id = existing.id.clone();
            candidate.id = old_id.clone();
            *existing = candidate.clone();
            self.settings.active_profile = Some(old_id);
        } else {
            self.settings.profiles.push(candidate.clone());
            let index = self.settings.profiles.len() - 1;
            self.draft_profile_index = Some(index);
            self.settings.active_profile = Some(candidate.id.clone());
        }
        if !self.save_settings() {
            self.settings = previous_settings;
            self.draft_profile_index = existing_index;
            return false;
        }
        self.draft = Some(candidate.clone());
        self.onboarding = false;
        self.onboarding_step = 1;
        // Select by id rather than stale index.
        if let Some(index) = self
            .settings
            .profiles
            .iter()
            .position(|profile| profile.id == candidate.id)
        {
            self.draft_profile_index = Some(index);
        }
        self.active_stamp = self.draft_stamp;
        if let Err(error) = self.service.apply(&candidate, &self.settings) {
            self.push_toast(
                format!("Не удалось запустить обои: {error:#}"),
                ToastKind::Error,
            );
            return false;
        }
        self.push_toast(
            format!("Обои «{}» запущены", candidate.name),
            ToastKind::Info,
        );
        self.ctx.request_repaint();
        true
    }

    fn save_draft_as_new(&mut self) {
        let Some(draft) = self.draft.clone() else {
            return;
        };
        if let Err(message) = validate_media_path(&draft.source) {
            self.push_toast(message, ToastKind::Error);
            return;
        }
        let mut copy = draft;
        copy.id = new_profile_id();
        copy.name = format!("{} — копия", copy.name.trim());
        copy.target_fps = copy.target_fps.clamp(15, 60);
        self.settings.profiles.push(copy.clone());
        let index = self.settings.profiles.len() - 1;
        self.draft = Some(copy);
        self.draft_profile_index = Some(index);
        self.onboarding = false;
        if self.save_settings() {
            self.push_toast("Профиль сохранён как новый", ToastKind::Info);
        }
    }

    fn duplicate_current_draft(&mut self) {
        let Some(draft) = self.draft.clone() else {
            return;
        };
        let mut copy = draft;
        copy.id = new_profile_id();
        copy.name = format!("{} — копия", copy.name.trim());
        self.settings.profiles.push(copy.clone());
        let index = self.settings.profiles.len() - 1;
        self.draft = Some(copy);
        self.draft_profile_index = Some(index);
        self.onboarding = false;
        self.preview_error = None;
        self.reset_preview_for_new_draft();
        self.mark_preview_dirty(true);
        if self.save_settings() {
            self.push_toast("Профиль скопирован", ToastKind::Info);
        }
    }

    fn reset_draft(&mut self) {
        if let Some(index) = self.draft_profile_index
            && let Some(saved) = self.settings.profiles.get(index).cloned()
        {
            self.draft = Some(saved);
            self.preview_error = None;
            self.reset_preview_for_new_draft();
            self.mark_preview_dirty(true);
            return;
        }
        if let Some(draft) = self.draft.as_mut() {
            draft.style = AsciiStyle::default();
            draft.target_fps = 30;
            draft.name = file_stem_name(&draft.source);
            self.bg_hex_source = draft.style.background;
            self.bg_hex_input = hex_string(draft.style.background);
            self.fg_hex_source = draft.style.foreground;
            self.fg_hex_input = hex_string(draft.style.foreground);
            self.preview_error = None;
            self.mark_preview_dirty(true);
        }
    }

    fn delete_selected_profile(&mut self) {
        let Some(index) = self.draft_profile_index else {
            self.discard_new_profile();
            return;
        };
        let Some(removed) = self.settings.profiles.get(index).cloned() else {
            return;
        };
        let previous_active = self.settings.active_profile.clone();
        self.settings.profiles.remove(index);
        let was_active = self.settings.active_profile.as_deref() == Some(removed.id.as_str());
        let mut active_replacement: Option<Profile> = None;
        if was_active {
            if self.settings.profiles.is_empty() {
                self.settings.active_profile = None;
            } else {
                let next_index = index.min(self.settings.profiles.len() - 1);
                let next = self.settings.profiles[next_index].clone();
                self.settings.active_profile = Some(next.id.clone());
                active_replacement = Some(next);
            }
        }
        if !self.save_settings() {
            self.settings.profiles.insert(index, removed);
            self.settings.active_profile = previous_active;
            return;
        }
        if was_active {
            if active_replacement.is_some() {
                self.start_active_wallpaper();
            } else {
                self.service.stop_wallpaper();
            }
        }
        self.onboarding = self.settings.profiles.is_empty();
        self.onboarding_step = 1;
        if self.onboarding {
            self.draft = None;
            self.draft_profile_index = None;
            self.preview_texture = None;
            self.preview_error = None;
            self.preview.stop();
            self.preview_current = None;
        } else {
            let next_index = index.min(self.settings.profiles.len() - 1);
            self.draft = Some(self.settings.profiles[next_index].clone());
            self.draft_profile_index = Some(next_index);
            self.preview_error = None;
            self.reset_preview_for_new_draft();
            self.mark_preview_dirty(true);
        }
        self.push_toast(
            format!("Профиль «{}» удалён", removed.name),
            ToastKind::Info,
        );
    }

    fn discard_new_profile(&mut self) {
        if self.onboarding && self.settings.profiles.is_empty() {
            return;
        }
        self.onboarding = false;
        self.onboarding_step = 1;
        self.preview_error = None;
        let preferred = self
            .settings
            .active_profile
            .as_ref()
            .and_then(|id| self.settings.profiles.iter().position(|p| &p.id == id))
            .unwrap_or(0);
        if let Some(profile) = self.settings.profiles.get(preferred).cloned() {
            self.draft = Some(profile);
            self.draft_profile_index = Some(preferred);
        }
        self.reset_preview_for_new_draft();
        self.mark_preview_dirty(true);
    }

    fn set_playback_settings(
        &mut self,
        new_pause: PauseSettings,
        software_decode: bool,
        gif_cache_mib: u16,
    ) {
        if self.settings.pause == new_pause
            && self.settings.software_decode == software_decode
            && self.settings.gif_cache_mib == gif_cache_mib
        {
            return;
        }
        let old_pause = std::mem::replace(&mut self.settings.pause, new_pause);
        let old_cache = std::mem::replace(&mut self.settings.gif_cache_mib, gif_cache_mib);
        let old_decode = std::mem::replace(&mut self.settings.software_decode, software_decode);
        if self.save_settings() {
            self.start_active_wallpaper();
        } else {
            self.settings.pause = old_pause;
            self.settings.software_decode = old_decode;
            self.settings.gif_cache_mib = old_cache;
        }
    }

    fn set_autostart_setting(&mut self, enabled: bool) {
        if self.settings.autostart == enabled {
            return;
        }
        if !skip_autostart_registry()
            && let Err(error) = asciify_win::set_autostart(enabled, &self.exe_path)
        {
            self.autostart_registry_error = Some(format!("{error:#}"));
            self.push_toast(
                format!("Не удалось изменить автозапуск: {error:#}"),
                ToastKind::Error,
            );
            return;
        }
        self.settings.autostart = enabled;
        self.autostart_registry_error = None;
        if self.save_settings() {
            self.push_toast(
                if enabled {
                    "Автозапуск включён"
                } else {
                    "Автозапуск выключен"
                },
                ToastKind::Info,
            );
        }
    }

    fn apply_hotkey_from_draft(&mut self) {
        let wanted = self.hotkey_draft.clone();
        self.try_register_hotkey(&wanted, true);
    }

    fn export_file(&mut self) {
        let Some(profile) = self.draft.as_ref() else {
            return;
        };
        let ext = crate::export::extension(&profile.source);
        let format = ext.to_ascii_uppercase();
        let name = format!("{}-ASCII.{ext}", file_stem_name(&profile.source));
        let Some(mut path) = rfd::FileDialog::new()
            .set_title("Экспорт ASCII")
            .add_filter(&format, &[ext])
            .set_file_name(name)
            .save_file()
        else {
            return;
        };
        if path.extension().is_none() {
            path.set_extension(ext);
        }
        if self.draft_stamp != file_stamp(&profile.source) {
            self.push_toast("Источник изменился. Укажите файл заново.", ToastKind::Error);
            return;
        }
        match crate::export::Export::start(profile.clone(), self.settings.software_decode, path) {
            Ok(job) => self.export = Some(job),
            Err(error) => self.push_toast(format!("Ошибка экспорта: {error:#}"), ToastKind::Error),
        }
    }

    fn render_settings(&mut self, ui: &mut egui::Ui) {
        let mut request_exit = false;
        let mut new_pause = self.settings.pause.clone();
        let mut new_autostart = self.settings.autostart;
        let mut cache = self.settings.gif_cache_mib.min(256);
        let mut software_decode = self.settings.software_decode;

        let mut open = self.settings_open;
        sheet(
            ui.ctx(),
            "Настройки",
            &mut open,
            [422., 584.],
            (Align2::CENTER_CENTER, Vec2::ZERO),
            |ui| {
                section_title(ui, "Автопауза");
                pause_switch_row(ui, "Полноэкранное окно", &mut new_pause.fullscreen);
                ui.add_enabled_ui(new_pause.fullscreen, |ui| {
                    pause_switch_row(
                        ui,
                        "Также развёрнутые окна",
                        &mut new_pause.include_maximized,
                    );
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Возобновить через").size(13.0).color(DIM));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            egui::ComboBox::from_id_salt("resume-delay")
                                .width(112.)
                                .selected_text(format!("{} мс", new_pause.resume_delay_ms))
                                .show_ui(ui, |ui| {
                                    for ms in [0, 250, 500, 750, 1000, 2000, 5000] {
                                        ui.selectable_value(
                                            &mut new_pause.resume_delay_ms,
                                            ms,
                                            format!("{ms} мс"),
                                        );
                                    }
                                });
                        });
                    });
                });
                pause_switch_row(ui, "Блокировка", &mut new_pause.session_lock);
                pause_switch_row(ui, "Сон", &mut new_pause.suspend);
                pause_switch_row(ui, "Выключение дисплея", &mut new_pause.display_off);

                divider(ui, 8.0);
                section_title(ui, "Горячая клавиша");
                if hotkey_row(ui, &mut self.hotkey_draft) {
                    self.apply_hotkey_from_draft();
                }
                if let Some(error) = &self.hotkey_error {
                    ui.label(
                        RichText::new(truncate(error, 90))
                            .color(DANGER)
                            .font(FontId::proportional(12.)),
                    );
                }

                divider(ui, 8.0);
                section_title(ui, "Общие");
                pause_switch_row(ui, "Программное декодирование видео", &mut software_decode);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Кэш GIF").size(13.0).color(DIM));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        egui::ComboBox::from_id_salt("gif-cache")
                            .width(112.)
                            .selected_text(cache_label(cache))
                            .show_ui(ui, |ui| {
                                for n in [0, 8, 16, 32, 64, 128, 256] {
                                    ui.selectable_value(&mut cache, n, cache_label(n));
                                }
                            })
                            .response
                            .on_hover_text(
                                "Хранить кадры в памяти, если весь цикл помещается в лимит.",
                            );
                    });
                });
                pause_switch_row(ui, "Автозапуск", &mut new_autostart);
                ui.label(
                    RichText::new("При закрытии окна обои продолжат работать в трее.")
                        .color(FAINT)
                        .font(FontId::proportional(12.)),
                );
                if let Some(error) = &self.autostart_registry_error {
                    ui.label(
                        RichText::new(truncate(error, 90))
                            .color(DANGER)
                            .font(FontId::proportional(12.)),
                    );
                }
                divider(ui, 8.);
                ui.horizontal(|ui| {
                    let exit = ui.add_sized([96.0, 32.0], danger_button("Выход"));
                    if exit.clicked() {
                        request_exit = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(concat!("v", env!("CARGO_PKG_VERSION")))
                                .color(FAINT)
                                .font(FontId::proportional(12.)),
                        );
                    });
                });
            },
        );
        self.settings_open = open;

        self.set_playback_settings(new_pause, software_decode, cache);
        self.set_autostart_setting(new_autostart);
        if request_exit {
            self.request_exit();
        }
    }

    fn ui_right(&mut self, ui: &mut egui::Ui) {
        let Some(before) = self
            .draft
            .as_ref()
            .map(|draft| (draft.style.clone(), draft.target_fps))
        else {
            return;
        };
        let dirty = self
            .draft_profile_index
            .and_then(|i| self.settings.profiles.get(i))
            != self.draft.as_ref();
        let mut apply = false;
        let mut save_as_new = false;
        let mut reset = false;

        egui::Frame::NONE
            .fill(PANEL)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(16))
            .inner_margin(Margin::same(13))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ScrollArea::vertical()
                    .id_salt("inspector-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width((ui.available_width() - 10.0).max(210.0));
                        ui.spacing_mut().item_spacing.y = 5.;
                        ui.allocate_ui_with_layout(
                            Vec2::new(ui.available_width(), 28.),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.label(
                                    RichText::new("Параметры")
                                        .color(ACCENT)
                                        .font(FontId::new(18., cinema::heading())),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let (rect, _) =
                                        ui.allocate_exact_size(Vec2::splat(28.), Sense::hover());
                                    if close_button(ui, rect).clicked() {
                                        self.cinema.inspector = false;
                                    }
                                    ui.label(
                                        RichText::new(if dirty {
                                            "● Черновик"
                                        } else {
                                            "Сохранено"
                                        })
                                        .color(if dirty { WARNING } else { DIM })
                                        .font(FontId::proportional(13.0)),
                                    );
                                });
                            },
                        );
                        divider(ui, 5.0);
                        let Some(draft) = self.draft.as_mut() else {
                            return;
                        };

                        inspector_group(ui, "Изображение", false, |ui| {
                            image_controls(ui, &mut draft.style)
                        });
                        inspector_group(ui, "Символы и частота", true, |ui| {
                            ui.horizontal(|ui| {
                                let gap = 5.0;
                                let width = ((ui.available_width() - gap * 2.0) / 3.0).max(60.0);
                                ui.spacing_mut().item_spacing.x = gap;
                                for (value, label) in [
                                    (GlyphSet::Ascii, "ASCII"),
                                    (GlyphSet::Blocks, "Блоки"),
                                    (GlyphSet::Braille, "Брайль"),
                                ] {
                                    let selected = draft.style.glyph_set == value;
                                    if ui
                                        .add_sized([width, 30.0], segmented_button(label, selected))
                                        .clicked()
                                    {
                                        draft.style.glyph_set = value;
                                    }
                                }
                            });

                            crate::symbols::show(ui, &mut draft.style);
                            performance_controls(ui, draft);
                            slider_row(ui, "Колонки", &mut draft.style.columns, 16..=400, true);
                            slider_row(ui, "Частота, FPS", &mut draft.target_fps, 15..=60, true);

                            divider(ui, 6.0);
                        });
                        inspector_group(ui, "Интерактивность", false, |ui| {
                            crate::interaction::show(ui, &mut draft.style.interaction);
                        });
                        inspector_group(ui, "Тон", false, |ui| {
                            slider_row(
                                ui,
                                "Контраст",
                                &mut draft.style.contrast,
                                0.25..=3.0,
                                false,
                            );
                            slider_row(ui, "Гамма", &mut draft.style.gamma, 0.2..=2.0, false);

                            divider(ui, 6.0);
                        });
                        inspector_group(ui, "Цвет символов", false, |ui| {
                            ui.horizontal(|ui| {
                                let gap = 5.0;
                                let width = ((ui.available_width() - gap * 2.0) / 3.0).max(60.0);
                                ui.spacing_mut().item_spacing.x = gap;
                                for (value, label) in [
                                    (ColorMode::Original, "Исходный"),
                                    (ColorMode::Monochrome, "Моно"),
                                    (ColorMode::Tint, "Оттенок"),
                                ] {
                                    let selected = draft.style.color_mode == value;
                                    if ui
                                        .add_sized([width, 30.0], segmented_button(label, selected))
                                        .clicked()
                                    {
                                        draft.style.color_mode = value;
                                    }
                                }
                            });
                            ui.add_space(3.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Оттенок")
                                        .color(DIM)
                                        .font(FontId::proportional(13.0)),
                                );
                                ui.color_edit_button_srgb(&mut draft.style.foreground);
                                let width = (ui.available_width() - 4.0).max(60.0);
                                let response = ui.add_sized(
                                    [width, 26.0],
                                    TextEdit::singleline(&mut self.fg_hex_input)
                                        .font(FontId::proportional(13.0))
                                        .text_color(TEXT),
                                );
                                if response.changed()
                                    && let Some(color) = parse_hex_color(&self.fg_hex_input)
                                {
                                    draft.style.foreground = color;
                                    self.fg_hex_source = color;
                                }
                                if draft.style.foreground != self.fg_hex_source {
                                    self.fg_hex_source = draft.style.foreground;
                                    self.fg_hex_input = hex_string(draft.style.foreground);
                                }
                            });
                            slider_row(
                                ui,
                                "Сила оттенка",
                                &mut draft.style.tint_strength,
                                0.0..=1.0,
                                false,
                            );

                            divider(ui, 6.0);
                        });
                        inspector_group(ui, "Фон", false, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Цвет фона")
                                        .color(DIM)
                                        .font(FontId::proportional(13.0)),
                                );
                                ui.color_edit_button_srgb(&mut draft.style.background);
                                ui.label(
                                    RichText::new(hex_string(draft.style.background))
                                        .color(ACCENT)
                                        .font(FontId::proportional(13.0)),
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                for color in BACKGROUND_PRESETS {
                                    let selected = draft.style.background == color;
                                    if color_swatch(ui, color, selected).clicked() {
                                        draft.style.background = color;
                                        self.bg_hex_source = color;
                                        self.bg_hex_input = hex_string(color);
                                    }
                                }
                            });
                            ui.horizontal(|ui| {
                                let width = (ui.available_width() - 4.0).max(60.0);
                                let response = ui.add_sized(
                                    [width, 27.0],
                                    TextEdit::singleline(&mut self.bg_hex_input)
                                        .font(FontId::proportional(13.0))
                                        .text_color(TEXT),
                                );
                                if response.changed()
                                    && let Some(color) = parse_hex_color(&self.bg_hex_input)
                                {
                                    draft.style.background = color;
                                    self.bg_hex_source = color;
                                }
                                if draft.style.background != self.bg_hex_source {
                                    self.bg_hex_source = draft.style.background;
                                    self.bg_hex_input = hex_string(draft.style.background);
                                }
                            });
                            if parse_hex_color(&self.bg_hex_input).is_none() {
                                ui.label(
                                    RichText::new("Введите цвет в формате #RRGGBB")
                                        .color(WARNING)
                                        .font(FontId::proportional(12.)),
                                );
                            }
                        });
                        ui.add_space(6.0);
                        if ui
                            .add_sized([ui.available_width(), 34.], primary_button("Применить"))
                            .clicked()
                        {
                            apply = true;
                        }
                        if ui
                            .add_sized(
                                [ui.available_width(), 34.0],
                                secondary_button("Сохранить как новый профиль"),
                            )
                            .clicked()
                        {
                            save_as_new = true;
                        }
                        ui.add_space(3.0);
                        if ui
                            .add_sized(
                                [ui.available_width(), 34.0],
                                secondary_button("Сбросить изменения"),
                            )
                            .clicked()
                        {
                            reset = true;
                        }
                    });
            });

        if apply && self.apply_draft() {
            self.cinema.inspector = false;
        }
        if save_as_new {
            self.save_draft_as_new();
        }
        if reset {
            self.reset_draft();
        }
        let changed = self
            .draft
            .as_ref()
            .is_some_and(|draft| draft.style != before.0 || draft.target_fps != before.1);
        if changed {
            self.mark_preview_dirty(false);
        }
    }

    fn preview_aspect(&self) -> f32 {
        self.preview_texture
            .as_ref()
            .map(|t| {
                let size = t.resolution_vec2();
                size.x / size.y.max(1.0)
            })
            .unwrap_or(16.0 / 9.0)
    }

    fn statistics(&self, ui: &mut egui::Ui) {
        let phase = self.service.phase();
        let Some(status) = &self.service.status else {
            let text = match phase {
                ServicePhase::Error => "Обои остановлены",
                ServicePhase::Retrying => "Перезапуск",
                ServicePhase::Starting => "Запуск",
                ServicePhase::Stopped => "Нет данных",
                ServicePhase::Running => "Ожидание данных",
            };
            ui.label(text);
            return;
        };
        let frozen = status.is_frozen() || self.service.manual_pause;
        let decoder = if status.decoder_open {
            "Открыт"
        } else if !frozen
            && phase == ServicePhase::Running
            && self.settings.profiles.iter().any(|p| {
                Some(&p.id) == self.settings.active_profile.as_ref()
                    && p.source
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("gif"))
            })
        {
            "Кэш GIF"
        } else {
            "Закрыт"
        };
        let row = |ui: &mut egui::Ui, label: &str, value: String, color| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label).size(14.).color(DIM));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(value)
                            .font(FontId::new(14., cinema::heading()))
                            .color(color),
                    );
                });
            });
        };
        row(
            ui,
            "Воспроизведение",
            if frozen {
                "На паузе"
            } else {
                "Активно"
            }
            .into(),
            if frozen { WARNING } else { ACCENT },
        );
        divider(ui, 6.);
        row(
            ui,
            "Показано кадров",
            status.frames_rendered.to_string(),
            TEXT,
        );
        row(ui, "Декодировано", status.frames_decoded.to_string(), TEXT);
        row(
            ui,
            "Пропущено",
            status.frames_dropped.to_string(),
            if status.frames_dropped > 0 {
                WARNING
            } else {
                TEXT
            },
        );
        row(ui, "Циклы", status.loop_restarts.to_string(), TEXT);
        row(
            ui,
            "Позиция (PTS)",
            format!("{:.2} с", status.last_pts_ms as f64 / 1000.),
            TEXT,
        );
        row(
            ui,
            "Активное время",
            format!("{:.1} с", status.active_ms as f64 / 1000.),
            TEXT,
        );
        row(ui, "Декодер", decoder.into(), TEXT);
        if !status.layer_attached {
            ui.colored_label(DANGER, "Слой не подключён");
        }
        let restores = status.layer_restarts + status.gpu_restarts;
        if restores > 0 {
            row(ui, "Восстановления", restores.to_string(), WARNING);
        }
    }

    fn render_rename_window(&mut self, ctx: &egui::Context) {
        let mut apply = false;
        let mut cancel = false;
        let close = dialog(ctx, "rename-profile", self.rename_open, |ui| {
            ui.heading("Имя профиля");
            ui.add_space(6.);
            let response = ui.add_sized(
                [ui.available_width(), 34.],
                TextEdit::singleline(&mut self.rename_text).font(FontId::proportional(14.)),
            );
            if self.rename_focus {
                response.request_focus();
                self.rename_focus = false;
            }
            (cancel, apply) = dialog_actions(
                ui,
                primary_button("Сохранить"),
                !self.rename_text.trim().is_empty(),
            );
            apply |= response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        });
        if apply {
            let name = self.rename_text.trim().to_string();
            if name.is_empty() {
                self.push_toast("Имя профиля не может быть пустым", ToastKind::Error);
            } else if let Some(draft) = self.draft.as_mut() {
                draft.name = name;
                self.rename_open = false;
            }
        }
        if cancel || close {
            self.rename_open = false;
        }
    }

    fn render_toast(&mut self, ctx: &egui::Context) {
        let Some(toast) = self.toast.clone() else {
            return;
        };
        if Instant::now() >= toast.expires_at {
            self.toast = None;
            return;
        }
        let (fill, stroke) = if toast.kind == ToastKind::Error {
            (DANGER_BG, DANGER)
        } else {
            (ACCENT_BG, ACCENT_DIM)
        };
        egui::Area::new(egui::Id::unique("asciify-toast"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_TOP, [0., 78.])
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(fill)
                    .stroke(Stroke::new(1.0, stroke))
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_max_width(480.);
                        ui.label(
                            RichText::new(truncate(&toast.text, 150))
                                .color(TEXT)
                                .font(FontId::proportional(13.0)),
                        );
                    });
            });
    }

    fn handle_screenshot(&mut self, ctx: &egui::Context) {
        let mut screenshot_done = false;
        if let Some(hook) = &mut self.screenshot {
            if !hook.requested && hook.started.elapsed() >= hook.delay {
                hook.requested = true;
                let path = hook.path.clone();
                let done = hook.done.clone();
                let repaint_ctx = ctx.clone();
                ctx.request_screenshot(move |image| {
                    let [width, height] = image.resolution();
                    let mut bytes = Vec::with_capacity(width * height * 4);
                    for pixel in image.pixels() {
                        bytes.extend_from_slice(&pixel.to_array());
                    }
                    if let Some(parent) = path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let result = image::save_buffer(
                        &path,
                        &bytes,
                        width as u32,
                        height as u32,
                        image::ExtendedColorType::Rgba8,
                    );
                    match result {
                        Ok(()) => logging::log(format!("GUI: снимок сохранён {}", path.display())),
                        Err(error) => logging::log(format!(
                            "GUI: не удалось сохранить снимок {}: {error}",
                            path.display()
                        )),
                    }
                    done.store(true, Ordering::SeqCst);
                    repaint_ctx.request_repaint();
                });
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            if hook.done.load(Ordering::SeqCst) {
                screenshot_done = true;
            }
        }
        if screenshot_done {
            self.screenshot = None;
            self.request_exit();
        }
    }

    fn handle_test_hooks(&mut self) {
        let elapsed = self.test_hooks.started.elapsed();
        if !self.test_hooks.pause_done
            && self
                .test_hooks
                .pause_after
                .is_some_and(|after| elapsed >= after)
        {
            self.test_hooks.pause_done = true;
            logging::log("GUI-TEST: manual pause");
            if !self.service.manual_pause {
                self.toggle_manual_pause();
            }
        }
        if !self.test_hooks.resume_done
            && self
                .test_hooks
                .resume_after
                .is_some_and(|after| elapsed >= after)
        {
            self.test_hooks.resume_done = true;
            logging::log("GUI-TEST: manual resume");
            if self.service.manual_pause {
                self.toggle_manual_pause();
            }
        }
        if !self.test_hooks.apply_done
            && self
                .test_hooks
                .apply_after
                .is_some_and(|after| elapsed >= after)
        {
            self.test_hooks.apply_done = true;
            logging::log("GUI-TEST: apply draft");
            self.apply_draft();
        }
    }
}

impl eframe::App for AsciiFyApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.initial_hide_pending && self.frames_presented > 0 {
            // eframe 0.38 shows the window after the first painted frame even
            // when ViewportBuilder::with_visible(false) was requested. For an
            // autostart launch we hide it again immediately after that frame.
            self.initial_hide_pending = false;
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            logging::log("GUI: автозапуск — окно скрыто в трей");
        }
        if ctx.input(|input| input.viewport().close_requested()) && !self.exiting {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.hide_window();
        }
        self.handle_show_event();
        self.poll_hotkey();
        self.poll_tray();
        self.handle_test_hooks();
        self.check_sources();
        if let Some(result) = self.export.as_mut().and_then(crate::export::Export::poll) {
            self.export = None;
            match result {
                Ok(path) => self.push_toast(
                    format!("ASCII сохранён в {}", path.display()),
                    ToastKind::Info,
                ),
                Err(error) => self.push_toast(format!("{error:#}"), ToastKind::Error),
            }
        }
        self.service.poll();
        self.cinema.minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        self.drain_preview_events();
        self.sync_preview();
        self.update_tray();
        if self.window_visible {
            self.handle_screenshot(ctx);
        }
        if self.hotkey.is_some() {
            ctx.request_repaint_after(Duration::from_millis(if self.window_visible {
                250
            } else {
                120
            }));
        } else {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if (!self.window_visible && !self.initial_hide_pending) || self.cinema.minimized {
            self.frames_presented += 1;
            return;
        }
        if !self.cinema.modal_open() && !self.rename_open {
            self.handle_dropped_files(&ctx);
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(BG))
            .show(ui, |ui| {
                self.render_cinema(ui);
                self.render_settings(ui);
            });
        self.render_rename_window(&ctx);
        self.render_toast(&ctx);
        self.frames_presented += 1;
    }
}

impl Drop for AsciiFyApp {
    fn drop(&mut self) {
        self.preview.stop();
        self.service.shutdown();
        self.hotkey = None;
        self.tray = None;
    }
}

fn install_style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "jetbrains_mono".into(),
        Arc::new(egui::FontData::from_static(include_bytes!(
            "../../../assets/fonts/JetBrainsMono-Regular.ttf"
        ))),
    );
    // Load the installed Windows UI typefaces. Keep a bundled Cyrillic fallback.
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .insert(0, "jetbrains_mono".into());
    }
    let folder = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("Fonts");
    for (file, family) in [
        ("segoeui.ttf", FontFamily::Proportional),
        ("seguisb.ttf", cinema::heading()),
    ] {
        let mut names = fonts.families[&FontFamily::Proportional].clone();
        if let Ok(bytes) = std::fs::read(folder.join(file)) {
            fonts
                .font_data
                .insert(file.into(), Arc::new(egui::FontData::from_owned(bytes)));
            names.insert(0, file.into());
        }
        fonts.families.insert(family, names);
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
    style.text_styles = [
        (
            egui::TextStyle::Heading,
            FontId::new(18., cinema::heading()),
        ),
        (
            egui::TextStyle::Body,
            FontId::new(14.5, FontFamily::Proportional),
        ),
        (
            egui::TextStyle::Button,
            FontId::new(13.5, FontFamily::Proportional),
        ),
        (
            egui::TextStyle::Small,
            FontId::new(11.0, FontFamily::Proportional),
        ),
        (
            egui::TextStyle::Monospace,
            FontId::new(13.0, FontFamily::Monospace),
        ),
    ]
    .into();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(9.0, 5.0);
    style.spacing.slider_width = 150.0;
    style.spacing.interact_size = Vec2::new(28.0, 24.0);
    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(TEXT);
    visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
    visuals.panel_fill = BG;
    visuals.window_fill = PANEL;
    visuals.window_stroke = Stroke::new(1.0, BORDER);
    visuals.extreme_bg_color = INPUT;
    visuals.faint_bg_color = PANEL_ALT;
    visuals.hyperlink_color = ACCENT;
    visuals.warn_fg_color = WARNING;
    visuals.error_fg_color = DANGER;
    visuals.selection.bg_fill = ACCENT_BG;
    visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.noninteractive.bg_fill = PANEL_ALT;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.inactive.weak_bg_fill = INPUT;
    visuals.widgets.inactive.bg_fill = INPUT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.hovered.weak_bg_fill = PANEL_ALT;
    visuals.widgets.hovered.bg_fill = PANEL_ALT;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT_DIM);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, ACCENT_HOVER);
    visuals.widgets.active.weak_bg_fill = ACCENT_BG;
    visuals.widgets.active.bg_fill = ACCENT_BG;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.open = visuals.widgets.hovered;
    style.animation_time = 0.19;
    visuals.window_corner_radius = CornerRadius::same(18);
    visuals.menu_corner_radius = CornerRadius::same(12);
    style.spacing.window_margin = Margin::same(18);
    for block in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.noninteractive,
    ] {
        block.corner_radius = CornerRadius::same(8);
    }
    style.visuals = visuals;
    ctx.set_style_of(egui::Theme::Dark, style);
}

fn validate_media_path(path: &Path) -> std::result::Result<(), String> {
    let metadata = std::fs::metadata(path)
        .map_err(|error| format!("файл недоступен: {} ({error})", path.display()))?;
    if !metadata.is_file() {
        return Err(format!("это не файл: {}", path.display()));
    }
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !["jpg", "jpeg", "png", "webp", "gif", "mp4", "m4v", "mov"].contains(&extension.as_str()) {
        return Err(format!(
            "неподдерживаемый формат «{extension}»; нужны JPG, PNG, WebP, GIF, MP4/M4V/MOV (H.264)"
        ));
    }
    Ok(())
}

fn new_profile_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let counter = PROFILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("profile-{nanos:x}-{counter:x}")
}

fn new_profile_from_path(path: PathBuf) -> Profile {
    Profile {
        id: new_profile_id(),
        name: file_stem_name(&path),
        source: path,
        style: AsciiStyle::default(),
        target_fps: 30,
    }
}

fn file_stem_name(path: &Path) -> String {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.trim().is_empty())
        .unwrap_or("Мой профиль")
        .to_string()
}

fn file_kind_short(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "gif" => "GIF · анимация",
        "png" => "PNG · изображение",
        "jpg" | "jpeg" => "JPEG · изображение",
        "webp" => "WebP · изображение",
        "mp4" | "m4v" | "mov" => "MP4 · H.264",
        _ => "ФАЙЛ",
    }
}

fn hex_string(color: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", color[0], color[1], color[2])
}

fn parse_hex_color(text: &str) -> Option<[u8; 3]> {
    let trimmed = text.trim().trim_start_matches('#');
    if trimmed.len() != 6 || !trimmed.is_ascii() {
        return None;
    }
    Some([
        u8::from_str_radix(&trimmed[0..2], 16).ok()?,
        u8::from_str_radix(&trimmed[2..4], 16).ok()?,
        u8::from_str_radix(&trimmed[4..6], 16).ok()?,
    ])
}

fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut result: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    result.push('…');
    result
}

fn localized_reasons(reasons: &[String]) -> String {
    let names: Vec<&str> = reasons
        .iter()
        .map(|reason| match reason.as_str() {
            "manual" => "вручную",
            "fullscreen" => "полноэкранное окно",
            "session_locked" => "сеанс заблокирован",
            "suspended" => "сон системы",
            "display_off" => "дисплей выключен",
            _ => "другая причина",
        })
        .collect();
    if names.is_empty() {
        "пауза".into()
    } else {
        names.join(", ")
    }
}

fn skip_autostart_registry() -> bool {
    std::env::var_os("ASCIIFY_SKIP_AUTOSTART_SYNC").is_some()
}

fn screenshot_hook_from_env() -> Option<ScreenshotHook> {
    let path = std::env::var_os("ASCIIFY_SCREENSHOT")?;
    let delay_ms = std::env::var("ASCIIFY_SCREENSHOT_DELAY_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(1200);
    Some(ScreenshotHook {
        path: PathBuf::from(path),
        delay: Duration::from_millis(delay_ms),
        started: Instant::now(),
        requested: false,
        done: Arc::new(AtomicBool::new(false)),
    })
}

fn feedback(button: Button<'static>) -> impl egui::Widget {
    move |ui: &mut egui::Ui| {
        let response = ui.add(button);
        let shade = if response.is_pointer_button_down_on() {
            Color32::from_black_alpha(42)
        } else if response.hovered() || response.has_focus() {
            Color32::from_white_alpha(20)
        } else {
            Color32::TRANSPARENT
        };
        if shade != Color32::TRANSPARENT {
            ui.painter().rect_filled(response.rect, 9., shade);
            ui.painter().rect_stroke(
                response.rect,
                9.,
                Stroke::new(1., ACCENT_DIM),
                StrokeKind::Inside,
            );
        }
        response
    }
}

fn primary_button(text: impl Into<String>) -> impl egui::Widget {
    feedback(
        Button::new(
            RichText::new(text.into())
                .color(ACCENT_INK)
                .font(FontId::proportional(13.5)),
        )
        .fill(ACCENT)
        .stroke(Stroke::new(1.0, ACCENT))
        .corner_radius(CornerRadius::same(9)),
    )
}

fn secondary_button(text: impl Into<String>) -> impl egui::Widget {
    feedback(
        Button::new(
            RichText::new(text.into())
                .color(TEXT)
                .font(FontId::proportional(13.0)),
        )
        .fill(PANEL_ALT)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(9)),
    )
}

fn danger_button(text: impl Into<String>) -> impl egui::Widget {
    feedback(
        Button::new(
            RichText::new(text.into())
                .color(DANGER)
                .font(FontId::proportional(13.0)),
        )
        .fill(DANGER_BG)
        .stroke(Stroke::new(1.0, DANGER))
        .corner_radius(CornerRadius::same(9)),
    )
}

fn segmented_button(text: &str, selected: bool) -> impl egui::Widget {
    let button = Button::new(
        RichText::new(text.to_string())
            .color(if selected { ACCENT_INK } else { DIM })
            .font(FontId::proportional(13.0)),
    )
    .corner_radius(CornerRadius::same(9));
    feedback(if selected {
        button.fill(ACCENT).stroke(Stroke::new(1.0, ACCENT))
    } else {
        button.fill(INPUT).stroke(Stroke::new(1.0, BORDER))
    })
}

fn divider(ui: &mut egui::Ui, space: f32) {
    ui.add_space(space * 0.5);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, BORDER);
    ui.add_space(space * 0.5);
}

fn section_title(ui: &mut egui::Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .color(ACCENT)
            .font(FontId::new(15., cinema::heading())),
    );
}

fn inspector_group(
    ui: &mut egui::Ui,
    title: &str,
    open: bool,
    content: impl FnOnce(&mut egui::Ui),
) {
    ui.add_space(3.);
    egui::CollapsingHeader::new(
        RichText::new(title)
            .color(TEXT)
            .font(FontId::new(14., cinema::heading())),
    )
    .default_open(open)
    .show_unindented(ui, |ui| {
        ui.set_width(ui.available_width());
        content(ui);
    });
}

fn reset_position(style: &mut AsciiStyle) {
    style.zoom = 100;
    style.offset_x = 0;
    style.offset_y = 0;
}

fn image_controls(ui: &mut egui::Ui, style: &mut AsciiStyle) {
    slider_row(ui, "Масштаб, %", &mut style.zoom, 25..=400, true);
    egui::ComboBox::from_id_salt("fit")
        .width(ui.available_width())
        .selected_text(match style.fit {
            FitMode::Fill => "Заполнить",
            FitMode::Fit => "Вписать",
            FitMode::Stretch => "Растянуть",
        })
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut style.fit, FitMode::Fill, "Заполнить");
            ui.selectable_value(&mut style.fit, FitMode::Fit, "Вписать");
            ui.selectable_value(&mut style.fit, FitMode::Stretch, "Растянуть");
        });
    slider_row(
        ui,
        "По горизонтали, %",
        &mut style.offset_x,
        -100..=100,
        true,
    );
    slider_row(ui, "По вертикали, %", &mut style.offset_y, -100..=100, true);
    if ui
        .add_sized(
            [ui.available_width(), 32.0],
            secondary_button("Сбросить положение"),
        )
        .clicked()
    {
        reset_position(style);
    }
}

const PRESETS: [(&str, u16, u16); 3] = [
    ("Экономия", 100, 15),
    ("Баланс", 160, 30),
    ("Качество", 240, 60),
];

fn preview_fps(profile: &Profile) -> u16 {
    if profile.target_fps == 15 && profile.style.columns == 100 {
        5
    } else {
        profile.target_fps.min(PREVIEW_MAX_FPS)
    }
}

fn performance_controls(ui: &mut egui::Ui, draft: &mut Profile) {
    let current = PRESETS
        .iter()
        .find(|(_, cols, fps)| (*cols, *fps) == (draft.style.columns, draft.target_fps))
        .map_or("Свои параметры", |(name, _, _)| *name);
    egui::ComboBox::from_id_salt("performance")
        .width(ui.available_width())
        .selected_text(current)
        .show_ui(ui, |ui| {
            for (name, cols, fps) in PRESETS {
                if ui
                    .selectable_label(current == name, format!("{name} · {cols} кол. · {fps} FPS"))
                    .clicked()
                {
                    draft.style.columns = cols;
                    draft.target_fps = fps;
                }
            }
        });
}

fn cache_label(n: u16) -> String {
    if n == 0 {
        "Выкл.".to_owned()
    } else {
        format!("{n} МиБ")
    }
}

fn slider_row<T>(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut T,
    range: std::ops::RangeInclusive<T>,
    integer: bool,
) where
    T: egui::emath::Numeric,
{
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(label)
                .color(DIM)
                .font(FontId::proportional(13.0)),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let speed = if integer { 1.0 } else { 0.01 };
            let decimals = if integer { 0 } else { 2 };
            ui.add(
                egui::DragValue::new(value)
                    .range(range.clone())
                    .speed(speed)
                    .fixed_decimals(decimals),
            )
            .on_hover_text("Нажмите для ввода или перетащите для изменения");
        });
    });
    ui.spacing_mut().slider_width = ui.available_width();
    let mut slider = egui::Slider::new(value, range)
        .show_value(false)
        .trailing_fill(true);
    if integer {
        slider = slider.step_by(1.0);
    }
    ui.scope(|ui| {
        let visuals = ui.visuals_mut();
        visuals.selection.bg_fill = Color32::from_gray(193);
        let widgets = &mut visuals.widgets;
        widgets.inactive.bg_fill = Color32::from_gray(69);
        widgets.inactive.fg_stroke = Stroke::new(4., TEXT);
        for state in [&mut widgets.hovered, &mut widgets.active] {
            state.bg_fill = TEXT;
            state.fg_stroke = Stroke::new(2., Color32::WHITE);
        }
        ui.add(slider);
    });
}

fn switch(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let (rect, mut response) = ui.allocate_exact_size(Vec2::new(42.0, 22.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let painter = ui.painter();
    let hot = response.hovered() || response.has_focus();
    let fill = match (*on, hot) {
        (true, true) => Color32::WHITE,
        (true, false) => ACCENT,
        (false, true) => PANEL_ALT,
        (false, false) => INPUT,
    };
    painter.rect_filled(rect, CornerRadius::same(11), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(11),
        Stroke::new(1.0, if *on { ACCENT } else { BORDER_BRIGHT }),
        StrokeKind::Inside,
    );
    let t = ui.ctx().animate_bool_with_time(response.id, *on, 0.18);
    let knob_x = egui::lerp(rect.min.x + 12.0..=rect.max.x - 12.0, t);
    painter.circle_filled(
        Pos2::new(knob_x, rect.center().y),
        if response.is_pointer_button_down_on() {
            8.5
        } else {
            7.
        },
        if *on { ACCENT_INK } else { DIM },
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn pause_switch_row(ui: &mut egui::Ui, label: &str, value: &mut bool) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(label)
                .color(TEXT)
                .font(FontId::proportional(13.0)),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            switch(ui, value);
        });
    });
}

fn color_swatch(ui: &mut egui::Ui, color: [u8; 3], selected: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(27.0, 27.0), Sense::click());
    let painter = ui.painter();
    let rect = rect.expand(if response.is_pointer_button_down_on() {
        -1.
    } else if response.hovered() || response.has_focus() {
        1.
    } else {
        0.
    });
    let corner = CornerRadius::same(9);
    painter.rect_filled(
        rect,
        corner,
        Color32::from_rgb(color[0], color[1], color[2]),
    );
    painter.rect_stroke(
        rect,
        corner,
        Stroke::new(
            if selected { 2.0 } else { 1.0 },
            if selected { ACCENT } else { BORDER_BRIGHT },
        ),
        StrokeKind::Inside,
    );
    if selected {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "✓",
            FontId::proportional(15.0),
            if luminance(color) > 140 {
                ACCENT_INK
            } else {
                ACCENT
            },
        );
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

fn luminance(color: [u8; 3]) -> u32 {
    (color[0] as u32 * 2126 + color[1] as u32 * 7152 + color[2] as u32 * 722) / 10000
}

const BACKGROUND_PRESETS: [[u8; 3]; 6] = [
    [0, 0, 0],
    [8, 24, 16],
    [12, 28, 48],
    [32, 18, 42],
    [240, 236, 220],
    [96, 20, 22],
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_keeps_fit_and_grid() {
        let mut style = AsciiStyle {
            zoom: 350,
            offset_x: -42,
            offset_y: 15,
            fit: FitMode::Fit,
            columns: 216,
            ..Default::default()
        };
        reset_position(&mut style);
        assert_eq!((style.zoom, style.offset_x, style.offset_y), (100, 0, 0));
        assert_eq!((style.fit, style.columns), (FitMode::Fit, 216));
    }

    #[test]
    fn hex_color_parser_accepts_hash_and_rejects_garbage() {
        assert_eq!(parse_hex_color("#75F68F"), Some([117, 246, 143]));
        assert_eq!(parse_hex_color("000000"), Some([0, 0, 0]));
        assert_eq!(parse_hex_color("#abc"), None);
        assert_eq!(parse_hex_color("#GGGGGG"), None);
        assert_eq!(parse_hex_color("#1234567"), None);
    }

    #[test]
    fn truncation_is_unicode_safe() {
        assert_eq!(truncate("ASCIIfy", 4), "ASC…");
        assert_eq!(truncate("ASCIIfy", 20), "ASCIIfy");
        assert_eq!(truncate("Привет, мир", 6), "Приве…");
    }

    #[test]
    fn media_path_validation_reports_missing_file_and_extension() {
        let missing = std::env::temp_dir().join("asciify-no-such-media-for-test.mp4");
        assert!(validate_media_path(&missing).is_err());
        let dir = std::env::temp_dir().join(format!("asciify-gui-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let exe = dir.join("clip.exe");
        std::fs::write(&exe, b"not a media file").unwrap();
        let error = validate_media_path(&exe).unwrap_err();
        assert!(error.contains("неподдерживаемый формат"));
        let image = dir.join("frame.png");
        std::fs::write(&image, b"not really png").unwrap();
        assert!(validate_media_path(&image).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn settings_stay_centered_at_windows_scales() {
    let ctx = egui::Context::default();
    let mut app = AsciiFyApp::initial_state(
        ctx.clone(),
        AppSettings::default(),
        false,
        ShowEvent::create().unwrap(),
    );
    app.settings_open = true;
    app.hotkey_draft = DEFAULT_HOTKEY.repeat(10);
    app.hotkey_error = Some("Тестовая ошибка".repeat(12));
    for (w, h, dpi) in [
        (1280., 720., 1.),
        (1366., 768., 1.25),
        (1920., 1080., 1.5),
        (1536., 960., 2.),
        (3840., 2160., 2.),
    ] {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h) / dpi);
        let mut previous = None;
        for i in 0..45 {
            let mut input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(dpi);
            let _ = ctx.run_ui(input, |ui| {
                app.render_settings(ui);
                let rect = egui::AreaState::load(&ctx, egui::Id::unique("Настройки"))
                    .unwrap()
                    .rect();
                if i > 2 {
                    assert!(screen.contains_rect(rect), "{screen:?} {rect:?}");
                    assert!(
                        rect.center().distance(screen.center()) < 1.5,
                        "{screen:?} {rect:?}"
                    );
                    assert!((rect.width() - 422.).abs() < 1., "{rect:?}");
                    if let Some(last) = previous {
                        assert_eq!(rect, last);
                    }
                    previous = Some(rect);
                }
            });
        }
    }
}

#[test]
fn settings_close_target_stays_in_the_header_on_small_screens() {
    let ctx = egui::Context::default();
    let mut app = AsciiFyApp::initial_state(
        ctx.clone(),
        AppSettings::default(),
        false,
        ShowEvent::create().unwrap(),
    );
    app.settings_open = true;
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(760., 460.));
    let pos = Pos2::new(screen.center().x + 211. - 30., 16. + 25.);
    for i in 0..10 {
        let mut input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(i as f64 * 0.1),
            events: vec![egui::Event::PointerMoved(pos)],
            ..Default::default()
        };
        if i >= 8 {
            input.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: i == 8,
                modifiers: Default::default(),
            });
        }
        let _ = ctx.run_ui(input, |ui| app.render_settings(ui));
        assert_eq!(app.settings_open, i < 9);
    }
}

//! The preview is the canvas. Only transient controls paint above it.
use super::*;
use egui::{Id, Painter, Response, Ui, pos2, vec2};

const CAPTION_HEIGHT: f32 = 136.;
const LIVE: Color32 = Color32::from_rgb(149, 226, 183);
const RIM: Color32 = Color32::from_rgba_premultiplied(43, 43, 43, 43);
const GLASS: Color32 = Color32::from_rgba_premultiplied(35, 35, 39, 232);

#[derive(Default)]
pub(super) struct Cinema {
    pub(super) inspector: bool,
    pub(super) focus: bool,
    pub(super) minimized: bool,
    pub(super) size: Option<(u32, u32)>,
    pub(super) fade_in: Option<Instant>,
    actions: bool,
    stats: bool,
    console: bool,
    export: bool,
    delete: bool,
    first: usize,
    last_index: Option<usize>,
    thumbnails: DockLoader,
}

// Generate one still at a time, never decoding more than the four visible
// profiles. The active preview already supplies its own first frame.
#[derive(Default)]
struct DockLoader {
    job: Option<std::thread::JoinHandle<(Profile, Option<ColorImage>)>>,
    checked: std::collections::HashMap<String, Option<FileStamp>>,
    failed: std::collections::HashSet<String>,
    next: Option<Instant>,
}

fn thumbnail(profile: &Profile, software: bool) -> Result<ColorImage> {
    let mut source = asciify_media::MediaSource::open_with_decoder(&profile.source, software)?;
    let mut pixels = Vec::new();
    let meta = source.decode_into(&mut pixels)?.context("пустой файл")?;
    drop(source);
    let display = asciify_win::primary_display_size()?;
    let mut style = profile.style.clone();
    style.columns = style.columns.min(160);
    let layout = asciify_render::GridLayout::build(480, 270, &style)?;
    let mut ascii = asciify_core::AsciiFrame::new(layout.columns, layout.rows);
    asciify_core::convert_for_display(
        &pixels,
        (meta.width, meta.height),
        (layout.columns, layout.rows),
        display,
        &style,
        &mut ascii,
    )?;
    let rgba = crate::preview::rasterize_ascii(&ascii, &layout, &style, 480, 270);
    Ok(ColorImage::from_rgba_premultiplied([480, 270], &rgba))
}
impl Cinema {
    pub(super) fn modal_open(&self) -> bool {
        self.export || self.delete
    }

    pub(super) fn dismiss(&mut self) {
        self.inspector = false;
        self.focus = false;
        self.actions = false;
        self.export = false;
        self.delete = false;
    }
}

pub(super) fn heading() -> FontFamily {
    FontFamily::Name("Cinema Semibold".into())
}

fn ease(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}

fn fade(ui: &Ui, key: &str, visible: bool, seconds: f32) -> f32 {
    ease(
        ui.ctx()
            .animate_bool_with_time(ui.scope_id().with(key), visible, seconds),
    )
}

fn gradient(p: &Painter, r: Rect, top: u8, bottom: u8) {
    let mut mesh = egui::Mesh::default();
    for (pt, a) in [
        (r.left_top(), top),
        (r.right_top(), top),
        (r.left_bottom(), bottom),
        (r.right_bottom(), bottom),
    ] {
        mesh.colored_vertex(pt, Color32::from_black_alpha(a));
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    p.add(mesh);
}

#[derive(Clone, Copy, PartialEq)]
enum Icon {
    Settings,
    Export,
    Tune,
    Play,
    Pause,
    More,
    Expand,
    Close,
    Plus,
    Prev,
    Next,
    Stats,
    Console,
    Empty,
}

fn draw_icon(p: &Painter, c: Pos2, icon: Icon, color: Color32) {
    let stroke = Stroke::new(1.6, color);
    let point = |x, y| c + vec2(x, y);
    let line = |x, y, u, v| {
        p.line_segment([point(x, y), point(u, v)], stroke);
    };
    let dot = |x, y, r| {
        p.circle_filled(point(x, y), r, color);
    };
    match icon {
        Icon::Settings => {
            p.circle_stroke(c, 3., stroke);
            let mut pts = Vec::with_capacity(32);
            for k in 0..32 {
                let rad = if (k + 1) % 4 < 2 { 9. } else { 7.1 };
                let a = std::f32::consts::TAU * (k as f32 + 0.5) / 32.;
                pts.push(point(a.cos() * rad, a.sin() * rad));
            }
            p.add(egui::Shape::closed_line(pts, stroke));
        }
        Icon::Tune => {
            for (x, y) in [(-3., -6.), (3., 0.), (-2., 6.)] {
                line(-8., y, x - 2., y);
                line(x + 2., y, 8., y);
                p.circle_stroke(point(x, y), 2., stroke);
            }
        }
        Icon::Export => {
            line(-7., -1., -7., 7.);
            line(7., -1., 7., 7.);
            line(-7., 7., 7., 7.);
            line(0., 2., 0., -9.);
            line(-4., -5., 0., -9.);
            line(0., -9., 4., -5.);
        }
        Icon::Play => {
            p.add(egui::Shape::convex_polygon(
                vec![point(-5., -7.), point(7., 0.), point(-5., 7.)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Pause => {
            for x in [-3.6, 3.6] {
                p.rect_filled(
                    Rect::from_center_size(point(x, 0.), vec2(4., 14.)),
                    1.,
                    color,
                );
            }
        }
        Icon::More => {
            for x in [-6., 0., 6.] {
                dot(x, 0., 1.7);
            }
        }
        Icon::Expand => {
            for x in [-7., 7.] {
                for y in [-7., 7.] {
                    line(x, y, x * 0.36, y);
                    line(x, y, x, y * 0.36);
                }
            }
        }
        Icon::Close => {
            line(-5., -5., 5., 5.);
            line(-5., 5., 5., -5.);
        }
        Icon::Plus => {
            line(0., -8., 0., 8.);
            line(-8., 0., 8., 0.);
        }
        Icon::Prev | Icon::Next => {
            let s = if icon == Icon::Prev { -1. } else { 1. };
            line(-3. * s, -6., 3. * s, 0.);
            line(3. * s, 0., -3. * s, 6.);
        }
        Icon::Stats => {
            for (x, y) in [(-7., 2.), (-2., -7.), (3., -3.), (8., -5.)] {
                line(x, y, x, 7.);
            }
        }
        Icon::Console => {
            line(-7., -6., -1., 0.);
            line(-7., 6., -1., 0.);
            line(1., 6., 8., 6.);
        }
        Icon::Empty => {}
    }
}

fn hit(ui: &Ui, r: Rect, key: &str, label: &str) -> Response {
    let response = ui
        .interact(r, ui.scope_id().with(key), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    response
}

fn pill(ui: &Ui, r: Rect, icon: Icon, text: &str, label: &str, primary: bool) -> bool {
    let response = hit(ui, r, label, label);
    let hot = ui.ctx().animate_bool_with_time(
        response.id.with("over"),
        response.hovered() || response.has_focus(),
        0.17,
    );
    let press = ui.ctx().animate_bool_with_time(
        response.id.with("down"),
        response.is_pointer_button_down_on(),
        0.15,
    );
    let rect = r.expand(hot - 1.6 * press);
    let fill = if primary {
        Color32::from_gray((244. + 11. * hot) as u8)
    } else {
        GLASS
    };
    let fg = if primary { ACCENT_INK } else { TEXT };
    let p = ui.painter();
    p.rect_filled(rect, 22., fill);
    if !primary {
        p.rect_filled(rect, 22., Color32::from_white_alpha((25. * hot) as u8));
        p.rect_stroke(rect, 22., Stroke::new(1., RIM), StrokeKind::Inside);
    }
    if response.has_focus() {
        p.rect_stroke(
            rect.expand(3.),
            24.,
            Stroke::new(1., TEXT),
            StrokeKind::Inside,
        );
    }
    if text.is_empty() {
        draw_icon(p, r.center(), icon, fg);
    } else {
        let prefix = if icon == Icon::Empty { 0. } else { 28. };
        let line = single_line(
            p,
            text,
            FontId::new(14., heading()),
            fg,
            r.width() - prefix - 16.,
        );
        let start = r.center() - vec2((prefix + line.size().x) * 0.5, 0.);
        draw_icon(p, start + vec2(9., 0.), icon, fg);
        p.galley(start + vec2(prefix, -line.size().y * 0.5), line, fg);
    }
    let clicked = response.clicked();
    if text != label {
        response.on_hover_text(label);
    }
    clicked
}

// Fixed, pixel-aligned circles keep the edge and icon stationary throughout
// the hover animation. Paint one opaque surface instead of stacking fills.
fn dock_tool(ui: &Ui, rect: Rect, icon: Icon, label: &str, active: bool) -> bool {
    let response = hit(ui, rect, label, label);
    let p = ui.painter();
    let scale = p.pixels_per_point();
    let center = ((rect.center().to_vec2() * scale).round() / scale).to_pos2();
    let hover = ui.ctx().animate_bool_with_time(
        response.id.with("over"),
        response.hovered() || response.has_focus(),
        0.17,
    );
    let (base, over, down, ink) = if active {
        (ACCENT, Color32::WHITE, DIM, ACCENT_INK)
    } else {
        (PANEL, PANEL_ALT, ACCENT_BG, TEXT)
    };
    let fill = if response.is_pointer_button_down_on() {
        down
    } else {
        base.lerp_to_gamma(over, hover)
    };
    let rim = if response.has_focus() {
        TEXT
    } else if active {
        fill
    } else {
        BORDER.lerp_to_gamma(BORDER_BRIGHT, hover)
    };
    p.circle(center, 19.5, fill, Stroke::new(1., rim));
    draw_icon(p, center, icon, ink);
    if response.hovered() && !response.is_pointer_button_down_on() {
        let mut tip = egui::Tooltip::for_enabled(&response).gap(8.).width(108.);
        tip.popup = tip.popup.align(egui::RectAlign::TOP);
        tip.show(|ui| {
            ui.label(label);
        });
    }
    response.clicked()
}

fn recovery_buttons(card: Rect, compact: bool, alternative: bool) -> (Rect, Rect, Option<Rect>) {
    let gap = 10.;
    let width = if alternative { 330. } else { 244. };
    let height = if compact { 36. } else { 40. };
    let lower = card.center_bottom() - vec2(0., height * 0.5 + if compact { 12. } else { 18. });
    let primary = Rect::from_center_size(lower - vec2(0., height + gap), vec2(width, height));
    let row = Rect::from_center_size(lower, primary.size());
    if !alternative {
        return (primary, row, None);
    }
    let retry = row.with_max_x(row.center().x - gap * 0.5);
    let other = row.with_min_x(row.center().x + gap * 0.5);
    (primary, retry, Some(other))
}

fn single_line(
    p: &Painter,
    text: &str,
    font: FontId,
    color: Color32,
    width: f32,
) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap.max_width = width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    p.layout_job(job)
}

fn from_right(x: f32, y: f32, w: f32) -> Rect {
    Rect::from_center_size(pos2(x - w / 2., y), vec2(w, 40.))
}

fn page_start(total: usize, visible: usize, first: usize, selected: Option<usize>) -> usize {
    let mut start = first.min(total.saturating_sub(visible));
    if let Some(item) = selected.filter(|n| *n < total) {
        start = start.min(item).max((item + 1).saturating_sub(visible));
    }
    start
}

impl AsciiFyApp {
    fn toolbar(&mut self, ui: &mut Ui, r: Rect) {
        let y = r.top() + 40.;
        let mut x = r.right() - 28.;
        if self.draft.is_some() {
            let apply = if self.onboarding {
                "Создать обои"
            } else {
                "Применить"
            };
            let w = if self.onboarding { 142. } else { 122. };
            let enabled = self.draft_stamp.is_some() && self.preview_error.is_none();
            if ui
                .add_enabled_ui(enabled, |ui| {
                    pill(ui, from_right(x, y, w), Icon::Empty, apply, apply, true)
                })
                .inner
            {
                self.apply_draft();
            }
            x -= w + 10.;
        }
        if let Some(job) = &self.export {
            if pill(
                ui,
                from_right(x, y, 162.),
                Icon::Close,
                &format!("Отмена · {}", job.frames()),
                "Отменить экспорт",
                false,
            ) {
                job.cancel();
            }
            x -= 172.;
        } else if self.draft.is_some() && self.preview_error.is_none() {
            if pill(
                ui,
                from_right(x, y, 122.),
                Icon::Export,
                "Экспорт",
                "Экспорт",
                false,
            ) {
                self.cinema.export = true;
            }
            x -= 132.;
        }
        if pill(
            ui,
            from_right(x, y, 40.),
            Icon::Settings,
            "",
            "Настройки",
            self.settings_open,
        ) {
            self.settings_open ^= true;
            self.cinema.inspector = false;
        }
    }

    fn backdrop(&self, ui: &mut Ui, r: Rect, chrome: f32) {
        let aspect = self.preview_aspect();
        let size = vec2(
            r.width().min(r.height() * aspect),
            r.height().min(r.width() / aspect),
        );
        let image =
            Rect::from_center_size(r.center() - vec2(0., chrome * r.height() * 0.047), size);
        if let Some(texture) = &self.preview_texture {
            let t = self
                .cinema
                .fade_in
                .map_or(1., |start| (start.elapsed().as_secs_f32() / 0.22).min(1.));
            if t < 1. {
                ui.ctx().request_repaint();
            }
            egui::Image::new(texture)
                .tint(Color32::WHITE.gamma_multiply(ease(t)))
                .paint_at(ui, image);
        } else if self.preview_loading {
            ui.put(
                Rect::from_center_size(r.center(), Vec2::splat(28.)),
                egui::Spinner::new(),
            );
        }
        let p = ui.painter();
        if chrome > 0. {
            let black = |n: f32| (n * chrome) as u8;
            gradient(
                p,
                Rect::from_min_size(r.min, vec2(r.width(), r.height() * 0.23)),
                black(214.),
                0,
            );
            gradient(
                p,
                Rect::from_min_max(
                    pos2(r.left(), r.top() + r.height() * 0.43),
                    r.left_top() + vec2(r.width(), r.height() * 0.78),
                ),
                0,
                black(235.),
            );
            gradient(
                p,
                Rect::from_min_max(pos2(r.left(), r.top() + r.height() * 0.78), r.max),
                black(235.),
                black(254.),
            );
        }
    }

    fn caption(&mut self, ui: &Ui, r: Rect, dock_top: f32) {
        let Some(draft) = self.draft.as_ref() else {
            return;
        };
        let dirty = self
            .draft_profile_index
            .and_then(|i| self.settings.profiles.get(i))
            != Some(draft);
        let current = self.settings.active_profile.as_ref() == Some(&draft.id) && !dirty;
        let (status, color) = if self.preview_error.is_some() {
            ("Файл недоступен".into(), DANGER)
        } else if self.onboarding {
            ("Новый профиль".into(), DIM)
        } else if !current {
            ("Предпросмотр".into(), DIM)
        } else if self.service.manual_pause {
            ("На паузе".into(), WARNING)
        } else if let Some(worker) = self.service.status.as_ref().filter(|s| s.is_frozen()) {
            (
                format!("Автопауза · {}", localized_reasons(&worker.reasons)),
                WARNING,
            )
        } else {
            match self.service.phase() {
                ServicePhase::Running => ("На рабочем столе".into(), LIVE),
                ServicePhase::Starting => ("Запуск…".into(), DIM),
                ServicePhase::Retrying => ("Перезапуск…".into(), WARNING),
                ServicePhase::Error => ("Ошибка воспроизведения".into(), DANGER),
                ServicePhase::Stopped => ("Остановлено".into(), DIM),
            }
        };
        let x = r.left() + 36.;
        let compact_error = self.preview_error.is_some() && r.height() < 620.;
        let y = dock_top - 43.;
        let left = Rect::from_min_max(
            pos2(
                x,
                if compact_error {
                    y - 24.
                } else {
                    dock_top - CAPTION_HEIGHT
                },
            ),
            pos2(r.right() - 370., y + 21.),
        );
        let p = ui.painter().with_clip_rect(left);
        if compact_error {
            let name = single_line(
                &p,
                &draft.name,
                FontId::new(18., heading()),
                TEXT,
                left.width(),
            );
            p.galley(pos2(x, y - name.size().y * 0.5), name, TEXT);
        } else {
            p.circle_filled(pos2(x + 4., y - 76.), 3.5, color);
            let status_line = single_line(
                &p,
                &status,
                FontId::proportional(14.),
                DIM,
                left.width() - 18.,
            );
            p.galley(
                pos2(x + 17., y - 76. - status_line.size().y * 0.5),
                status_line,
                DIM,
            );
            let mut size = (r.width() * 0.037).clamp(31., 46.);
            let name = loop {
                let line = p.layout_no_wrap(draft.name.clone(), FontId::new(size, heading()), TEXT);
                if size <= 25. {
                    break single_line(
                        &p,
                        &draft.name,
                        FontId::new(25., heading()),
                        TEXT,
                        left.width(),
                    );
                }
                if line.size().x < left.width() {
                    break line;
                }
                size -= 3.;
            };
            p.galley(pos2(x - 1., y - 41. - name.size().y * 0.5), name, TEXT);
            let dims = self
                .cinema
                .size
                .map(|(w, h)| format!("   ·   {w} × {h}"))
                .unwrap_or_default();
            let line = format!(
                "{}{}   ·   {} колонок   ·   {} FPS",
                file_kind_short(&draft.source),
                dims,
                draft.style.columns,
                draft.target_fps
            );
            let meta = single_line(&p, &line, FontId::proportional(14.), DIM, left.width());
            p.galley(pos2(x, y + 3. - meta.size().y * 0.5), meta, DIM);
        }
        let mut right = r.right() - 36.;
        if pill(
            ui,
            from_right(right, y, 40.),
            Icon::Expand,
            "",
            "Развернуть превью",
            false,
        ) {
            self.cinema.stats = false;
            self.cinema.console = false;
            self.settings_open = false;
            self.cinema.focus = true;
            self.cinema.inspector = false;
        }
        right -= 50.;
        if pill(
            ui,
            from_right(right, y, 40.),
            Icon::More,
            "",
            "Действия с профилем",
            self.cinema.actions,
        ) {
            self.cinema.actions ^= true;
            self.cinema.inspector = false;
        }
        right -= 50.;
        if pill(
            ui,
            from_right(right, y, 146.),
            Icon::Tune,
            "Параметры",
            "Параметры",
            false,
        ) {
            self.cinema.inspector = !self.cinema.inspector;
        }
        right -= 156.;
        if self.service.phase() != ServicePhase::Stopped {
            let paused = self.service.manual_pause;
            let action = if paused {
                "Продолжить"
            } else {
                "Пауза"
            };
            if pill(
                ui,
                from_right(right, y, 40.),
                if paused { Icon::Play } else { Icon::Pause },
                "",
                &format!("{action} · {}", self.settings.hotkey),
                false,
            ) {
                self.toggle_manual_pause();
            }
        }
    }
    fn update_dock(&mut self, visible: usize) {
        if self.cinema.minimized || self.preview_suspended() || !self.window_visible {
            return;
        }
        let first = self.cinema.first;
        let page = &self.settings.profiles[first..first + visible];
        let loader = &mut self.cinema.thumbnails;
        if loader.job.as_ref().is_some_and(|job| job.is_finished())
            && let Some(job) = loader.job.take()
            && let Ok((profile, result)) = job.join()
            && page.contains(&profile)
        {
            let id = profile.id.clone();
            if let Some(image) = result {
                let texture =
                    self.ctx
                        .load_texture(format!("thumb-{id}"), image, TextureOptions::LINEAR);
                self.thumbnails.insert(id, (profile, texture));
            } else {
                loader.failed.insert(id);
            }
        }
        if loader.next.is_none_or(|instant| Instant::now() >= instant) {
            loader.next = Some(Instant::now() + Duration::from_secs(2));
            let keep = |id: &String| page.iter().any(|p| &p.id == id);
            self.thumbnails.retain(|id, _| keep(id));
            loader.checked.retain(|id, _| keep(id));
            loader.failed.retain(keep);
            for profile in page {
                let stamp = file_stamp(&profile.source);
                if loader
                    .checked
                    .insert(profile.id.clone(), stamp)
                    .is_some_and(|old| old != stamp)
                {
                    self.thumbnails.remove(&profile.id);
                    loader.failed.remove(&profile.id);
                }
            }
        }
        if loader.job.is_some() {
            return;
        }
        for (i, p) in page.iter().enumerate() {
            if self.draft_profile_index == Some(i + first)
                || loader.failed.contains(&p.id)
                || matches!(loader.checked.get(&p.id), Some(None))
                || self
                    .thumbnails
                    .get(&p.id)
                    .is_some_and(|(saved, _)| saved.source == p.source && saved.style == p.style)
            {
                continue;
            }
            let software = self.settings.software_decode;
            let profile = p.clone();
            let ctx = self.ctx.clone();
            loader.job = std::thread::Builder::new()
                .name("asciify-thumbnail".into())
                .spawn(move || {
                    let image = thumbnail(&profile, software).ok();
                    ctx.request_repaint();
                    (profile, image)
                })
                .ok();
            break;
        }
    }

    fn dock(&mut self, ui: &Ui, rect: Rect) {
        let total = self.settings.profiles.len();
        let visible = total.min(if rect.width() < 850. {
            2
        } else if rect.width() < 1030. {
            3
        } else {
            4
        });
        let paged = total > visible;
        let nav = if paged { 88. } else { 0. };
        let pad = 14.;
        let gap = 14.;
        let inner = rect.shrink(pad);
        let h = inner.height();
        let pitch = ((inner.width() - h - nav - 116.) / visible.max(1) as f32).min(274.);
        let width = pitch - gap;
        let p = ui.painter();
        p.rect_filled(rect, 24., Color32::from_rgba_premultiplied(29, 29, 32, 237));
        p.rect_stroke(rect, 24., Stroke::new(1., RIM), StrokeKind::Inside);
        let cy = rect.center().y;
        let mut x = inner.left();
        let selected = self.draft_profile_index;
        let follow = (self.cinema.last_index != selected)
            .then_some(selected)
            .flatten();
        self.cinema.last_index = selected;
        self.cinema.first = page_start(total, visible, self.cinema.first, follow);
        if paged {
            if pill(
                ui,
                from_right(x + 36., cy, 36.),
                Icon::Prev,
                "",
                "Предыдущие профили",
                false,
            ) {
                self.cinema.first = self.cinema.first.saturating_sub(visible);
            }
            x += 44.;
        }
        self.update_dock(visible);
        let mut choose = None;
        let mut action = None;
        for (slot, i) in (self.cinema.first..self.cinema.first + visible).enumerate() {
            let profile = &self.settings.profiles[i];
            let active = self.settings.active_profile.as_ref() == Some(&profile.id);
            let current = selected == Some(i);
            let target =
                Rect::from_min_size(pos2(x + pitch * slot as f32, inner.top()), vec2(width, h));
            let hit = hit(ui, target, &profile.id, &profile.name)
                .on_hover_text(profile.source.display().to_string());
            let over = ui.ctx().animate_bool_with_time(
                hit.id.with("hover"),
                hit.hovered() || hit.has_focus(),
                0.15,
            );
            let amount = ease(ui.ctx().animate_bool_with_time(
                hit.id.with("selected"),
                current,
                0.2,
            ));
            let tile =
                target
                    .translate(vec2(0., -2. * over))
                    .shrink(if hit.is_pointer_button_down_on() {
                        1.5
                    } else {
                        0.
                    });
            p.rect_filled(tile, 13., INPUT);
            let unavailable = self.cinema.thumbnails.failed.contains(&profile.id)
                || matches!(self.cinema.thumbnails.checked.get(&profile.id), Some(None));
            if unavailable {
                p.text(
                    tile.center() - vec2(0., 10.),
                    Align2::CENTER_CENTER,
                    "Нет файла",
                    FontId::proportional(14.),
                    DANGER,
                );
            } else if let Some((_, thumb)) = self
                .thumbnails
                .get(&profile.id)
                .filter(|(saved, _)| saved.source == profile.source && saved.style == profile.style)
            {
                let aspect = thumb.resolution_vec2().x / thumb.resolution_vec2().y;
                let crop = tile.aspect_ratio() / aspect;
                let uv = Rect::from_center_size(
                    pos2(0.5, 0.5),
                    vec2(crop.min(1.), crop.recip().min(1.)),
                );
                egui::Image::new(thumb)
                    .uv(uv)
                    .corner_radius(13.)
                    .paint_at(ui, tile);
            } else {
                p.text(
                    tile.center() - vec2(0., 10.),
                    Align2::CENTER_CENTER,
                    crate::export::extension(&profile.source).to_uppercase(),
                    FontId::new(15., heading()),
                    FAINT,
                );
            }
            gradient(
                p,
                Rect::from_min_max(
                    pos2(tile.left(), tile.center().y),
                    tile.right_bottom() - vec2(0., 5.),
                ),
                0,
                199,
            );
            p.rect_filled(tile, 13., Color32::from_white_alpha((18. * over) as u8));
            p.rect_stroke(tile, 13., Stroke::new(1., RIM), StrokeKind::Inside);
            if amount > 0. {
                p.rect_stroke(
                    tile.expand(4.),
                    16.,
                    Stroke::new(2., TEXT.gamma_multiply(amount)),
                    StrokeKind::Inside,
                );
            }
            if active {
                p.circle_filled(tile.min + vec2(13., 13.), 4., LIVE);
            }
            let label = single_line(
                p,
                &profile.name,
                FontId::new(13.5, heading()),
                TEXT,
                width - 18.,
            );
            p.galley(
                tile.center_bottom() - vec2(label.size().x * 0.5, 9. + label.size().y),
                label,
                TEXT,
            );
            if hit.clicked() && (!current || self.preview_error.is_some()) {
                choose = Some(i);
            }
            hit.context_menu(|ui| {
                for (j, text) in ["Переименовать", "Создать копию", "Удалить"]
                    .iter()
                    .enumerate()
                {
                    if ui
                        .add_sized([168., 32.], Button::new((*text, egui::Atom::grow())))
                        .clicked()
                    {
                        if !current {
                            choose = Some(i);
                        }
                        action = Some(j);
                        ui.close();
                    }
                }
            });
        }
        if let Some(i) = choose {
            self.select_profile(i);
        }
        match action {
            Some(0) => self.rename(),
            Some(1) => self.duplicate_current_draft(),
            Some(2) => self.cinema.delete = true,
            _ => {}
        }
        x += visible as f32 * pitch;
        if paged {
            if pill(
                ui,
                from_right(x + 36., cy, 36.),
                Icon::Next,
                "",
                "Следующие профили",
                false,
            ) {
                self.cinema.first = (self.cinema.first + visible).min(total - visible);
            }
            x += 44.;
        }
        let add = Rect::from_min_size(pos2(x, inner.top()), vec2(h, h));
        let b = hit(ui, add, "create", "Создать профиль").on_hover_text("Создать профиль");
        let hover = ui
            .ctx()
            .animate_bool_with_time(b.id, b.hovered() || b.has_focus(), 0.16);
        p.rect_filled(
            add,
            13.,
            Color32::from_white_alpha(if b.is_pointer_button_down_on() {
                44
            } else {
                12 + (hover * 14.) as u8
            }),
        );
        p.rect_stroke(add, 13., Stroke::new(1., RIM), StrokeKind::Inside);
        draw_icon(p, add.center(), Icon::Plus, TEXT);
        // Reject near misses from egui's interaction radius, keeping keyboard activation.
        if b.clicked()
            && (!b.clicked_by(egui::PointerButton::Primary)
                || b.interact_pointer_pos().is_some_and(|p| add.contains(p)))
        {
            self.choose_new_file();
        }
        if dock_tool(
            ui,
            from_right(inner.right() - 7., cy, 40.),
            Icon::Console,
            "Консоль",
            self.cinema.console,
        ) {
            self.cinema.console ^= true;
        }
        if dock_tool(
            ui,
            from_right(inner.right() - 57., cy, 40.),
            Icon::Stats,
            "Статистика",
            self.cinema.stats,
        ) {
            self.cinema.stats ^= true;
        }
    }

    fn rename(&mut self) {
        if let Some(d) = &self.draft {
            self.rename_text = d.name.clone();
            self.rename_open = true;
            self.rename_focus = true;
        }
    }

    fn inspector(&mut self, ui: &Ui, r: Rect) {
        let show = self.cinema.inspector && self.draft.is_some() && !self.cinema.focus;
        let t = fade(ui, "slide-inspector", show, 0.24);
        if t <= 0. {
            return;
        }
        let size = vec2(358., r.height() - 32.);
        let origin = pos2(
            r.right() - 16. - size.x + (1. - t) * (size.x + 16.),
            r.top() + 16.,
        );
        let response = egui::Area::new(Id::unique("cinema-inspector"))
            .fixed_pos(origin)
            .default_size(size)
            .constrain(false)
            .movable(false)
            .fade_in(false)
            .show(ui.ctx(), |ui| {
                ui.set_clip_rect(r);
                ui.set_opacity(t);
                ui.set_min_size(size);
                ui.set_max_size(size);
                if !show {
                    ui.disable();
                }
                self.ui_right(ui);
            })
            .response;
        if show
            && t >= 1.
            && response.clicked_elsewhere()
            && !egui::Popup::is_any_open(ui.ctx())
            && ui.input(|i| i.pointer.interact_pos().is_some_and(|p| p.x < origin.x))
        {
            self.cinema.inspector = false;
        }
    }

    fn profile_menu(&mut self, ctx: &egui::Context, was_open: bool) {
        let mut open = self.cinema.actions;
        let mut command = None;
        let bottom = (ctx.content_rect().height() * 0.16).clamp(104., 144.) + 26.;
        let height = (ctx.content_rect().height() - bottom - 44.).clamp(220., 460.);
        let menu = sheet(
            ctx,
            "Профиль",
            &mut open,
            [306., height],
            (Align2::RIGHT_BOTTOM, vec2(-20., -bottom)),
            |ui| {
                if let Some(d) = &self.draft {
                    let inset = ui.spacing().button_padding.x + 1.;
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width(), 22.),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.add_space(inset);
                            ui.add(
                                egui::Label::new(RichText::new(&d.name).color(DIM))
                                    .halign(Align::LEFT)
                                    .truncate(),
                            )
                            .on_hover_text(d.source.display().to_string());
                        },
                    );
                }
                let labels = [
                    "Заменить файл…",
                    "Переименовать",
                    "Создать копию",
                    "Сохранить как новый профиль",
                    "Сбросить изменения",
                    "Статистика",
                    "Консоль",
                    "Удалить профиль",
                ];
                for (i, name) in labels.into_iter().enumerate() {
                    if i == 5 || i == 7 {
                        divider(ui, 6.);
                    }
                    let text = RichText::new(name)
                        .font(FontId::new(13.5, heading()))
                        .color(if i == 7 { DANGER } else { TEXT });
                    let active = (i == 5 && self.cinema.stats) || (i == 6 && self.cinema.console);
                    if ui
                        .add_sized(
                            [ui.available_width(), 34.],
                            Button::selectable(active, (text, egui::Atom::grow())),
                        )
                        .clicked()
                    {
                        command = Some(i);
                    }
                }
            },
        );
        let outside = was_open && menu.is_some_and(|m| m.clicked_elsewhere());
        self.cinema.actions = open && command.is_none() && !outside;
        match command {
            Some(0) => self.choose_replace_file(),
            Some(1) => self.rename(),
            Some(2) => self.duplicate_current_draft(),
            Some(3) => self.save_draft_as_new(),
            Some(4) => self.reset_draft(),
            Some(5) => self.cinema.stats ^= true,
            Some(6) => self.cinema.console ^= true,
            Some(7) => self.cinema.delete = true,
            _ => {}
        }
    }

    fn sheets(&mut self, ctx: &egui::Context, menu_was_open: bool) {
        self.profile_menu(ctx, menu_was_open);
        let mut open = self.cinema.stats;
        tool_window(ctx, "Статистика", &mut open, [424., 380.])
            .vscroll(true)
            .show(ctx, |ui| {
                self.statistics(ui);
                if let Some(error) = &self.service.last_error {
                    ui.colored_label(DANGER, error);
                }
                if let Some(d) = &self.draft {
                    divider(ui, 8.);
                    ui.label(RichText::new(format!("Превью до {} FPS", preview_fps(d))).color(DIM));
                }
            });
        self.cinema.stats = open;
        crate::console::show(ctx, &mut self.cinema.console);

        let mut cancel = false;
        let mut delete = false;
        let close = dialog(ctx, "delete-profile", self.cinema.delete, |ui| {
            ui.heading("Удалить профиль?");
            if let Some(draft) = &self.draft {
                ui.add(egui::Label::new(&draft.name).truncate());
            }
            ui.label(RichText::new("Исходный файл останется на диске.").color(DIM));
            (cancel, delete) = dialog_actions(ui, danger_button("Удалить"), true);
        });
        if close || cancel || delete {
            self.cinema.delete = false;
        }
        if delete {
            self.delete_selected_profile();
        }

        let mut cancel = false;
        let mut save = false;
        let close = dialog(ctx, "export-sheet", self.cinema.export, |ui| {
            let Some(draft) = &self.draft else { return };
            let ext = crate::export::extension(&draft.source);
            ui.heading(format!("Экспорт {}", ext.to_uppercase()));
            ui.add_space(6.);
            let width = ui.available_width();
            let height = (ctx.content_rect().height() - 254.).clamp(80., 204.);
            let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
            ui.painter().rect_filled(rect, 12., INPUT);
            if let Some(t) = &self.preview_texture {
                let w = width.min(height * self.preview_aspect());
                let image =
                    Rect::from_center_size(rect.center(), vec2(w, w / self.preview_aspect()));
                egui::Image::new(t).corner_radius(12.).paint_at(ui, image);
            }
            let name = format!("{}-ASCII.{ext}", file_stem_name(&draft.source));
            ui.add(egui::Label::new(&name).truncate())
                .on_hover_text(name);
            if let Ok((w, h)) = asciify_win::primary_display_size() {
                ui.label(RichText::new(format!("Размер экрана    {w} × {h}")).color(DIM));
            }
            ui.label(
                RichText::new("Без звука и интерактивных эффектов")
                    .color(FAINT)
                    .size(13.),
            );
            (cancel, save) = dialog_actions(
                ui,
                primary_button("Сохранить…"),
                self.preview_error.is_none() && self.draft_stamp.is_some(),
            );
        });
        if close || cancel || save {
            self.cinema.export = false;
        }
        if save {
            self.export_file();
        }
    }

    fn empty_state(&mut self, ui: &Ui, r: Rect) {
        let c = r.center();
        let p = ui.painter();
        let error = self.preview_error.is_some();

        let compact = error && r.height() < 620.;
        let center = if error {
            let dock = (r.height() * 0.16).clamp(104., 144.) + 26.;
            let above_caption = r.bottom() - dock - if compact { 68. } else { 140. };
            pos2(c.x, (r.top() + 64. + above_caption) * 0.5)
        } else {
            c
        };
        let box_rect =
            Rect::from_center_size(center, vec2(520., if compact { 174. } else { 302. }));
        p.rect_filled(box_rect, 26., GLASS);
        p.rect_stroke(box_rect, 26., Stroke::new(1., RIM), StrokeKind::Inside);
        if !compact {
            egui::Image::new(&self.logo).paint_at(
                ui,
                Rect::from_center_size(center - vec2(0., 91.), Vec2::splat(62.)),
            );
        }
        let title = if error {
            "Источник недоступен"
        } else {
            "Новые ASCII-обои"
        };
        p.text(
            center - vec2(0., if compact { 54. } else { 28. }),
            Align2::CENTER_CENTER,
            title,
            FontId::new(29., heading()),
            TEXT,
        );
        let detail = if let Some(error) = &self.preview_error {
            truncate(error, 57)
        } else {
            "Перетащите фото, GIF или видео H.264 в это окно".into()
        };
        let line = single_line(p, &detail, FontId::proportional(14.), DIM, 480.);
        p.galley(
            center
                - vec2(
                    line.size().x * 0.5,
                    line.size().y * 0.5 + if compact { 22. } else { -14. },
                ),
            line,
            DIM,
        );
        if error {
            let (choose, retry, other) = recovery_buttons(
                box_rect,
                compact,
                self.alternative_profile_index().is_some(),
            );
            if pill(
                ui,
                choose,
                Icon::Empty,
                "Указать новый файл…",
                "Указать новый файл…",
                true,
            ) {
                self.choose_replace_file();
            }
            if pill(ui, retry, Icon::Empty, "Повторить", "Повторить", false) {
                self.reset_preview_for_new_draft();
                self.mark_preview_dirty(true);
            }
            if let Some(other) = other
                && pill(
                    ui,
                    other,
                    Icon::Empty,
                    "Другой профиль",
                    "Другой профиль",
                    false,
                )
            {
                self.select_alternative_profile();
            }
        } else {
            if pill(
                ui,
                Rect::from_center_size(center + vec2(0., 76.), vec2(198., 42.)),
                Icon::Plus,
                "Выбрать файл…",
                "Выбрать файл…",
                true,
            ) {
                self.choose_new_file();
            }
            if !self.settings.profiles.is_empty()
                && pill(
                    ui,
                    Rect::from_center_size(center + vec2(0., 119.), vec2(130., 32.)),
                    Icon::Empty,
                    "Отмена",
                    "Отмена",
                    false,
                )
            {
                self.discard_new_profile();
            }
        }
    }

    pub(super) fn render_cinema(&mut self, ui: &mut Ui) {
        let r = ui.max_rect();
        let ctx = ui.ctx().clone();
        let menu_was_open = self.cinema.actions;
        // Nested pickers and modals handle Escape themselves.
        if !self.cinema.export
            && !self.cinema.delete
            && !self.rename_open
            && !egui::Popup::is_any_open(&ctx)
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            let top = ctx.top_layer_id().map(|l| l.id);
            let windows = [
                ("Профиль", &mut self.cinema.actions),
                ("Настройки", &mut self.settings_open),
                ("Консоль", &mut self.cinema.console),
                ("Статистика", &mut self.cinema.stats),
                ("cinema-inspector", &mut self.cinema.inspector),
            ];
            let selected = windows
                .iter()
                .position(|(name, open)| **open && top == Some(Id::unique(name)))
                .or_else(|| windows.iter().position(|(_, open)| **open));
            if let Some(index) = selected {
                *windows[index].1 = false;
            } else {
                self.cinema.focus = false;
            }
        }
        let chrome = fade(ui, "cinema-chrome", !self.cinema.focus, 0.22);
        let dock = Rect::from_min_max(
            pos2(
                r.left() + 30.,
                r.bottom() - (r.height() * 0.16).clamp(104., 144.) - 26.,
            ),
            r.right_bottom() - vec2(30., 26.),
        );
        self.backdrop(ui, r, chrome);
        if self.cinema.focus
            && pill(
                ui,
                from_right(r.right() - 24., r.top() + 38., 40.),
                Icon::Close,
                "",
                "Вернуться к редактированию",
                false,
            )
        {
            self.cinema.focus = false;
        }
        if chrome > 0. {
            let mut controls = ui.new_child(egui::UiBuilder::new().max_rect(r));
            let ui = &mut controls;
            ui.set_opacity(chrome);
            if self.cinema.focus {
                ui.disable();
            }
            self.toolbar(ui, r);
            if self.draft.is_none() || self.preview_error.is_some() {
                self.empty_state(ui, r);
            }
            if self.draft.is_some() {
                self.caption(ui, r, dock.top());
                if self.onboarding {
                    let y = dock.center().y;
                    if pill(
                        ui,
                        from_right(r.left() + 187., y, 150.),
                        Icon::Prev,
                        "Назад",
                        "Назад",
                        false,
                    ) {
                        self.onboarding_step = 1;
                        self.draft = None;
                        self.reset_preview_for_new_draft();
                        self.cinema.dismiss();
                    }
                    if !self.settings.profiles.is_empty()
                        && pill(
                            ui,
                            from_right(r.right() - 34., y, 116.),
                            Icon::Empty,
                            "Отмена",
                            "Отмена",
                            false,
                        )
                    {
                        self.discard_new_profile();
                    }
                } else {
                    self.dock(ui, dock);
                }
            }
        }
        self.inspector(ui, r);
        self.sheets(&ctx, menu_was_open);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tools_toggle_and_escape_closes_only_the_top_layer() {
        let ctx = egui::Context::default();
        let mut settings = AppSettings::default();
        for n in 0..6 {
            settings
                .profiles
                .push(new_profile_from_path(PathBuf::from(format!(
                    "Тест {n}.png"
                ))));
        }
        let mut app =
            AsciiFyApp::initial_state(ctx.clone(), settings, false, ShowEvent::create().unwrap());
        app.cinema.minimized = true; // no thumbnail IO
        let mut time = 0.;
        let mut frame = |app: &mut AsciiFyApp, events| {
            time += 0.1;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(760., 460.))),
                time: Some(time),
                events,
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| app.render_cinema(ui));
        };
        let mut click = |app: &mut AsciiFyApp, x| {
            let pos = pos2(x, 382.);
            for _ in 0..4 {
                frame(app, vec![egui::Event::PointerMoved(pos)]);
            }
            for pressed in [true, false] {
                frame(
                    app,
                    vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    }],
                );
            }
        };
        for x in [639., 689.] {
            click(&mut app, x);
            assert_eq!(app.cinema.stats, x == 639.);
            assert_eq!(app.cinema.console, x == 689.);
            click(&mut app, x);
            assert!(!app.cinema.stats && !app.cinema.console);
        }
        click(&mut app, 639.);
        click(&mut app, 689.);
        for _ in 0..5 {
            frame(&mut app, vec![]);
        }
        assert!(app.cinema.stats && app.cinema.console);
        frame(
            &mut app,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }],
        );
        assert!(app.cinema.stats && !app.cinema.console);
    }

    #[test]
    fn caption_and_preview_ignore_pointer_gestures() {
        let ctx = egui::Context::default();
        let mut settings = AppSettings::default();
        let mut profile = new_profile_from_path(PathBuf::from("Проверка.png"));
        profile.style.zoom = 175;
        profile.style.offset_x = 20;
        profile.style.offset_y = -15;
        settings.profiles.push(profile);
        let mut app =
            AsciiFyApp::initial_state(ctx.clone(), settings, false, ShowEvent::create().unwrap());
        app.preview_texture = Some(app.logo.clone());
        app.cinema.minimized = true; // No thumbnail IO in layout tests.
        let mut time = 0.;
        let mut frame = |app: &mut AsciiFyApp, events| {
            time += 0.03;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100., 760.))),
                time: Some(time),
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |ui| app.render_cinema(ui))
                .platform_output
                .cursor_icon
        };
        frame(&mut app, vec![]);
        for x in [65., 420., 680.] {
            assert_eq!(
                frame(&mut app, vec![egui::Event::PointerMoved(pos2(x, 525.))]),
                egui::CursorIcon::Default
            );
        }
        assert_eq!(
            frame(&mut app, vec![egui::Event::PointerMoved(pos2(365., 673.))]),
            egui::CursorIcon::PointingHand
        );
        let pos = pos2(535., 282.);
        assert_eq!(
            frame(&mut app, vec![egui::Event::PointerMoved(pos)]),
            egui::CursorIcon::Default
        );
        for source in [
            egui::MouseWheelSource::Wheel,
            egui::MouseWheelSource::Trackpad,
        ] {
            frame(
                &mut app,
                vec![egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0., 120.),
                    phase: egui::TouchPhase::Move,
                    source,
                    modifiers: Default::default(),
                }],
            );
            assert_eq!(app.draft.as_ref().unwrap().style.zoom, 175);
        }
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let end = pos + vec2(100., 50.);
        for focus in [false, true] {
            app.cinema.focus = focus;
            for event in [
                egui::Event::PointerMoved(pos),
                button(pos, true),
                button(pos, false),
                button(pos, true),
                button(pos, false),
                button(pos, true),
                egui::Event::PointerMoved(end),
                button(end, false),
            ] {
                assert_eq!(frame(&mut app, vec![event]), egui::CursorIcon::Default);
                let style = &app.draft.as_ref().unwrap().style;
                assert_eq!((style.zoom, style.offset_x, style.offset_y), (175, 20, -15));
            }
        }
    }

    #[test]
    fn profile_menu_aligns_heading_name_and_actions_to_the_left() {
        let ctx = egui::Context::default();
        let mut settings = AppSettings::default();
        settings
            .profiles
            .push(new_profile_from_path(PathBuf::from("Проверка.png")));
        let mut app =
            AsciiFyApp::initial_state(ctx.clone(), settings, false, ShowEvent::create().unwrap());
        app.cinema.actions = true;
        for scale in [1., 1.25, 1.5, 2.] {
            for i in 0..6 {
                let mut input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100., 760.))),
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(scale);
                let out = ctx.run_ui(input, |ui| app.profile_menu(ui.ctx(), true));
                if i < 5 {
                    continue;
                }
                let menu = egui::AreaState::load(&ctx, Id::unique("Профиль"))
                    .unwrap()
                    .rect();
                let mut count = 0;
                for clipped in out.shapes {
                    if let egui::Shape::Text(t) = clipped.shape {
                        let rect = t.galley.rect.translate(t.pos.to_vec2());
                        let pad = rect.left() - menu.left();
                        assert!(
                            (pad - 29.).abs() < 2.,
                            "{}: {pad}, {menu:?}, {rect:?}",
                            t.galley.text()
                        );
                        assert!(
                            clipped.clip_rect.contains_rect(rect),
                            "{} {rect:?} in {:?}",
                            t.galley.text(),
                            clipped.clip_rect
                        );
                        count += 1;
                    }
                }
                assert_eq!(count, 10);
            }
        }
    }

    #[test]
    fn hovering_dock_tools_changes_only_the_color_of_each_disc() {
        let ctx = egui::Context::default();
        install_style(&ctx);
        for (icon, label) in [(Icon::Stats, "Статистика"), (Icon::Console, "Консоль")]
        {
            let rect = Rect::from_center_size(pos2(140.3, 112.8), Vec2::splat(40.));
            let mut disc = None;
            let mut initial_fill = None;
            for step in 0..12 {
                let pos = if step < 3 { Pos2::ZERO } else { rect.center() };
                let input = egui::RawInput {
                    time: Some((step + if icon == Icon::Console { 15 } else { 0 }) as f64 * 0.04),
                    events: vec![egui::Event::PointerMoved(pos)],
                    ..Default::default()
                };
                let out = ctx.run_ui(input, |ui| {
                    dock_tool(ui, rect, icon, label, false);
                });
                let mut circles = out.shapes.iter().filter_map(|s| match &s.shape {
                    egui::Shape::Circle(c) => Some(c),
                    _ => None,
                });
                let circle = circles.next().unwrap();
                assert!(circles.next().is_none());
                let geometry = (circle.center, circle.radius);
                assert_eq!(*disc.get_or_insert(geometry), geometry);
                let fill = *initial_fill.get_or_insert(circle.fill);
                if step == 11 {
                    assert_ne!(fill, circle.fill);
                }
            }
        }
    }

    #[test]
    fn recovery_rows_share_center_and_edges() {
        for compact in [false, true] {
            let card = Rect::from_center_size(
                pos2(421.5, 253.25),
                vec2(520., if compact { 174. } else { 302. }),
            );
            for alternative in [false, true] {
                let (choose, retry, other) = recovery_buttons(card, compact, alternative);
                let row = other.map_or(retry, |r| retry.union(r));
                assert_eq!(choose.x_range(), row.x_range());
                assert_eq!(row.center().x, card.center().x);
                assert!(card.contains_rect(choose.union(row)));
                assert_eq!(row.top() - choose.bottom(), 10.);
                if let Some(r) = other {
                    assert_eq!(retry.size(), r.size());
                    assert_eq!(r.left() - retry.right(), 10.);
                }
            }
        }
    }

    #[test]
    fn dock_follows_selection_after_creation_and_deletion() {
        assert_eq!(page_start(0, 0, 3, None), 0);
        assert_eq!(page_start(9, 4, 0, Some(8)), 5);
        assert_eq!(page_start(8, 4, 5, None), 4);
        assert_eq!(page_start(8, 4, 4, Some(1)), 1);
        assert_eq!(page_start(3, 3, 4, Some(2)), 0);
    }
}

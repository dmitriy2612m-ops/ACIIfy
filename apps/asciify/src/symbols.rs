use asciify_core::{AsciiStyle, GlyphSet, Ramp, SymbolSettings};
use eframe::egui;
use std::sync::LazyLock;

const RAMPS: [(Ramp, &str); 9] = [
    (Ramp::Classic, "Классика"),
    (Ramp::Detailed, "Детальный"),
    (Ramp::Binary, "Двоичный"),
    (Ramp::Minimal, "Минимализм"),
    (Ramp::Matrix, "Матрица"),
    (Ramp::Shades, "Оттенки блоков"),
    (Ramp::Geometric, "Геометрия"),
    (Ramp::Dots, "Точки"),
    (Ramp::Custom, "Свой набор"),
];

fn percent(ui: &mut egui::Ui, label: &str, value: &mut u8) {
    ui.label(label);
    ui.spacing_mut().slider_width = (ui.available_width() - 62.).max(60.);
    ui.add(
        egui::Slider::new(value, 0..=100)
            .suffix("%")
            .trailing_fill(true),
    );
}

fn ramp_picker(ui: &mut egui::Ui, s: &mut SymbolSettings) {
    let selected = RAMPS
        .iter()
        .find(|r| r.0 == s.ramp)
        .map_or("Набор", |r| r.1);
    egui::ComboBox::from_id_salt("symbol-ramp")
        .width(ui.available_width())
        .selected_text(selected)
        .show_ui(ui, |ui| {
            for (id, label) in RAMPS {
                ui.selectable_value(&mut s.ramp, id, label);
            }
        });
    if s.ramp == Ramp::Custom {
        ui.add(
            egui::TextEdit::singleline(&mut s.custom)
                .char_limit(128)
                .hint_text("От редких штрихов к плотным")
                .desired_width(ui.available_width()),
        );
        s.custom.retain(|c| !c.is_control());
        if s.custom.trim().is_empty() || s.custom.chars().count() < 2 {
            ui.colored_label(
                egui::Color32::LIGHT_RED,
                "Введите 2–128 символов. Пробел тоже учитывается.",
            );
        }
        ui.checkbox(&mut s.auto_sort, "Сортировать по плотности")
            .on_hover_text("Сравнить площадь штрихов. Исходная строка сохранится.");
    }
}

fn font_picker(ui: &mut egui::Ui, font: &mut String) {
    static FONTS: LazyLock<Vec<String>> = LazyLock::new(asciify_render::installed_fonts);
    let embedded = "Встроенный шрифт";
    egui::ComboBox::from_id_salt("font-file")
        .width(ui.available_width())
        .selected_text(if font.is_empty() {
            embedded
        } else {
            font.as_str()
        })
        .show_ui(ui, |ui| {
            ui.selectable_value(font, String::new(), embedded);
            for name in FONTS.iter() {
                if ui.selectable_label(font == name, name.as_str()).clicked() {
                    font.clone_from(name);
                }
            }
        });
    if !font.is_empty() && !FONTS.contains(font) {
        ui.label("Шрифт недоступен. Используется встроенный.");
    }
}

pub fn show(ui: &mut egui::Ui, style: &mut AsciiStyle) {
    let ascii = style.glyph_set == GlyphSet::Ascii;
    let s = &mut style.symbols;
    if ascii {
        ramp_picker(ui, s);
    }
    egui::CollapsingHeader::new("Шрифт и интервалы")
        .id_salt("font-options")
        .show(ui, |ui| {
            font_picker(ui, &mut s.font);
            ui.checkbox(&mut s.bold, "Жирный");
            ui.checkbox(&mut s.invert, "Инверсия яркости");
            percent(ui, "Межсимвольный интервал", &mut s.tracking);
            percent(ui, "Межстрочный интервал", &mut s.leading);
            if ascii {
                percent(ui, "Случайная вариация", &mut s.variation);
            }
            if ui.button("Сбросить настройки знаков").clicked() {
                *s = Default::default();
            }
        });
}

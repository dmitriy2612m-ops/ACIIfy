use eframe::egui::{self, Color32, RichText};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::time::{Duration, Instant};

#[derive(Default, Clone)]
struct Console {
    filter: usize,
    cleared: u64,
    length: u64,
    last_check: Option<Instant>,
    lines: Vec<(usize, String)>,
}

fn level(line: &str) -> usize {
    let line = line.to_lowercase();
    if ["error:", "failed", "panic", "ошиб", "не удалось"]
        .iter()
        .any(|s| line.contains(s))
    {
        3
    } else if ["warn", "предупреж", "fallback", "повторный запуск"]
        .iter()
        .any(|s| line.contains(s))
    {
        2
    } else {
        1
    }
}

impl Console {
    fn refresh(&mut self) -> std::io::Result<()> {
        if self
            .last_check
            .is_some_and(|t| t.elapsed() < Duration::from_millis(400))
        {
            return Ok(());
        }
        self.last_check = Some(Instant::now());
        let mut file = File::open(crate::logging::log_path())?;
        let length = file.metadata()?.len();
        if self.length == length {
            return Ok(());
        }
        if length < self.length {
            self.cleared = 0;
        }
        let start = length.saturating_sub(65536).max(self.cleared);
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        file.take(length - start).read_to_end(&mut bytes)?;
        let text = String::from_utf8_lossy(&bytes);
        let text = if start > self.cleared {
            text.split_once('\n').map_or("", |(_, tail)| tail)
        } else {
            &text
        };
        self.lines = text
            .lines()
            .rev()
            .take(300)
            .map(|s| (level(s), s.to_owned()))
            .collect();
        self.lines.reverse();
        self.length = length;
        Ok(())
    }
}

pub fn show(ctx: &egui::Context, open: &mut bool) {
    crate::gui::tool_window(ctx, "Консоль", open, [788., 380.]).show(ctx, |ui| {
        let id = egui::Id::unique("log-tail");
        let mut state = ctx
            .data_mut(|d| d.remove_temp::<Console>(id))
            .unwrap_or_default();
        let _ = state.refresh();
        ui.horizontal_wrapped(|ui| {
            for (i, title) in ["Все", "События", "Предупреждения", "Ошибки"]
                .iter()
                .enumerate()
            {
                ui.selectable_value(&mut state.filter, i, *title);
            }
            if ui.button("Копировать").clicked() {
                ui.ctx().copy_text(
                    state
                        .lines
                        .iter()
                        .filter(|(l, _)| state.filter == 0 || state.filter == *l)
                        .map(|(_, s)| s.as_str())
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            }
            if ui
                .button("Очистить")
                .on_hover_text("Скрыть старые записи. Файл журнала сохранится.")
                .clicked()
            {
                state.cleared = state.length;
                state.lines.clear();
            }
        });
        ui.separator();
        let lines: Vec<_> = state
            .lines
            .iter()
            .filter(|(lvl, _)| state.filter == 0 || state.filter == *lvl)
            .collect();
        let row = ui.fonts_mut(|f| f.row_height(&egui::FontId::monospace(12.)));
        egui::ScrollArea::both()
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show_rows(ui, row, lines.len(), |ui, range| {
                for &(lvl, line) in &lines[range] {
                    let color = match lvl {
                        3 => Color32::from_rgb(255, 115, 115),
                        2 => Color32::from_rgb(245, 199, 106),
                        _ => Color32::from_rgb(204, 204, 212),
                    };
                    ui.add(
                        egui::Label::new(RichText::new(line).monospace().size(12.).color(color))
                            .extend(),
                    );
                }
            });
        ctx.data_mut(|d| d.insert_temp(id, state));
    });
}

#[test]
fn log_levels() {
    assert_eq!(level("GUI: ошибка открытия"), 3);
    assert_eq!(level("[worker] WARN: fallback"), 2);
    assert_eq!(level("[worker] PAUSED reasons=fullscreen"), 1);
}

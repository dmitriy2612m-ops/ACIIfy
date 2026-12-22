use crate::fonts::Fonts;
use anyhow::{Context, Result, bail};
use asciify_core::{AsciiStyle, GlyphSet, glyph_chars};
const MAX_ATLAS_DIMENSION: u32 = 8192;

pub struct GridLayout {
    pub glyph_set: GlyphSet,
    pub columns: u32,
    pub rows: u32,
    pub cell_width: f32,
    pub cell_height: f32,
    pub font_px: f32,
    pub atlas_width: u32,
    pub atlas_height: u32,
    pub atlas_slot: [f32; 2],
    pub atlas_columns: u32,
    pub glyph_count: u32,
    pub atlas_pixels: Vec<u8>,
}

impl GridLayout {
    pub fn build(width: u32, height: u32, style: &AsciiStyle) -> Result<Self> {
        style.validate()?;
        if width == 0 || height == 0 {
            bail!("display dimensions must be non-zero");
        }
        let symbols = &style.symbols;
        let mut chars = if style.glyph_set == GlyphSet::Ascii {
            symbols.chars().chars().collect()
        } else {
            glyph_chars(style.glyph_set)
        };
        if chars.is_empty() {
            bail!("glyph set is empty");
        }

        let fonts = Fonts::new(&symbols.font, style.glyph_set == GlyphSet::Braille, &chars);
        let scale = if style.glyph_set == GlyphSet::Blocks {
            1.66
        } else {
            1.33
        };
        if style.glyph_set == GlyphSet::Ascii {
            if let Some(ch) = chars
                .iter()
                .find(|&&ch| fonts.for_char(ch).lookup_glyph_index(ch) == 0)
            {
                bail!("Нет символа «{ch}» в шрифте. Выберите другой шрифт или набор.");
            }
            if symbols.ramp == asciify_core::Ramp::Custom && symbols.auto_sort {
                // Use a fixed reference size so the preview and desktop agree.
                chars.sort_by_cached_key(|&ch| {
                    fonts
                        .for_char(ch)
                        .rasterize(ch, 48.)
                        .1
                        .into_iter()
                        .map(u32::from)
                        .sum::<u32>()
                });
            }
        }
        let columns = style.columns as f32;
        let cell_width = width as f32 / columns;
        let original_px = cell_width * scale;
        let font_px = original_px / (1. + f32::from(symbols.tracking) / 100.);
        let line = fonts
            .primary
            .horizontal_line_metrics(original_px)
            .context("selected font has no horizontal line metrics")?;
        let line_height =
            line.new_line_size.max(cell_width * 0.5) * (1. + f32::from(symbols.leading) / 100.);
        let rows = ((height as f32) / line_height).floor().max(1.0) as u32;
        let cell_height = height as f32 / rows as f32;
        let slot_width = cell_width.ceil() as u32;
        let slot_height = cell_height.ceil() as u32;
        if slot_width == 0 || slot_height == 0 {
            bail!("computed glyph cell has zero size");
        }

        let max_columns = (MAX_ATLAS_DIMENSION / slot_width).max(1) as usize;
        let atlas_columns = chars.len().min(max_columns);
        let atlas_rows = chars.len().div_ceil(atlas_columns) as u32;
        let atlas_width = atlas_columns as u32 * slot_width;
        let atlas_height = atlas_rows * slot_height;
        if atlas_width > MAX_ATLAS_DIMENSION || atlas_height > MAX_ATLAS_DIMENSION {
            bail!(
                "glyph atlas {atlas_width}x{atlas_height} exceeds the 8192 px texture limit; reduce columns"
            );
        }

        let mut atlas_pixels = vec![0u8; (atlas_width * atlas_height) as usize];
        for (index, &ch) in chars.iter().enumerate() {
            let font = fonts.for_char(ch);
            let px = if !symbols.font.is_empty() || !std::ptr::eq(font, fonts.primary.as_ref()) {
                let metrics = font.metrics(ch, 48.);
                font_px.min(cell_width * 48. / metrics.advance_width.max(1.))
            } else {
                font_px
            };
            let glyph_line = font.horizontal_line_metrics(px).unwrap_or(line);
            let baseline =
                (glyph_line.ascent + (line_height - glyph_line.new_line_size) * 0.5).round();
            let (metrics, bitmap) = font.rasterize(ch, px);
            let atlas_col = (index % atlas_columns) as u32;
            let atlas_row = (index / atlas_columns) as u32;
            let slot_x = (atlas_col * slot_width) as i32;
            let slot_y = (atlas_row * slot_height) as i32;
            let pen_x = (slot_width as f32 - metrics.advance_width) * 0.5;
            let dst_x = slot_x + (pen_x + metrics.xmin as f32).round() as i32;
            let dst_y =
                slot_y + (baseline - (metrics.ymin + metrics.height as i32) as f32).round() as i32;
            for gy in 0..metrics.height as i32 {
                for gx in 0..metrics.width as i32 {
                    let dx = dst_x + gx;
                    let dy = dst_y + gy;
                    if dx < slot_x
                        || dy < slot_y
                        || dx >= slot_x + slot_width as i32
                        || dy >= slot_y + slot_height as i32
                        || dx < 0
                        || dy < 0
                        || dx >= atlas_width as i32
                        || dy >= atlas_height as i32
                    {
                        continue;
                    }
                    let coverage = bitmap[(gy as usize) * metrics.width + gx as usize];
                    if coverage > 0 {
                        let dest = (dy as u32 * atlas_width + dx as u32) as usize;
                        atlas_pixels[dest] = atlas_pixels[dest].max(coverage);
                        if symbols.bold && dx + 1 < slot_x + slot_width as i32 {
                            atlas_pixels[dest + 1] = atlas_pixels[dest + 1].max(coverage);
                        }
                    }
                }
            }
        }

        Ok(Self {
            glyph_set: style.glyph_set,
            columns: style.columns as u32,
            rows,
            cell_width,
            cell_height,
            font_px,
            atlas_width,
            atlas_height,
            atlas_slot: [slot_width as f32, slot_height as f32],
            atlas_columns: atlas_columns as u32,
            glyph_count: chars.len() as u32,
            atlas_pixels,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use asciify_core::{AsciiStyle, Ramp};

    #[test]
    fn custom_sorted_by_ink_and_spacing_changes_rows() {
        let mut style = AsciiStyle::default();
        style.symbols.ramp = Ramp::Custom;
        style.symbols.custom = "Ж .".into();
        let normal = GridLayout::build(1920, 1080, &style).unwrap();
        let ink = |layout: &GridLayout, index: usize| {
            let slot = layout.atlas_slot[0] as usize;
            layout
                .atlas_pixels
                .chunks_exact(layout.atlas_width as usize)
                .flat_map(|row| &row[index * slot..(index + 1) * slot])
                .map(|&v| u32::from(v))
                .sum::<u32>()
        };
        assert_eq!(ink(&normal, 0), 0);
        assert!(ink(&normal, 2) > ink(&normal, 1));
        style.symbols.bold = true;
        let bold = GridLayout::build(1920, 1080, &style).unwrap();
        assert!(ink(&bold, 2) > ink(&normal, 2));
        style.symbols.auto_sort = false;
        style.symbols.tracking = 40;
        style.symbols.leading = 50;
        let spaced = GridLayout::build(1920, 1080, &style).unwrap();
        assert!(spaced.font_px < normal.font_px && spaced.rows < normal.rows);
        assert_eq!(ink(&spaced, 1), 0);
    }

    #[test]
    fn ramps_match_the_converter_and_build_an_atlas() {
        let mut style = AsciiStyle::default();
        for ramp in [
            Ramp::Classic,
            Ramp::Detailed,
            Ramp::Binary,
            Ramp::Minimal,
            Ramp::Geometric,
            Ramp::Shades,
            Ramp::Dots,
            Ramp::Custom,
        ] {
            style.symbols.ramp = ramp;
            let layout = GridLayout::build(1280, 720, &style).unwrap();
            assert_eq!(
                layout.glyph_count as usize,
                style.symbols.chars().chars().count()
            );
            assert!(layout.atlas_pixels.iter().any(|&v| v > 0));
        }
    }

    #[test]
    fn all_glyph_sets_build_a_layout_and_cover_their_glyphs() {
        for set in [GlyphSet::Ascii, GlyphSet::Blocks, GlyphSet::Braille] {
            let style = AsciiStyle {
                glyph_set: set,
                columns: 80,
                ..AsciiStyle::default()
            };
            let layout = GridLayout::build(1280, 720, &style).unwrap();
            assert!(layout.rows > 0);
            assert_eq!(layout.glyph_count, glyph_chars(set).len() as u32);
            let slot_w = layout.atlas_slot[0] as u32;
            let slot_h = layout.atlas_slot[1] as u32;
            for index in 1..layout.glyph_count {
                let cx = index % layout.atlas_columns;
                let cy = index / layout.atlas_columns;
                let mut ink = 0u32;
                for y in cy * slot_h..(cy + 1) * slot_h {
                    for x in cx * slot_w..(cx + 1) * slot_w {
                        ink += layout.atlas_pixels[(y * layout.atlas_width + x) as usize] as u32;
                    }
                }
                assert!(ink > 0, "glyph {index} of {set:?} produced no ink");
            }
        }
    }

    #[test]
    fn atlas_is_tiled_when_256_glyphs_do_not_fit_one_row() {
        let style = AsciiStyle {
            glyph_set: GlyphSet::Braille,
            columns: 24,
            ..AsciiStyle::default()
        };
        let layout = GridLayout::build(1920, 1080, &style).unwrap();
        assert!(layout.atlas_columns < layout.glyph_count);
        assert!(layout.atlas_width <= 8192 && layout.atlas_height <= 8192);
    }
}

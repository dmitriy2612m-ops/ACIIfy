use crate::error::ConvertError;
use crate::glyph_set::BRAILLE_BITS;
use crate::style::{AsciiStyle, ColorMode, FitMode, GlyphSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AsciiCell {
    pub glyph: u32,
    pub color: [u8; 3],
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AsciiFrame {
    pub cols: u32,
    pub rows: u32,
    pub cells: Vec<AsciiCell>,
}

impl AsciiFrame {
    pub fn new(cols: u32, rows: u32) -> Self {
        Self {
            cols,
            rows,
            cells: vec![
                AsciiCell {
                    glyph: 0,
                    color: [0, 0, 0]
                };
                cols as usize * rows as usize
            ],
        }
    }

    /// Nearest-cell resampling used only as a frozen fallback while a display
    /// resolution changes and no decoder is allowed to run during a hold.
    /// Regular playback always rebuilds the grid from RGBA at the new size.
    pub fn resample_nearest(&self, cols: u32, rows: u32) -> Result<Self, ConvertError> {
        if cols == 0 || rows == 0 {
            return Err(ConvertError::EmptyGrid);
        }
        if self.cols == 0 || self.rows == 0 || self.cells.is_empty() {
            return Err(ConvertError::ZeroDimensions);
        }
        let mut out = Self::new(cols, rows);
        for y in 0..rows {
            let sy = (((y as u64 * 2 + 1) * self.rows as u64) / (rows as u64 * 2))
                .min(self.rows as u64 - 1) as usize;
            for x in 0..cols {
                let sx = (((x as u64 * 2 + 1) * self.cols as u64) / (cols as u64 * 2))
                    .min(self.cols as u64 - 1) as usize;
                out.cells[y as usize * cols as usize + x as usize] =
                    self.cells[sy * self.cols as usize + sx];
            }
        }
        Ok(out)
    }
}

const MIN_CONTRAST_ON_LIGHT_BACKGROUND: f32 = 4.5;
const LIGHT_BACKGROUND_LUMINANCE: f32 = 0.35;
const SUBPIXEL_LUMINANCE_THRESHOLD: f32 = 0.16;

#[inline]
fn srgb_channel_to_linear(channel: f32) -> f32 {
    if channel <= 0.04045 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

fn relative_luminance(rgb: [u8; 3]) -> f32 {
    let r = srgb_channel_to_linear(rgb[0] as f32 / 255.0);
    let g = srgb_channel_to_linear(rgb[1] as f32 / 255.0);
    let b = srgb_channel_to_linear(rgb[2] as f32 / 255.0);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn srgb_lut() -> [f32; 256] {
    let mut lut = [0.0f32; 256];
    for (value, entry) in lut.iter_mut().enumerate() {
        *entry = srgb_channel_to_linear(value as f32 / 255.0);
    }
    lut
}

#[inline]
fn relative_luminance_lut(rgb: [u8; 3], lut: &[f32; 256]) -> f32 {
    0.2126 * lut[rgb[0] as usize] + 0.7152 * lut[rgb[1] as usize] + 0.0722 * lut[rgb[2] as usize]
}

fn contrast_ratio(a: f32, b: f32) -> f32 {
    let (lighter, darker) = if a >= b { (a, b) } else { (b, a) };
    (lighter + 0.05) / (darker + 0.05)
}

#[inline]
fn perceived_luma(rgb: [f32; 3]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

#[inline]
fn adjust_luminance(luma: f32, contrast: f32, gamma: f32) -> f32 {
    let contrasted = ((luma - 0.5) * contrast + 0.5).clamp(0.0, 1.0);
    contrasted.powf(gamma).clamp(0.0, 1.0)
}

/// Binary sub-pixel dot sets (blocks/braille) should follow raw luminance so
/// that dot density represents brightness. Applying the ASCII ramp's gamma
/// boost here would fill nearly every cell and destroy all detail.
#[inline]
fn adjust_subpixel_luminance(luma: f32, contrast: f32) -> f32 {
    ((luma - 0.5) * contrast + 0.5).clamp(0.0, 1.0)
}

fn mix_u8(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * t)
        .round()
        .clamp(0.0, 255.0) as u8
}

/// On a light user-selected background, gradually pull the glyph colour toward
/// the more contrasting endpoint until it reaches a readable contrast ratio.
/// Dark backgrounds keep the source colours exactly as the prototype did.
fn adapt_color_to_background(color: [u8; 3], background_luma: f32, lut: &[f32; 256]) -> [u8; 3] {
    // This helper is only called for light backgrounds, where moving toward
    // black is the shortest path to the required contrast.
    let target = [0u8, 0, 0];
    if contrast_ratio(relative_luminance_lut(color, lut), background_luma)
        >= MIN_CONTRAST_ON_LIGHT_BACKGROUND
    {
        return color;
    }
    let mut low = 0.0f32;
    let mut high = 1.0f32;
    let mut blended = target;
    for _ in 0..16 {
        let mid = (low + high) * 0.5;
        blended = [
            mix_u8(color[0], target[0], mid),
            mix_u8(color[1], target[1], mid),
            mix_u8(color[2], target[2], mid),
        ];
        if contrast_ratio(relative_luminance_lut(blended, lut), background_luma)
            >= MIN_CONTRAST_ON_LIGHT_BACKGROUND
        {
            high = mid;
        } else {
            low = mid;
        }
    }
    blended
}

fn choose_color(
    avg: [f32; 3],
    style: &AsciiStyle,
    light_background: bool,
    background_luma: f32,
    lut: &[f32; 256],
) -> [u8; 3] {
    let source = [
        (avg[0] * 255.0).round().clamp(0.0, 255.0) as u8,
        (avg[1] * 255.0).round().clamp(0.0, 255.0) as u8,
        (avg[2] * 255.0).round().clamp(0.0, 255.0) as u8,
    ];
    let color = match style.color_mode {
        ColorMode::Original => source,
        ColorMode::Monochrome => style.foreground,
        ColorMode::Tint => [
            mix_u8(source[0], style.foreground[0], style.tint_strength),
            mix_u8(source[1], style.foreground[1], style.tint_strength),
            mix_u8(source[2], style.foreground[2], style.tint_strength),
        ],
    };
    if light_background {
        adapt_color_to_background(color, background_luma, lut)
    } else {
        color
    }
}

/// Convert a top-down RGBA8 frame to a reusable `AsciiFrame`.
///
/// For ASCII and block modes each cell's average luminance selects a glyph or
/// a 2x2 quadrant mask. Braille samples a 2x4 dot matrix. The writing style's
/// `contrast`/`gamma` curve and colour mode are applied here; the renderer only
/// rasterizes the resulting glyph indices and sRGB colours.
pub fn convert_rgba(
    rgba: &[u8],
    width: u32,
    height: u32,
    cols: u32,
    rows: u32,
    style: &AsciiStyle,
    out: &mut AsciiFrame,
) -> Result<(), ConvertError> {
    convert_for_display(
        rgba,
        (width, height),
        (cols, rows),
        (width, height),
        style,
        out,
    )
}

// Map cell centres to the image and clip the sampling intervals. Empty
// intervals produce background pixels, including when a frame is reused.
fn samples(
    pixels: usize,
    cells: usize,
    span: f64,
    offset: i16,
) -> impl Iterator<Item = (usize, usize)> {
    let origin = 0.5 * (1.0 - span) + f64::from(offset) * span.max(1.0) / 200.;
    let start = origin * cells as f64;
    let size = span * cells as f64;
    (0..cells).map(move |cell| {
        let local = cell as f64 - start;
        if local + 0.5 < 0. || local + 0.5 >= size {
            return (0, 0);
        }
        let lo = ((local * pixels as f64 / size) as usize).min(pixels - 1);
        let hi = (((local + 1.) * pixels as f64 / size) as usize).clamp(lo + 1, pixels);
        (lo, hi)
    })
}

/// Sample only the visible crop. The physical display aspect ratio is
/// independent of the glyph aspect ratio and grid rounding.
pub fn convert_for_display(
    rgba: &[u8],
    (width, height): (u32, u32),
    (cols, rows): (u32, u32),
    (display_w, display_h): (u32, u32),
    style: &AsciiStyle,
    out: &mut AsciiFrame,
) -> Result<(), ConvertError> {
    if width == 0 || height == 0 || display_w == 0 || display_h == 0 || style.zoom == 0 {
        return Err(ConvertError::ZeroDimensions);
    }
    if cols == 0 || rows == 0 {
        return Err(ConvertError::EmptyGrid);
    }
    let expected = width as usize * height as usize * 4;
    if rgba.len() < expected {
        return Err(ConvertError::BufferTooSmall {
            actual: rgba.len(),
            expected,
        });
    }

    out.cols = cols;
    out.rows = rows;
    out.cells.resize(
        cols as usize * rows as usize,
        AsciiCell {
            glyph: 0,
            color: [0, 0, 0],
        },
    );

    let background_luma = relative_luminance(style.background);
    let light_background = background_luma > LIGHT_BACKGROUND_LUMINANCE;
    let lut = srgb_lut();
    let width = width as usize;
    let height = height as usize;
    let cols_usize = cols as usize;
    let rows_usize = rows as usize;
    let sub_rows: usize = match style.glyph_set {
        GlyphSet::Ascii => 1,
        GlyphSet::Blocks => 2,
        GlyphSet::Braille => 4,
    };
    let sub_cols: usize = 2;
    let sub_count = if matches!(style.glyph_set, GlyphSet::Ascii) {
        1
    } else {
        sub_rows * sub_cols
    };

    let zoom = f64::from(style.zoom) / 100.;
    let last_glyph = style.symbols.chars().chars().count().saturating_sub(1) as f32;
    let invert = |rgb: [f32; 3]| {
        if style.symbols.invert {
            rgb.map(|v| 1. - v)
        } else {
            rgb
        }
    };
    let aspect = (width as f64 * display_h as f64) / (height as f64 * display_w as f64);
    let (sx, sy) = match style.fit {
        FitMode::Stretch => (1., 1.),
        FitMode::Fill => (aspect.max(1.), aspect.recip().max(1.)),
        FitMode::Fit => (aspect.min(1.), aspect.recip().min(1.)),
    };
    let xs: Vec<_> = samples(width, cols_usize, zoom * sx, style.offset_x).collect();
    for (row, (y0, y1)) in samples(height, rows_usize, zoom * sy, style.offset_y).enumerate() {
        for (col, &(x0, x1)) in xs.iter().enumerate() {
            if x0 == x1 || y0 == y1 {
                out.cells[row * cols_usize + col] = AsciiCell {
                    glyph: 0,
                    color: style.background,
                };
                continue;
            }
            let mut sums = [[0u64; 3]; 8];
            let mut counts = [0u32; 8];
            for y in y0..y1 {
                if sub_rows == 1 {
                    for pixel in rgba[(y * width + x0) * 4..(y * width + x1) * 4]
                        .as_chunks::<4>()
                        .0
                        .iter()
                    {
                        sums[0][0] += pixel[0] as u64;
                        sums[0][1] += pixel[1] as u64;
                        sums[0][2] += pixel[2] as u64;
                    }
                    continue;
                }
                let sy = (y - y0) * sub_rows / (y1 - y0);
                let mut index = (y * width + x0) * 4;
                for x in x0..x1 {
                    let sx = (x - x0) * sub_cols / (x1 - x0);
                    let subtotal = &mut sums[sy * sub_cols + sx];
                    counts[sy * sub_cols + sx] += 1;
                    subtotal[0] += rgba[index] as u64;
                    subtotal[1] += rgba[index + 1] as u64;
                    subtotal[2] += rgba[index + 2] as u64;
                    index += 4;
                }
            }
            let mut total = [0u64; 3];
            for subtotal in sums.iter().take(sub_count) {
                total[0] += subtotal[0];
                total[1] += subtotal[1];
                total[2] += subtotal[2];
            }
            let pixel_count = ((x1 - x0) * (y1 - y0)) as f32;
            let avg = invert([
                total[0] as f32 / (pixel_count * 255.0),
                total[1] as f32 / (pixel_count * 255.0),
                total[2] as f32 / (pixel_count * 255.0),
            ]);
            let sub_avg = |index: usize| -> [f32; 3] {
                let n = counts[index] as f32 * 255.0;
                if n == 0.0 {
                    [0.0, 0.0, 0.0]
                } else {
                    invert([
                        sums[index][0] as f32 / n,
                        sums[index][1] as f32 / n,
                        sums[index][2] as f32 / n,
                    ])
                }
            };
            let glyph = match style.glyph_set {
                GlyphSet::Ascii => {
                    let luma = adjust_luminance(perceived_luma(avg), style.contrast, style.gamma);
                    // Spatial noise remains stable across frames, cache hits and pause.
                    let mut level = luma * last_glyph;
                    if style.symbols.variation != 0 {
                        let hash = (col as u32).wrapping_mul(0x9e3779b9)
                            ^ (row as u32).wrapping_mul(0x85ebca6b);
                        let seed = (hash ^ (hash >> 16)).wrapping_mul(0x7feb352d);
                        let noise = seed as f32 / u32::MAX as f32 * 2. - 1.;
                        level += noise
                            * f32::from(style.symbols.variation)
                            * 0.01
                            * (last_glyph * 0.15).max(1.);
                    }
                    level.round().clamp(0., last_glyph) as u32
                }
                GlyphSet::Blocks => {
                    let mut mask = 0u32;
                    for sy in 0..2 {
                        for sx in 0..2 {
                            let luma = adjust_subpixel_luminance(
                                perceived_luma(sub_avg(sy * 2 + sx)),
                                style.contrast,
                            );
                            if luma > SUBPIXEL_LUMINANCE_THRESHOLD {
                                mask |= 1 << (sy * 2 + sx);
                            }
                        }
                    }
                    mask
                }
                GlyphSet::Braille => {
                    let mut mask = 0u32;
                    for (sy, row_bits) in BRAILLE_BITS.iter().enumerate() {
                        for (sx, bit) in row_bits.iter().enumerate() {
                            let luma = adjust_subpixel_luminance(
                                perceived_luma(sub_avg(sy * 2 + sx)),
                                style.contrast,
                            );
                            if luma > SUBPIXEL_LUMINANCE_THRESHOLD {
                                mask |= *bit as u32;
                            }
                        }
                    }
                    mask
                }
            };
            let color = choose_color(avg, style, light_background, background_luma, &lut);
            out.cells[row * cols_usize + col] = AsciiCell { glyph, color };
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::GlyphSet;

    fn style_for(set: GlyphSet, color_mode: ColorMode) -> AsciiStyle {
        AsciiStyle {
            glyph_set: set,
            contrast: 1.0,
            gamma: 1.0,
            color_mode,
            ..AsciiStyle::default()
        }
    }

    #[test]
    fn framing_legacy_limits_and_roundtrip() {
        let mut style: AsciiStyle = toml::from_str("columns = 160").unwrap();
        assert_eq!(style, AsciiStyle::default());
        style.zoom = 24;
        assert!(style.validate().is_err());
        style.zoom = 400;
        style.offset_x = 101;
        assert!(style.validate().is_err());
        style.offset_x = -100;
        style.fit = FitMode::Fill;
        style.validate().unwrap();
        assert_eq!(
            style,
            toml::from_str(&toml::to_string(&style).unwrap()).unwrap()
        );
    }

    #[test]
    fn framing_samples_the_crop_and_clears_letterbox_cells() {
        let mut frame = AsciiFrame::default();
        let pixels: Vec<_> = [40, 80, 120, 160]
            .into_iter()
            .flat_map(|x| [x, x, x, 255])
            .collect();
        let mut draw = |fit, zoom, offset_x| {
            let style = AsciiStyle {
                fit,
                zoom,
                offset_x,
                ..Default::default()
            };
            convert_for_display(&pixels, (4, 1), (4, 4), (1, 1), &style, &mut frame).unwrap();
            frame.cells.iter().map(|c| c.color[0]).collect::<Vec<_>>()
        };
        assert_eq!(draw(FitMode::Stretch, 100, 0), [40, 80, 120, 160].repeat(4));
        assert_eq!(draw(FitMode::Stretch, 200, 0), [80, 80, 120, 120].repeat(4));
        assert_eq!(draw(FitMode::Stretch, 100, 50), [0, 40, 80, 120].repeat(4));
        assert_eq!(draw(FitMode::Fill, 100, 0), [80, 80, 120, 120].repeat(4));
        assert_eq!(
            draw(FitMode::Fit, 100, 0),
            [0, 0, 0, 0, 40, 80, 120, 160, 0, 0, 0, 0, 0, 0, 0, 0]
        );
    }

    #[test]
    fn custom_ramp_inversion_and_stable_variation() {
        let mut style = style_for(GlyphSet::Ascii, ColorMode::Original);
        style.symbols.ramp = crate::Ramp::Custom;
        style.symbols.custom = " .Ж".into();
        let mut frame = AsciiFrame::default();
        let mut rgba = vec![0; 64 * 4];
        rgba[..4].fill(255);
        style.symbols.invert = true;
        convert_rgba(&rgba, 64, 1, 64, 1, &style, &mut frame).unwrap();
        assert_eq!(frame.cells[0].glyph, 0);
        assert_eq!(frame.cells[1].glyph, 2);
        style.symbols.variation = 100;
        convert_rgba(&rgba, 64, 1, 64, 1, &style, &mut frame).unwrap();
        assert!(frame.cells[1..].iter().any(|c| c.glyph == 1));
        let before = frame.clone();
        convert_rgba(&rgba, 64, 1, 64, 1, &style, &mut frame).unwrap();
        assert_eq!(before, frame);
    }

    #[test]
    fn ascii_ramp_maps_a_gray_ramp_to_ten_glyph_levels() {
        let mut rgba = Vec::new();
        for value in 0..10u8 {
            let v = (value as f32 / 9.0 * 255.0).round() as u8;
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
        let style = style_for(GlyphSet::Ascii, ColorMode::Monochrome);
        let mut frame = AsciiFrame::default();
        convert_rgba(&rgba, 10, 1, 10, 1, &style, &mut frame).unwrap();
        let glyphs: Vec<u32> = frame.cells.iter().map(|cell| cell.glyph).collect();
        assert_eq!(glyphs, (0..10).collect::<Vec<u32>>());
    }

    #[test]
    fn blocks_encode_a_two_by_two_quadrant_mask() {
        // Top-left and bottom-right quadrants bright, others black.
        let pixels: [[u8; 3]; 4] = [[255, 255, 255], [0, 0, 0], [0, 0, 0], [255, 255, 255]];
        let mut rgba = Vec::new();
        for p in pixels {
            rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
        }
        let style = style_for(GlyphSet::Blocks, ColorMode::Monochrome);
        let mut frame = AsciiFrame::default();
        convert_rgba(&rgba, 2, 2, 1, 1, &style, &mut frame).unwrap();
        assert_eq!(frame.cells[0].glyph, 0b1001);
    }

    #[test]
    fn braille_encodes_two_by_four_dot_positions() {
        // 2 columns, 4 rows. Top-left dot and bottom-right dot are bright.
        let mut rgba = Vec::new();
        for y in 0..4 {
            for x in 0..2 {
                let bright = (x == 0 && y == 0) || (x == 1 && y == 3);
                let v = if bright { 255 } else { 0 };
                rgba.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let style = style_for(GlyphSet::Braille, ColorMode::Monochrome);
        let mut frame = AsciiFrame::default();
        convert_rgba(&rgba, 2, 4, 1, 1, &style, &mut frame).unwrap();
        assert_eq!(frame.cells[0].glyph, (0x01 | 0x80) as u32);
    }

    #[test]
    fn light_background_pulls_source_color_to_readable_contrast() {
        let rgba = [200u8, 60, 60, 255].repeat(16);
        let mut style = style_for(GlyphSet::Ascii, ColorMode::Original);
        style.background = [255, 250, 240];
        let mut frame = AsciiFrame::default();
        convert_rgba(&rgba, 4, 4, 1, 1, &style, &mut frame).unwrap();
        let color = frame.cells[0].color;
        assert!(
            contrast_ratio(
                relative_luminance(color),
                relative_luminance(style.background)
            ) >= 4.5
        );
    }

    #[test]
    fn dark_background_keeps_original_color() {
        let rgba = [200u8, 60, 60, 255].repeat(16);
        let style = style_for(GlyphSet::Ascii, ColorMode::Original);
        let mut frame = AsciiFrame::default();
        convert_rgba(&rgba, 4, 4, 1, 1, &style, &mut frame).unwrap();
        assert_eq!(frame.cells[0].color, [200, 60, 60]);
    }

    #[test]
    fn resample_nearest_keeps_corners_for_a_frozen_resize_fallback() {
        let source = AsciiFrame {
            cols: 2,
            rows: 2,
            cells: vec![
                AsciiCell {
                    glyph: 1,
                    color: [1, 1, 1],
                },
                AsciiCell {
                    glyph: 2,
                    color: [2, 2, 2],
                },
                AsciiCell {
                    glyph: 3,
                    color: [3, 3, 3],
                },
                AsciiCell {
                    glyph: 4,
                    color: [4, 4, 4],
                },
            ],
        };
        let enlarged = source.resample_nearest(4, 4).unwrap();
        assert_eq!(enlarged.cells[0].glyph, 1);
        assert_eq!(enlarged.cells[3].glyph, 2);
        assert_eq!(enlarged.cells[12].glyph, 3);
        assert_eq!(enlarged.cells[15].glyph, 4);
        assert!(source.resample_nearest(0, 4).is_err());
    }
}

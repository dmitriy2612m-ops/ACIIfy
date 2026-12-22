//! Character catalogues shared by conversion and the GPU glyph atlas.

use crate::style::GlyphSet;

/// Ten printable ASCII glyphs ordered from empty to dense.
pub const ASCII_RAMP: [char; 10] = [' ', '.', ':', '-', '=', '+', '*', '#', '%', '@'];

/// Quadrant block elements indexed by a 2x2 mask:
/// bit 0 = top-left, bit 1 = top-right, bit 2 = bottom-left,
/// bit 3 = bottom-right.
pub const BLOCK_GLYPHS: [char; 16] = [
    ' ', '▘', '▝', '▀', '▖', '▌', '▞', '▛', '▗', '▚', '▐', '▜', '▄', '▙', '▟', '█',
];

/// Braille bit for row (0..4) and column (0..2), per the Unicode Braille
/// Patterns block U+2800..U+28FF.
pub const BRAILLE_BITS: [[u8; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];

pub const fn glyph_count(set: GlyphSet) -> usize {
    match set {
        GlyphSet::Ascii => ASCII_RAMP.len(),
        GlyphSet::Blocks => BLOCK_GLYPHS.len(),
        GlyphSet::Braille => 256,
    }
}

pub fn glyph_index_to_char(set: GlyphSet, index: usize) -> Option<char> {
    match set {
        GlyphSet::Ascii => ASCII_RAMP.get(index).copied(),
        GlyphSet::Blocks => BLOCK_GLYPHS.get(index).copied(),
        GlyphSet::Braille => {
            if index < 256 {
                char::from_u32(0x2800 + index as u32)
            } else {
                None
            }
        }
    }
}

pub fn glyph_chars(set: GlyphSet) -> Vec<char> {
    (0..glyph_count(set))
        .filter_map(|index| glyph_index_to_char(set, index))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_index_resolves_to_a_character() {
        for set in [GlyphSet::Ascii, GlyphSet::Blocks, GlyphSet::Braille] {
            let chars = glyph_chars(set);
            assert_eq!(chars.len(), glyph_count(set));
        }
        assert_eq!(
            glyph_index_to_char(GlyphSet::Braille, 0xFF),
            Some('\u{28FF}')
        );
        assert_eq!(glyph_index_to_char(GlyphSet::Braille, 256), None);
    }
}

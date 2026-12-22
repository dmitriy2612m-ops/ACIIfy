//! One complete GIF pass, scoped to a single immutable style and layout.
//! Keep every source frame, even when the FPS cap skips a presentation.
//! Frame selection can differ between passes due to clock jitter.
use asciify_core::{AsciiCell, AsciiFrame};
use asciify_media::FrameMeta;

struct Entry {
    meta: FrameMeta,
    cells: Vec<AsciiCell>,
}

#[derive(Default)]
pub(crate) struct GifCache {
    budget: usize,
    entries: Vec<Entry>,
    payload: usize,
    cursor: Option<usize>,
}

impl GifCache {
    pub fn new(mib: u16) -> Self {
        Self {
            budget: usize::from(mib) << 20,
            ..Self::default()
        }
    }

    pub fn ready(&self) -> bool {
        self.cursor.is_some()
    }

    pub fn collecting(&self) -> bool {
        self.budget > 0 && !self.ready()
    }

    pub fn bytes(&self) -> usize {
        self.payload + self.entries.capacity() * size_of::<Entry>()
    }

    pub fn record(&mut self, meta: FrameMeta, frame: &AsciiFrame) {
        if !self.collecting() {
            return;
        }
        let expected = self
            .entries
            .last()
            .map_or(0, |e| e.meta.pts_ms + u64::from(e.meta.duration_ms));
        // Interrupted passes (e.g. resume following a pause or resize)
        // cannot be promoted. Allow a fresh start at the next loop.
        if meta.pts_ms != expected {
            self.discard_partial();
            return;
        }

        let mut cells = Vec::new();
        let size = std::mem::size_of_val(frame.cells.as_slice());
        // Grow the index geometrically, capped at the number of frames
        // that actually fit in this grid's budget.
        let max_frames = self.budget / (size + size_of::<Entry>());
        let growth = self
            .entries
            .len()
            .max(8)
            .min(max_frames.saturating_sub(self.entries.len()));
        if self.entries.len() >= max_frames
            || (self.entries.len() == self.entries.capacity()
                && self.entries.try_reserve_exact(growth).is_err())
            || self.bytes() + size > self.budget
            || cells.try_reserve_exact(frame.cells.len()).is_err()
        {
            println!(
                "[worker] gif_cache=streaming limit_bytes={} frames_before_limit={}",
                self.budget,
                self.entries.len()
            );
            *self = Self::default();
            return;
        }
        cells.extend_from_slice(&frame.cells);
        self.payload += cells.capacity() * size_of::<AsciiCell>();
        self.entries.push(Entry { meta, cells });
    }

    pub fn discard_partial(&mut self) {
        if !self.ready() {
            self.entries = Vec::new();
            self.payload = 0;
        }
    }

    pub fn rewind(&mut self) -> bool {
        if self.entries.is_empty() {
            return false;
        }
        if !self.ready() {
            println!(
                "[worker] gif_cache=ready frames={} bytes={} decoder_open=false",
                self.entries.len(),
                self.bytes()
            );
        }
        self.cursor = Some(0);
        true
    }

    pub fn next_meta(&mut self) -> Option<FrameMeta> {
        let cursor = self.cursor.as_mut()?;
        let entry = self.entries.get(*cursor)?;
        *cursor += 1;
        Some(entry.meta)
    }

    pub fn copy_pending(&self, out: &mut AsciiFrame) {
        let entry = &self.entries[self.cursor.expect("cache ready") - 1];
        out.cells.copy_from_slice(&entry.cells);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn meta(pts_ms: u64) -> FrameMeta {
        FrameMeta {
            width: 10,
            height: 10,
            pts_ms,
            duration_ms: if pts_ms == 0 { 40 } else { 80 },
        }
    }

    #[test]
    fn replay_matches_streaming_gif_with_variable_delays() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/asciify-media/tests/fixtures/animated.gif");
        let mut source = asciify_media::MediaSource::open(&path).unwrap();
        let mut cache = GifCache::new(1);
        let mut pixels = Vec::new();
        let mut frame = AsciiFrame::new(16, 8);
        let mut replay = AsciiFrame::new(16, 8);
        for pass in 0..3 {
            while let Some(meta) = source.decode_into(&mut pixels).unwrap() {
                asciify_core::convert_for_display(
                    &pixels,
                    (meta.width, meta.height),
                    (16, 8),
                    (1280, 720),
                    &Default::default(),
                    &mut frame,
                )
                .unwrap();
                if pass == 0 {
                    cache.record(meta, &frame);
                } else {
                    assert_eq!(cache.next_meta(), Some(meta));
                    cache.copy_pending(&mut replay);
                    assert_eq!(replay, frame);
                }
            }
            assert!(cache.next_meta().is_none());
            assert!(cache.rewind());
            source.restart().unwrap();
        }
    }

    #[test]
    fn replay_keeps_pts_cells_and_pending_frame() {
        let mut cache = GifCache::new(1);
        let mut frame = AsciiFrame::new(3, 4);
        for (i, t) in [0, 40, 120].into_iter().enumerate() {
            frame.cells[0].glyph = i as u32;
            cache.record(meta(t), &frame);
        }
        for _ in 0..3 {
            assert!(cache.rewind());
            for (i, t) in [0, 40, 120].into_iter().enumerate() {
                assert_eq!(cache.next_meta(), Some(meta(t)));
                cache.discard_partial();
                cache.copy_pending(&mut frame);
                assert_eq!(frame.cells[0].glyph, i as u32);
            }
            assert!(cache.next_meta().is_none());
        }
    }

    #[test]
    fn oversized_pass_discards_all_and_stops_allocating() {
        let mut cache = GifCache::new(1);
        let frame = AsciiFrame::new(400, 200);
        cache.record(meta(0), &frame);
        assert!(cache.bytes() > 0);
        cache.record(meta(40), &frame);
        cache.record(meta(0), &frame);
        assert_eq!(cache.bytes(), 0);
        assert!(!cache.rewind());
        assert!(!cache.collecting());
    }

    #[test]
    fn never_replays_incomplete_pass() {
        let mut cache = GifCache::new(1);
        let frame = AsciiFrame::new(3, 4);
        cache.record(meta(0), &frame);
        cache.record(meta(120), &frame);
        assert!(!cache.rewind());
        cache.record(meta(0), &frame);
        cache.discard_partial();
        assert!(!cache.rewind());
        cache.record(meta(0), &frame);
        assert!(cache.rewind());
    }
}

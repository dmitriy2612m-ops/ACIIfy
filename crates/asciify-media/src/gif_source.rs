use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::FrameMeta;

enum PendingDispose {
    None,
    Background {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
    Previous(Vec<u8>),
}

pub(crate) struct GifSource {
    path: PathBuf,
    decoder: gif::Decoder<BufReader<File>>,
    width: u32,
    height: u32,
    canvas: Vec<u8>,
    pending_dispose: PendingDispose,
    pts_ms: u64,
    ended: bool,
}

impl GifSource {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
        let mut options = gif::DecodeOptions::new();
        options.set_color_output(gif::ColorOutput::RGBA);
        let decoder = options
            .read_info(BufReader::new(file))
            .with_context(|| format!("not a valid GIF: {}", path.display()))?;
        let width = decoder.width() as u32;
        let height = decoder.height() as u32;
        if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 64 * 1024 * 1024 {
            bail!("invalid GIF dimensions {width}x{height}");
        }
        Ok(Self {
            path: path.to_path_buf(),
            decoder,
            width,
            height,
            canvas: vec![0u8; width as usize * height as usize * 4],
            pending_dispose: PendingDispose::None,
            pts_ms: 0,
            ended: false,
        })
    }

    fn apply_pending_dispose(&mut self) {
        match std::mem::replace(&mut self.pending_dispose, PendingDispose::None) {
            PendingDispose::None => {}
            PendingDispose::Background {
                x,
                y,
                width,
                height,
            } => {
                let stride = self.width as usize * 4;
                for row in y..(y + height).min(self.height) {
                    let start = row as usize * stride + x as usize * 4;
                    let bytes = width.min(self.width.saturating_sub(x)) as usize * 4;
                    if start + bytes <= self.canvas.len() {
                        self.canvas[start..start + bytes].fill(0);
                    }
                }
            }
            PendingDispose::Previous(saved) => {
                if saved.len() == self.canvas.len() {
                    self.canvas = saved;
                }
            }
        }
    }

    pub(crate) fn decode_into(&mut self, out: &mut Vec<u8>) -> Result<Option<FrameMeta>> {
        self.apply_pending_dispose();
        if self.ended {
            return Ok(None);
        }
        let frame = match self.decoder.read_next_frame() {
            Ok(Some(frame)) => frame,
            Ok(None) => {
                self.ended = true;
                return Ok(None);
            }
            Err(error) => return Err(error).context("GIF frame decoding failed"),
        };
        let left = frame.left as u32;
        let top = frame.top as u32;
        let frame_width = frame.width as u32;
        let frame_height = frame.height as u32;
        if frame_width == 0 || frame_height == 0 {
            bail!("GIF contains an empty frame");
        }
        let expected = frame_width as usize * frame_height as usize * 4;
        if frame.buffer.len() < expected {
            bail!(
                "unexpected GIF RGBA buffer: {} bytes for {frame_width}x{frame_height}",
                frame.buffer.len()
            );
        }
        let dispose_kind = frame.dispose;
        let previous_for_dispose = if dispose_kind == gif::DisposalMethod::Previous {
            Some(self.canvas.clone())
        } else {
            None
        };
        let copy_width = frame_width.min(self.width.saturating_sub(left)) as usize * 4;
        let copy_height = frame_height.min(self.height.saturating_sub(top)) as usize;
        if copy_width > 0 {
            for (gy, row) in frame
                .buffer
                .chunks_exact(frame_width as usize * 4)
                .take(copy_height)
                .enumerate()
            {
                let start = ((top as usize + gy) * self.width as usize + left as usize) * 4;
                let dst = &mut self.canvas[start..start + copy_width];
                let src = &row[..copy_width];
                if frame.transparent.is_none() {
                    dst.copy_from_slice(src);
                } else {
                    for (to, from) in dst
                        .as_chunks_mut::<4>()
                        .0
                        .iter_mut()
                        .zip(src.as_chunks::<4>().0.iter())
                    {
                        if from[3] != 0 {
                            to.copy_from_slice(from);
                        }
                    }
                }
            }
        }
        self.pending_dispose = match dispose_kind {
            gif::DisposalMethod::Background => PendingDispose::Background {
                x: left,
                y: top,
                width: frame_width,
                height: frame_height,
            },
            gif::DisposalMethod::Previous => {
                PendingDispose::Previous(previous_for_dispose.unwrap_or_default())
            }
            _ => PendingDispose::None,
        };
        // Per GIF convention a delay of 0 or 1 centiseconds means 100 ms.
        let delay_ms = match frame.delay {
            0 | 1 => 100,
            value => value as u64 * 10,
        };
        let pts_ms = self.pts_ms;
        self.pts_ms = self.pts_ms.saturating_add(delay_ms);
        out.clear();
        out.extend_from_slice(&self.canvas);
        Ok(Some(FrameMeta {
            width: self.width,
            height: self.height,
            pts_ms,
            duration_ms: delay_ms.min(u32::MAX as u64) as u32,
        }))
    }

    pub(crate) fn restart(&mut self) -> Result<()> {
        let replacement = Self::open(&self.path)?;
        *self = replacement;
        Ok(())
    }

    /// Decode (and discard) frames before `target_ms`. GIF frames depend on the
    /// previous disposal and transparency compositing, so the only exact way
    /// to restore a frame after freeing the decoder is to replay composition
    /// from the start up to the requested timestamp.
    pub(crate) fn seek_into(
        &mut self,
        target_ms: u64,
        out: &mut Vec<u8>,
    ) -> Result<Option<FrameMeta>> {
        loop {
            match self.decode_into(out)? {
                Some(meta) if meta.pts_ms >= target_ms => return Ok(Some(meta)),
                Some(_) => continue,
                None => return Ok(None),
            }
        }
    }
}

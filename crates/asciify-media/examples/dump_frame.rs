//! Decode one frame to a binary PPM for reference-decoder comparisons.
//!
//! Usage: cargo run -p asciify-media --example dump_frame -- <source> <out.ppm> [frame_index]

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use asciify_media::MediaSource;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let source_path: PathBuf = args
        .next()
        .context("usage: dump_frame <source> <out.ppm> [frame_index]")?
        .into();
    let output_path: PathBuf = args
        .next()
        .context("usage: dump_frame <source> <out.ppm> [frame_index]")?
        .into();
    let target_index: usize = args
        .next()
        .map(|value| value.parse().context("frame_index must be an integer"))
        .transpose()?
        .unwrap_or(0);
    let mut source = MediaSource::open(&source_path)?;
    println!(
        "decode_path hardware={:?}",
        source.hardware_video_decoding()
    );
    let mut pixels = Vec::new();
    let mut index = 0usize;
    while let Some(meta) = source.decode_into(&mut pixels)? {
        if index == target_index {
            if meta.width == 0 || meta.height == 0 {
                bail!("decoder returned zero dimensions");
            }
            let mut ppm = Vec::with_capacity(pixels.len() / 4 * 3 + 32);
            ppm.extend_from_slice(format!("P6\n{} {}\n255\n", meta.width, meta.height).as_bytes());
            for pixel in pixels.as_chunks::<4>().0 {
                ppm.extend_from_slice(&pixel[..3]);
            }
            std::fs::write(&output_path, ppm)
                .with_context(|| format!("cannot write {}", output_path.display()))?;
            println!(
                "decoded frame {index}: {}x{} pts={}ms duration={}ms -> {}",
                meta.width,
                meta.height,
                meta.pts_ms,
                meta.duration_ms,
                output_path.display()
            );
            return Ok(());
        }
        index += 1;
    }
    bail!("source ended before frame {target_index}; decoded {index} frames")
}

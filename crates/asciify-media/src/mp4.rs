use std::path::Path;

use anyhow::{Context, Result, ensure};
use windows::Win32::Media::MediaFoundation::*;
use windows::core::HSTRING;

use crate::video_mf::MfGuard;

/// One silent H.264 track. The writer must be released before MFShutdown.
pub struct Mp4Writer {
    sink: IMFSinkWriter,
    stream: u32,
    bytes: u32,
    _guard: MfGuard,
}

impl Mp4Writer {
    pub fn new(path: &Path, width: u32, height: u32, fps: u16) -> Result<Self> {
        ensure!(
            width > 0
                && height > 0
                && fps > 0
                && width.is_multiple_of(2)
                && height.is_multiple_of(2)
        );
        let bytes = width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(4))
            .context("слишком большой кадр MP4")?;
        let guard = MfGuard::new()?;
        let url = HSTRING::from(path.as_os_str());
        unsafe {
            let sink = MFCreateSinkWriterFromURL(&url, None, None)?;
            let media_type = |subtype| -> Result<IMFMediaType> {
                let ty = MFCreateMediaType()?;
                ty.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                ty.SetGUID(&MF_MT_SUBTYPE, subtype)?;
                ty.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                ty.SetUINT64(
                    &MF_MT_FRAME_SIZE,
                    (u64::from(width) << 32) | u64::from(height),
                )?;
                ty.SetUINT64(&MF_MT_FRAME_RATE, (u64::from(fps) << 32) | 1)?;
                ty.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1 << 32) | 1)?;
                Ok(ty)
            };
            let output = media_type(&MFVideoFormat_H264)?;
            output.SetUINT32(
                &MF_MT_AVG_BITRATE,
                bytes.saturating_mul(2).clamp(2_000_000, 50_000_000),
            )?;
            let stream = sink.AddStream(&output)?;
            let input = media_type(&MFVideoFormat_RGB32)?;
            input.SetUINT32(&MF_MT_DEFAULT_STRIDE, width * 4)?;
            sink.SetInputMediaType(stream, &input, None)
                .context("кодировщик H.264 не принимает выбранное разрешение")?;
            sink.BeginWriting()?;
            Ok(Self {
                sink,
                stream,
                bytes,
                _guard: guard,
            })
        }
    }

    pub fn write(&self, rgba: &[u8], pts_ms: u64, duration_ms: u32) -> Result<()> {
        ensure!(rgba.len() == self.bytes as usize && duration_ms > 0);
        let time = i64::try_from(pts_ms)?
            .checked_mul(10_000)
            .context("некорректное время кадра")?;
        unsafe {
            let buffer = MFCreateMemoryBuffer(self.bytes)?;
            let mut ptr = std::ptr::null_mut();
            buffer.Lock(&mut ptr, None, None)?;
            // RGB32 stores B,G,R,X. Lock covers the entire allocation until Unlock.
            let bytes = std::slice::from_raw_parts_mut(ptr, self.bytes as usize);
            for (dst, src) in bytes
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(rgba.as_chunks::<4>().0)
            {
                dst.copy_from_slice(&[src[2], src[1], src[0], 255]);
            }
            buffer.Unlock()?;
            buffer.SetCurrentLength(self.bytes)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(time)?;
            sample.SetSampleDuration(i64::from(duration_ms) * 10_000)?;
            self.sink.WriteSample(self.stream, &sample)?;
        }
        Ok(())
    }

    pub fn finish(self) -> Result<()> {
        unsafe { self.sink.Finalize()? };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mp4_roundtrip_keeps_orientation_channels_and_time() -> Result<()> {
        let path = std::env::temp_dir().join(format!("asciify-тест-{}.mp4", std::process::id()));
        let writer = Mp4Writer::new(&path, 320, 240, 25)?;
        let mut pixels = [255, 0, 0, 255].repeat(320 * 120);
        pixels.extend([0, 0, 255, 255].repeat(320 * 120));
        for i in 0..5 {
            writer.write(&pixels, i * 40, 40)?;
        }
        writer.finish()?;
        let mut source = crate::MediaSource::open_with_decoder(&path, true)?;
        let mut frames = vec![];
        while let Some(meta) = source.decode_into(&mut pixels)? {
            frames.push(meta.pts_ms);
        }
        drop(source);
        std::fs::remove_file(path)?;
        assert_eq!(frames, [0, 40, 80, 120, 160]);
        assert!(pixels[0] > 200 && pixels[2] < 30, "{:?}", &pixels[..4]);
        Ok(())
    }
}

use std::path::Path;

use anyhow::{Context, Result};

use crate::FrameMeta;

pub(crate) struct ImageSource {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    emitted: bool,
}

impl ImageSource {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let image = image::ImageReader::open(path)
            .with_context(|| format!("cannot open {}", path.display()))?
            .with_guessed_format()
            .with_context(|| format!("cannot identify image format for {}", path.display()))?
            .decode()
            .with_context(|| format!("cannot decode image {}", path.display()))?;
        let rgba = image.to_rgba8();
        let width = rgba.width();
        let height = rgba.height();
        if width == 0 || height == 0 {
            anyhow::bail!("image {} has zero dimensions", path.display());
        }
        Ok(Self {
            rgba: rgba.into_raw(),
            width,
            height,
            emitted: false,
        })
    }

    pub(crate) fn decode_into(&mut self, out: &mut Vec<u8>) -> Result<Option<FrameMeta>> {
        if self.emitted {
            return Ok(None);
        }
        out.clear();
        out.extend_from_slice(&self.rgba);
        self.emitted = true;
        Ok(Some(FrameMeta {
            width: self.width,
            height: self.height,
            pts_ms: 0,
            duration_ms: 0,
        }))
    }

    pub(crate) fn restart(&mut self) {
        self.emitted = false;
    }
}

//! H.264 decoding through Windows Media Foundation Source Reader.
//!
//! The native NV12 output is the preferred path. A slower RGB32 path is tried
//! automatically as a fallback for environments where NV12 negotiation or the
//! in-process converter is not suitable.

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION,
    D3D11_TEX2D_VPIV, D3D11_TEX2D_VPOV, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_STAGING, D3D11_VIDEO_PROCESSOR_CONTENT_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_STREAM,
    D3D11_VIDEO_USAGE_PLAYBACK_NORMAL, D3D11_VPIV_DIMENSION_TEXTURE2D,
    D3D11_VPOV_DIMENSION_TEXTURE2D, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext,
    ID3D11Multithread, ID3D11Texture2D, ID3D11VideoContext, ID3D11VideoDevice,
    ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator, ID3D11VideoProcessorInputView,
    ID3D11VideoProcessorOutputView,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_NV12, DXGI_RATIONAL, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIAdapter;
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFDXGIBuffer, IMFDXGIDeviceManager, IMFMediaBuffer, IMFMediaType, IMFSample,
    IMFSourceReader, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE,
    MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
    MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_D3D_MANAGER,
    MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READERF_ERROR, MF_VERSION, MFCreateAttributes,
    MFCreateDXGIDeviceManager, MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Video,
    MFSTARTUP_LITE, MFShutdown, MFStartup, MFVideoFormat_NV12, MFVideoFormat_RGB32,
    MFVideoInterlace_Progressive,
};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Variant::VT_I8;
use windows::core::{BOOL, GUID, Interface, PCWSTR};

use crate::FrameMeta;

/// Keeps COM and Media Foundation alive. Declared after the reader in
/// `VideoSource`; `VideoSource::drop` releases the reader before this guard.
pub(super) struct MfGuard {
    mf_started: bool,
    com_initialized: bool,
}

impl MfGuard {
    pub(super) fn new() -> Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .context("CoInitializeEx(MTA) failed for Media Foundation")?;
        let mut guard = Self {
            mf_started: false,
            com_initialized: true,
        };
        if let Err(error) = unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE) } {
            unsafe { CoUninitialize() };
            guard.com_initialized = false;
            return Err(error).context("MFStartup failed; Media Foundation may be unavailable");
        }
        guard.mf_started = true;
        Ok(guard)
    }
}

impl Drop for MfGuard {
    fn drop(&mut self) {
        if self.mf_started {
            unsafe {
                let _ = MFShutdown();
            }
            self.mf_started = false;
        }
        if self.com_initialized {
            unsafe { CoUninitialize() };
            self.com_initialized = false;
        }
    }
}

struct HardwareResources {
    width: u32,
    texture_height: u32,
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    output_texture: ID3D11Texture2D,
    output_view: ID3D11VideoProcessorOutputView,
    staging: ID3D11Texture2D,
}

/// DXVA decoding through the Source Reader's D3D11 device manager. Decoded
/// samples are NV12 texture-array slices; the D3D11 Video Processor copies
/// the active slice into a single-slice NV12 texture, from which a matching
/// staging texture is readable by the CPU. Multithread protection is required:
/// without it the driver synchronously blocks when Video Processor methods
/// run on a device also used by the Media Foundation decoder MFT.
struct HardwareVideo {
    manager: IMFDXGIDeviceManager,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    video_device: ID3D11VideoDevice,
    video_context: ID3D11VideoContext,
    resources: Option<HardwareResources>,
}

impl HardwareVideo {
    fn new() -> Result<Self> {
        let mut reset_token = 0u32;
        let mut manager: Option<IMFDXGIDeviceManager> = None;
        unsafe { MFCreateDXGIDeviceManager(&mut reset_token, &mut manager) }
            .context("MFCreateDXGIDeviceManager failed")?;
        let manager = manager.context("MFCreateDXGIDeviceManager returned no manager")?;
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        unsafe {
            D3D11CreateDevice(
                None::<&IDXGIAdapter>,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        }
        .context("D3D11CreateDevice(VIDEO_SUPPORT) failed")?;
        let device = device.context("D3D11CreateDevice returned no device")?;
        let context = context.context("D3D11CreateDevice returned no immediate context")?;
        let multithread: ID3D11Multithread = device
            .cast()
            .context("D3D11 device has no multithread interface")?;
        let _ = unsafe { multithread.SetMultithreadProtected(true) };
        unsafe { manager.ResetDevice(&device, reset_token) }
            .context("IMFDXGIDeviceManager::ResetDevice failed")?;
        let video_device: ID3D11VideoDevice = device
            .cast()
            .context("D3D11 device has no video interface")?;
        let video_context: ID3D11VideoContext = context
            .cast()
            .context("D3D11 context has no video interface")?;
        Ok(Self {
            manager,
            device,
            context,
            video_device,
            video_context,
            resources: None,
        })
    }

    fn ensure_resources(&mut self, width: u32, texture_height: u32) -> Result<()> {
        if let Some(resources) = &self.resources
            && resources.width == width
            && resources.texture_height == texture_height
        {
            return Ok(());
        }
        self.resources = None;
        let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat:
                windows::Win32::Graphics::Direct3D11::D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: DXGI_RATIONAL {
                Numerator: 30,
                Denominator: 1,
            },
            InputWidth: width,
            InputHeight: texture_height,
            OutputFrameRate: DXGI_RATIONAL {
                Numerator: 30,
                Denominator: 1,
            },
            OutputWidth: width,
            OutputHeight: texture_height,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        let enumerator: ID3D11VideoProcessorEnumerator =
            unsafe { self.video_device.CreateVideoProcessorEnumerator(&content) }
                .context("CreateVideoProcessorEnumerator failed")?;
        let processor: ID3D11VideoProcessor =
            unsafe { self.video_device.CreateVideoProcessor(&enumerator, 0) }
                .context("CreateVideoProcessor failed")?;
        let output_desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: texture_height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_NV12,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut output_option: Option<ID3D11Texture2D> = None;
        unsafe {
            self.device
                .CreateTexture2D(&output_desc, None, Some(&mut output_option))
        }
        .context("CreateTexture2D(NV12 Video Processor output) failed")?;
        let output_texture = output_option.context("no Video Processor output texture")?;
        let output_view_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
            Anonymous:
                windows::Win32::Graphics::Direct3D11::D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
                },
        };
        let mut output_view_option: Option<ID3D11VideoProcessorOutputView> = None;
        unsafe {
            self.video_device.CreateVideoProcessorOutputView(
                &output_texture,
                &enumerator,
                &output_view_desc,
                Some(&mut output_view_option),
            )
        }
        .context("CreateVideoProcessorOutputView failed")?;
        let output_view = output_view_option.context("no Video Processor output view")?;
        let mut staging_desc = output_desc;
        staging_desc.Usage = D3D11_USAGE_STAGING;
        staging_desc.BindFlags = 0;
        staging_desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        let mut staging_option: Option<ID3D11Texture2D> = None;
        unsafe {
            self.device
                .CreateTexture2D(&staging_desc, None, Some(&mut staging_option))
        }
        .context("CreateTexture2D(NV12 staging) failed")?;
        let staging = staging_option.context("no Video Processor staging texture")?;
        self.resources = Some(HardwareResources {
            width,
            texture_height,
            enumerator,
            processor,
            output_texture,
            output_view,
            staging,
        });
        Ok(())
    }

    fn copy_sample_into(
        &mut self,
        texture: &ID3D11Texture2D,
        desc: &D3D11_TEXTURE2D_DESC,
        subresource: u32,
        width: u32,
        height: u32,
        out: &mut Vec<u8>,
    ) -> Result<()> {
        if desc.Format != DXGI_FORMAT_NV12 {
            bail!(
                "hardware decoder returned unsupported texture format {:?}",
                desc.Format
            );
        }
        if desc.Width < width || desc.Height < height {
            bail!(
                "hardware texture {}x{} is smaller than video {}x{}",
                desc.Width,
                desc.Height,
                width,
                height
            );
        }
        self.ensure_resources(desc.Width, desc.Height)?;
        let resources = self
            .resources
            .as_ref()
            .context("hardware resources missing")?;
        let array_size = desc.ArraySize.max(1);
        let input_view_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous:
                windows::Win32::Graphics::Direct3D11::D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPIV {
                        MipSlice: subresource / array_size,
                        ArraySlice: subresource % array_size,
                    },
                },
            ..Default::default()
        };
        let mut input_view_option: Option<ID3D11VideoProcessorInputView> = None;
        unsafe {
            self.video_device.CreateVideoProcessorInputView(
                texture,
                &resources.enumerator,
                &input_view_desc,
                Some(&mut input_view_option),
            )
        }
        .context("CreateVideoProcessorInputView failed")?;
        let input_view = input_view_option.context("no Video Processor input view")?;
        let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: BOOL(1),
            pInputSurface: std::mem::ManuallyDrop::new(Some(input_view)),
            ..Default::default()
        };
        let blt_result = unsafe {
            self.video_context.VideoProcessorBlt(
                &resources.processor,
                &resources.output_view,
                0,
                std::slice::from_ref(&stream),
            )
        };
        // The FFI struct uses ManuallyDrop for the COM input view.
        unsafe { std::mem::ManuallyDrop::drop(&mut stream.pInputSurface) };
        blt_result.context("ID3D11VideoContext::VideoProcessorBlt failed")?;
        unsafe {
            self.context
                .CopyResource(&resources.staging, &resources.output_texture)
        };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            self.context
                .Map(&resources.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
        }
        .context("ID3D11DeviceContext::Map(hardware staging) failed")?;
        let conversion = (|| -> Result<()> {
            if mapped.pData.is_null() {
                bail!("hardware staging texture mapped to a null pointer");
            }
            let stride = mapped.RowPitch as usize;
            let byte_len = stride
                .checked_mul(resources.texture_height as usize)
                .and_then(|bytes| bytes.checked_mul(3))
                .map(|bytes| bytes / 2)
                .context("hardware staging texture is too large")?;
            let bytes = unsafe { std::slice::from_raw_parts(mapped.pData.cast::<u8>(), byte_len) };
            convert_nv12_strided(bytes, stride, width as usize, height as usize, out)
        })();
        unsafe { self.context.Unmap(&resources.staging, 0) };
        conversion
    }
}

pub(crate) struct VideoSource {
    // Option lets Drop release every COM object before MfGuard shuts MF/COM down.
    reader: Option<IMFSourceReader>,
    path: PathBuf,
    width: u32,
    height: u32,
    rgb32_stride: i32,
    native_nv12: bool,
    hardware: Option<HardwareVideo>,
    first_pts_ms: Option<u64>,
    end_reached: bool,
    guard: Option<MfGuard>,
}

impl VideoSource {
    pub(crate) fn open(path: &Path, software_only: bool) -> Result<Self> {
        if !software_only && std::env::var_os("ASCIIFY_DISABLE_HARDWARE_DECODE").is_none() {
            match Self::open_mode(path, true, true) {
                Ok(source) => return Ok(source),
                Err(hardware_error) => {
                    return Self::open_software(path).map_err(|software_error| {
                        software_error
                            .context(format!("hardware decode path failed: {hardware_error:#}"))
                    });
                }
            }
        }
        Self::open_software(path)
    }

    fn open_software(path: &Path) -> Result<Self> {
        match Self::open_mode(path, true, false) {
            Ok(source) => Ok(source),
            Err(nv12_error) => match Self::open_mode(path, false, false) {
                Ok(source) => Ok(source),
                Err(rgb_error) => Err(nv12_error.context(format!(
                    "software NV12 path failed; software RGB32 fallback also failed: {rgb_error:#}"
                ))),
            },
        }
    }

    pub(crate) fn hardware(&self) -> bool {
        self.hardware.is_some()
    }

    fn open_mode(path: &Path, native_nv12: bool, hardware: bool) -> Result<Self> {
        let guard = MfGuard::new()?;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let hardware = if hardware {
            Some(HardwareVideo::new()?)
        } else {
            None
        };
        let reader = if let Some(hardware) = hardware.as_ref() {
            let mut attributes: Option<IMFAttributes> = None;
            unsafe { MFCreateAttributes(&mut attributes, 2) }
                .context("MFCreateAttributes for hardware decoding failed")?;
            let attributes = attributes.context("MFCreateAttributes returned null")?;
            unsafe {
                attributes
                    .SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &hardware.manager)
                    .context("could not enable Source Reader D3D device manager")?;
                attributes
                    .SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)
                    .context("could not enable hardware transforms")?;
            }
            unsafe { MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), &attributes) }
                .with_context(|| {
                    format!(
                        "cannot create hardware-accelerated Source Reader for {}",
                        path.display()
                    )
                })?
        } else if native_nv12 {
            unsafe { MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), None::<&IMFAttributes>) }
                .with_context(|| format!("cannot create Source Reader for {}", path.display()))?
        } else {
            let mut attributes: Option<IMFAttributes> = None;
            unsafe { MFCreateAttributes(&mut attributes, 1) }
                .context("MFCreateAttributes failed")?;
            let attributes = attributes.context("MFCreateAttributes returned null")?;
            unsafe {
                attributes
                    .SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)
                    .context("could not enable Source Reader video processing")?;
            }
            unsafe { MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), &attributes) }
                .with_context(|| format!("cannot create Source Reader for {}", path.display()))?
        };

        let first_video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        unsafe {
            reader
                .SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)
                .context("could not disable all streams")?;
            reader
                .SetStreamSelection(first_video, true)
                .context("could not select first video stream")?;
        }
        let native: IMFMediaType = unsafe { reader.GetNativeMediaType(first_video, 0) }
            .context("no native video media type; only H.264 video streams are supported")?;
        let frame_size = unsafe { native.GetUINT64(&MF_MT_FRAME_SIZE) }
            .context("native video media type has no frame size")?;
        let width = (frame_size >> 32) as u32;
        let height = (frame_size & 0xFFFF_FFFF) as u32;
        if width == 0 || height == 0 {
            bail!("invalid video frame size {width}x{height}");
        }

        let output_type = unsafe { MFCreateMediaType() }.context("MFCreateMediaType failed")?;
        unsafe {
            output_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            output_type.SetGUID(
                &MF_MT_SUBTYPE,
                if native_nv12 {
                    &MFVideoFormat_NV12
                } else {
                    &MFVideoFormat_RGB32
                },
            )?;
            output_type.SetUINT64(&MF_MT_FRAME_SIZE, frame_size)?;
            output_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            reader
                .SetCurrentMediaType(first_video, None, &output_type)
                .with_context(|| {
                    format!(
                        "Source Reader rejected {} output",
                        if native_nv12 { "NV12" } else { "RGB32" }
                    )
                })?;
        }
        let current: IMFMediaType = unsafe { reader.GetCurrentMediaType(first_video) }
            .context("could not read negotiated video media type")?;
        let actual_subtype = unsafe { current.GetGUID(&MF_MT_SUBTYPE) }.unwrap_or_default();
        if native_nv12 && actual_subtype != MFVideoFormat_NV12 {
            bail!("Source Reader did not negotiate NV12 output");
        }
        if !native_nv12 && actual_subtype != MFVideoFormat_RGB32 {
            bail!("Source Reader did not negotiate RGB32 output");
        }
        let rgb32_stride = if native_nv12 {
            0
        } else {
            unsafe { current.GetUINT32(&MF_MT_DEFAULT_STRIDE) }
                .map(|value| value as i32)
                .unwrap_or(width as i32 * 4)
        };
        Ok(Self {
            reader: Some(reader),
            path: path.to_path_buf(),
            width,
            height,
            rgb32_stride,
            native_nv12,
            hardware,
            first_pts_ms: None,
            end_reached: false,
            guard: Some(guard),
        })
    }

    pub(crate) fn decode_into(&mut self, out: &mut Vec<u8>) -> Result<Option<FrameMeta>> {
        if self.hardware.is_none() {
            return self.decode_current_into(out);
        }
        match self.decode_current_into(out) {
            Ok(meta) => Ok(meta),
            Err(hardware_error) => {
                let mut replacement = Self::open_software(&self.path)
                    .context("hardware decode failed and software fallback could not open")?;
                let meta = replacement.decode_current_into(out).with_context(|| {
                    format!(
                        "hardware decode failed ({hardware_error:#}); software fallback decode also failed"
                    )
                })?;
                *self = replacement;
                Ok(meta)
            }
        }
    }

    fn decode_current_into(&mut self, out: &mut Vec<u8>) -> Result<Option<FrameMeta>> {
        if self.end_reached {
            return Ok(None);
        }
        let first_video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        for _attempt in 0..64 {
            let mut actual_stream = 0u32;
            let mut flags = 0u32;
            let mut timestamp = 0i64;
            let mut sample: Option<IMFSample> = None;
            unsafe {
                self.reader
                    .as_ref()
                    .context("video reader is closed")?
                    .ReadSample(
                        first_video,
                        0,
                        Some(&mut actual_stream),
                        Some(&mut flags),
                        Some(&mut timestamp),
                        Some(&mut sample),
                    )
                    .context("IMFSourceReader::ReadSample failed")?;
            }
            let _ = actual_stream;
            if flags & (MF_SOURCE_READERF_ERROR.0 as u32) != 0 {
                bail!("Media Foundation reported a decoding error");
            }
            let end_of_stream = flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0;
            let Some(sample) = sample else {
                if end_of_stream {
                    self.end_reached = true;
                    return Ok(None);
                }
                continue;
            };
            if end_of_stream {
                // The last sample can arrive together with ENDOFSTREAM; return
                // it now and report end on the following call.
                self.end_reached = true;
            }
            let duration_ms = unsafe { sample.GetSampleDuration() }
                .ok()
                .map(|ticks| ((ticks.max(0) as u64 + 5_000) / 10_000).max(1) as u32);
            if let Some(hardware) = self.hardware.as_mut() {
                decode_hardware_sample(hardware, &sample, self.width, self.height, out)?;
            } else {
                let buffer = unsafe { sample.ConvertToContiguousBuffer() }
                    .context("video sample has no contiguous buffer")?;
                let mut data_ptr: *mut u8 = std::ptr::null_mut();
                let mut max_length = 0u32;
                let mut current_length = 0u32;
                unsafe {
                    buffer
                        .Lock(
                            &mut data_ptr,
                            Some(&mut max_length),
                            Some(&mut current_length),
                        )
                        .context("IMFMediaBuffer::Lock failed")?;
                }
                let conversion = (|| -> Result<()> {
                    if data_ptr.is_null() || current_length == 0 {
                        bail!("Media Foundation returned an empty video buffer");
                    }
                    let bytes = unsafe {
                        std::slice::from_raw_parts(data_ptr as *const u8, current_length as usize)
                    };
                    if self.native_nv12 {
                        convert_nv12(bytes, self.width as usize, self.height as usize, out)
                    } else {
                        convert_rgb32(
                            bytes,
                            self.width as usize,
                            self.height as usize,
                            self.rgb32_stride,
                            out,
                        )
                    }
                })();
                unsafe {
                    let _ = buffer.Unlock();
                }
                conversion?;
            }
            let duration_ms = duration_ms.unwrap_or(0);
            // Some decoders (including Media Foundation on the stage 1 MP4)
            // assign the first sample a small positive timestamp. Normalize it
            // to zero so loop duration and the first-frame deadline are exact.
            let raw_pts_ms = timestamp.max(0) as u64 / 10_000;
            let first_pts = *self.first_pts_ms.get_or_insert(raw_pts_ms);
            return Ok(Some(FrameMeta {
                width: self.width,
                height: self.height,
                pts_ms: raw_pts_ms.saturating_sub(first_pts),
                duration_ms,
            }));
        }
        bail!("Media Foundation returned no usable video samples after 64 attempts")
    }

    #[allow(clippy::field_reassign_with_default)]
    fn set_position_ticks(&mut self, ticks: i64) -> Result<()> {
        let mut value = PROPVARIANT_0_0::default();
        value.vt = VT_I8;
        value.Anonymous.hVal = ticks;
        let position = PROPVARIANT {
            Anonymous: PROPVARIANT_0 {
                Anonymous: std::mem::ManuallyDrop::new(value),
            },
        };
        unsafe {
            self.reader
                .as_ref()
                .context("video reader is closed")?
                .SetCurrentPosition(&GUID::from_u128(0), &position)
        }
        .context("IMFSourceReader::SetCurrentPosition failed")
    }

    pub(crate) fn restart(&mut self) -> Result<()> {
        let result = self.set_position_ticks(0);
        if result.is_ok() {
            self.first_pts_ms = None;
            self.end_reached = false;
            return Ok(());
        }
        // Some drivers do not support in-place rewind. Rebuild the Source
        // Reader while keeping the previous one alive until the new one works.
        let replacement = Self::open(&self.path, !self.hardware())
            .context("video rewind and reopen both failed")?;
        *self = replacement;
        Ok(())
    }

    /// Seek to `target_ms` relative to the start of the video and return the
    /// first decoded frame whose normalized PTS is at or after that target.
    /// Media Foundation seeks to a keyframe; frames between the keyframe and
    /// the target are decoded and discarded so the displayed timeline does
    /// not skip or repeat anything after a pause.
    pub(crate) fn seek_into(
        &mut self,
        target_ms: u64,
        out: &mut Vec<u8>,
    ) -> Result<Option<FrameMeta>> {
        if target_ms == 0 && self.first_pts_ms.is_none() && !self.end_reached {
            return self.decode_into(out);
        }
        if self.first_pts_ms.is_none() {
            // Establish the original first-sample timestamp once. Without it
            // MF timestamps after a seek cannot be mapped back to the loop's
            // zero-based PTS timeline. Decode into a temporary buffer only
            // while establishing this baseline; it is freed at function exit.
            let mut scratch = Vec::new();
            let _ = self
                .decode_into(&mut scratch)
                .context("could not read the video's initial PTS before seeking")?;
        }
        let base_ms = self.first_pts_ms.context("video has no initial PTS")?;
        let seek_ticks = base_ms
            .saturating_add(target_ms)
            .saturating_mul(10_000)
            .min(i64::MAX as u64) as i64;
        if self.set_position_ticks(seek_ticks).is_err() {
            // Some drivers reject absolute seeks. Reopen and walk from the
            // start; this preserves frame-exact restoration at the cost of
            // more work only on those drivers.
            *self = Self::open(&self.path, !self.hardware())
                .context("video seek and reopen both failed")?;
        } else {
            self.end_reached = false;
        }
        loop {
            match self.decode_into(out)? {
                Some(meta) if meta.pts_ms >= target_ms => return Ok(Some(meta)),
                Some(_) => continue,
                None => return Ok(None),
            }
        }
    }
}

impl Drop for VideoSource {
    fn drop(&mut self) {
        // Explicitly release the Source Reader and its COM objects while the
        // MfGuard below is still active.
        self.reader = None;
        self.hardware = None;
        self.guard = None;
    }
}

fn decode_hardware_sample(
    hardware: &mut HardwareVideo,
    sample: &IMFSample,
    width: u32,
    height: u32,
    out: &mut Vec<u8>,
) -> Result<()> {
    let buffer: IMFMediaBuffer = unsafe { sample.GetBufferByIndex(0) }
        .context("hardware-decoded sample has no media buffer")?;
    let dxgi: IMFDXGIBuffer = buffer
        .cast()
        .context("hardware-decoded sample buffer is not a DXGI buffer")?;
    let mut resource: *mut std::ffi::c_void = std::ptr::null_mut();
    unsafe { dxgi.GetResource(&ID3D11Texture2D::IID, &mut resource) }
        .context("IMFDXGIBuffer::GetResource(ID3D11Texture2D) failed")?;
    if resource.is_null() {
        bail!("IMFDXGIBuffer::GetResource returned a null texture");
    }
    let texture = unsafe { ID3D11Texture2D::from_raw(resource) };
    let subresource = unsafe { dxgi.GetSubresourceIndex() }.unwrap_or(0);
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { texture.GetDesc(&mut desc) };
    hardware.copy_sample_into(&texture, &desc, subresource, width, height, out)
}

fn convert_nv12(bytes: &[u8], width: usize, height: usize, out: &mut Vec<u8>) -> Result<()> {
    convert_nv12_strided(bytes, width, width, height, out)
}

fn convert_nv12_strided(
    bytes: &[u8],
    stride: usize,
    width: usize,
    height: usize,
    out: &mut Vec<u8>,
) -> Result<()> {
    if !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        bail!("NV12 path requires even frame dimensions, got {width}x{height}");
    }
    if stride < width {
        bail!("NV12 stride {stride} is smaller than frame width {width}");
    }
    let frame_bytes = stride * 3 / 2;
    if frame_bytes == 0
        || bytes.len() < frame_bytes * height
        || !bytes.len().is_multiple_of(frame_bytes)
    {
        bail!(
            "unexpected NV12 buffer layout: len={} stride={stride} frame={}x{}",
            bytes.len(),
            width,
            height
        );
    }
    let padded_rows = bytes.len() / frame_bytes;
    let uv_start = stride * padded_rows;
    if padded_rows < height || bytes.len() < uv_start + stride * (height / 2) {
        bail!("NV12 buffer is too small for a {width}x{height} frame");
    }
    // Each chroma pair covers four luma samples. Preserve the BT.709
    // rounding and skip padding without clearing the entire frame on reuse.
    out.resize(width * height * 4, 255);
    let (lumas, chroma) = bytes.split_at(uv_start);
    for ((rows, uv), dst) in lumas
        .chunks_exact(2 * stride)
        .zip(chroma.chunks_exact(stride))
        .zip(out.chunks_exact_mut(8 * width))
    {
        let (top, bottom) = dst.split_at_mut(4 * width);
        for (pair, (a, b)) in top
            .as_chunks_mut::<8>()
            .0
            .iter_mut()
            .zip(bottom.as_chunks_mut::<8>().0.iter_mut())
            .enumerate()
        {
            let x = 2 * pair;
            let u = uv[x] as f32 - 128.;
            let v = uv[x + 1] as f32 - 128.;
            let rgba = |y: u8| {
                let luma = (y as f32 - 16.) * 1.164_384;
                [
                    (luma + 1.792_741 * v) as u8,
                    (luma - 0.213_249 * u - 0.532_909 * v) as u8,
                    (luma + 2.112_402 * u) as u8,
                    255,
                ]
            };
            a[..4].copy_from_slice(&rgba(rows[x]));
            a[4..].copy_from_slice(&rgba(rows[x + 1]));
            b[..4].copy_from_slice(&rgba(rows[stride + x]));
            b[4..].copy_from_slice(&rgba(rows[stride + x + 1]));
        }
    }
    Ok(())
}

fn convert_rgb32(
    bytes: &[u8],
    width: usize,
    height: usize,
    stride: i32,
    out: &mut Vec<u8>,
) -> Result<()> {
    let abs_stride = if stride == 0 {
        width * 4
    } else {
        stride.unsigned_abs() as usize
    };
    let row_bytes = width * 4;
    if abs_stride < row_bytes || bytes.len() < abs_stride * height {
        bail!(
            "unexpected RGB32 buffer layout: len={} stride={} frame={}x{}",
            bytes.len(),
            abs_stride,
            width,
            height
        );
    }
    out.clear();
    out.resize(row_bytes * height, 255);
    let top_down = stride >= 0;
    for y in 0..height {
        let source_row = if top_down { y } else { height - 1 - y };
        let source_start = source_row * abs_stride;
        let dest_start = y * row_bytes;
        for x in 0..width {
            let source = source_start + x * 4;
            let dest = dest_start + x * 4;
            out[dest] = bytes[source + 2];
            out[dest + 1] = bytes[source + 1];
            out[dest + 2] = bytes[source];
        }
    }
    Ok(())
}

#[test]
fn padded_nv12_reuses_output_and_preserves_pixel_values() {
    let mut dst = vec![0; 32];
    let mut src = vec![123; 36];
    src[..4].copy_from_slice(&[16, 235, 16, 235]);
    src[6..10].copy_from_slice(&[235, 16, 235, 16]);
    src[24..28].copy_from_slice(&[128, 128, 255, 0]);
    convert_nv12_strided(&src, 6, 4, 2, &mut dst).unwrap();
    assert_eq!(&dst[..8], &[0, 0, 0, 255, 255, 255, 255, 255]);
    assert_eq!(&dst[8..12], &[0, 41, 255, 255]);
    assert_eq!(&dst[16..20], &dst[4..8]);
    assert_eq!(&dst[28..32], &dst[8..12]);
    assert!(convert_nv12_strided(&src[..23], 6, 4, 2, &mut dst).is_err());
}

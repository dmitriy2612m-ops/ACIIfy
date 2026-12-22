//! Local playback endpoint only. Discard samples after accumulating band energy.
use anyhow::{Result, bail, ensure};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

pub(super) struct Loopback {
    capture: IAudioCaptureClient,
    client: IAudioClient,
    _apartment: Apartment,
    channels: usize,
    float: bool,
    analyzer: Analyzer,
}

impl Drop for Loopback {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

impl Loopback {
    pub fn open() -> Result<Self> {
        // COM is initialized on the worker thread and outlives both clients.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let apartment = Apartment;
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = client.GetMixFormat()?;
            ensure!(!format.is_null(), "no loopback format");
            let info = *format;
            let mut tag = u32::from(info.wFormatTag);
            if tag == 65534 && info.cbSize >= 22 {
                tag = (*format.cast::<WAVEFORMATEXTENSIBLE>()).SubFormat.data1;
            }
            let init = client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                2_000_000,
                0,
                format,
                None,
            );
            CoTaskMemFree(Some(format.cast()));
            init?;
            let bits = info.wBitsPerSample;
            let float = match (tag, bits) {
                (3, 32) => true,
                (1, 16) => false,
                _ => bail!("unsupported playback format {tag}, {bits} bits"),
            };
            let channels = info.nChannels as usize;
            ensure!(
                channels > 0
                    && info.nBlockAlign as usize == channels * usize::from(bits / 8)
                    && info.nSamplesPerSec > 0,
                "invalid loopback layout"
            );
            let capture = client.GetService::<IAudioCaptureClient>()?;
            client.Start()?;
            Ok(Self {
                capture,
                client,
                _apartment: apartment,
                channels,
                float,
                analyzer: Analyzer::new(info.nSamplesPerSec),
            })
        }
    }

    pub fn levels(&mut self) -> Result<[f32; 9]> {
        let mut energy = [0.; 9];
        let mut frames = 0usize;
        // Bound time in capture if the system has fallen behind. Each buffer is
        // owned by WASAPI until the corresponding ReleaseBuffer.
        for _ in 0..32 {
            if unsafe { self.capture.GetNextPacketSize()? } == 0 {
                break;
            }
            let mut data = std::ptr::null_mut();
            let mut count = 0;
            let mut flags = 0;
            unsafe {
                self.capture
                    .GetBuffer(&mut data, &mut count, &mut flags, None, None)?;
            }
            if count == 0 {
                break;
            }
            if !data.is_null() && flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 {
                let bytes_per_sample = if self.float { 4 } else { 2 };
                let stride = self.channels * bytes_per_sample;
                let bytes = unsafe { std::slice::from_raw_parts(data, count as usize * stride) };
                for frame in bytes.chunks_exact(stride) {
                    let mono = if self.float {
                        frame
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .map(|&v| f32::from_le_bytes(v))
                            .sum::<f32>()
                    } else {
                        frame
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|&v| f32::from(i16::from_le_bytes(v)) / 32768.)
                            .sum::<f32>()
                    } / self.channels as f32;
                    if mono.is_finite() {
                        self.analyzer.add(mono.clamp(-1., 1.), &mut energy);
                    }
                }
            }
            unsafe {
                self.capture.ReleaseBuffer(count)?;
            }
            frames += count as usize;
        }
        Ok(energy.map(|v| (v / frames.max(1) as f32).sqrt()))
    }
}

// Adjacent one-pole low-pass differences form eight octave-like bands.
struct Analyzer {
    alpha: [f32; 7],
    low: [f32; 7],
}

impl Analyzer {
    fn new(rate: u32) -> Self {
        Self {
            alpha: [85., 180., 360., 720., 1440., 2880., 5760.]
                .map(|hz| 1. - (-std::f32::consts::TAU * hz / rate as f32).exp()),
            low: [0.; 7],
        }
    }
    fn add(&mut self, sample: f32, energy: &mut [f32; 9]) {
        let mut prev = 0.;
        for ((low, alpha), dst) in self.low.iter_mut().zip(self.alpha).zip(energy.iter_mut()) {
            *low += alpha * (sample - *low);
            *dst += (*low - prev) * (*low - prev);
            prev = *low;
        }
        energy[7] += (sample - prev) * (sample - prev);
        energy[8] += sample * sample;
    }
}

#[test]
fn separates_bass_and_treble() {
    let tone = |hz: f32| {
        let mut analyzer = Analyzer::new(48000);
        let mut energy = [0.; 9];
        for i in 0..4800 {
            analyzer.add(
                (std::f32::consts::TAU * hz * i as f32 / 48000.).sin(),
                &mut energy,
            );
        }
        energy
    };
    let bass = tone(55.);
    let high = tone(9600.);
    assert!(bass[0] > high[0] * 10. && high[7] > bass[7] * 10.);
    assert!((bass[8] - 2400.).abs() < 1.);
}

#[test]
#[ignore = "requires an active Windows playback endpoint"]
fn opens_default_playback_endpoint() {
    let mut device = Loopback::open().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(80));
    assert!(device.levels().unwrap().iter().all(|v| v.is_finite()));
}

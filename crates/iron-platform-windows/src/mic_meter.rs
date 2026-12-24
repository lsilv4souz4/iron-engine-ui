//! Microphone level of a dictation session.
//!
//! `Windows.Media.SpeechRecognition` reports no level, so while a session
//! listens its worker thread also opens the default capture endpoint
//! (`eCapture`, `eConsole`) in WASAPI shared mode, next to the recognizer's
//! own capture, and reads it at about the frame cadence
//! ([`METER_PERIOD`]). Each read drains the packets captured since the last
//! one and turns them into a `0..1` level
//! ([`iron_platform::speech::level_from_samples`]); a
//! [`LevelThrottle`] drops readings the ring would not show. The meter
//! exists only while listening: the worker drops it on stop, cancel and end,
//! so nothing runs at rest.
//!
//! The meter must live on a thread in the COM multithreaded apartment (the
//! session worker is one).

use std::time::Duration;

use iron_platform::speech::{level_from_samples, LevelThrottle};
use windows::Win32::Media::Audio::{
    eCapture, eConsole, EDataFlow, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, WAVEFORMATEX,
    WAVEFORMATEXTENSIBLE,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};

use crate::speech_map::{self, CaptureSamples};

/// How often the worker reads the meter while listening (about 30 Hz).
pub(crate) const METER_PERIOD: Duration = Duration::from_millis(33);

/// Capture buffer length (100 ns units): 200 ms, room for a late read.
const BUFFER_HNS: i64 = 2_000_000;

/// Shared-mode capture of the default microphone, read for its level.
pub(crate) struct MicMeter {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    layout: CaptureSamples,
    /// Bytes per frame (all channels).
    block: usize,
    throttle: LevelThrottle,
    samples: Vec<f32>,
}

impl MicMeter {
    /// Opens and starts the capture; `None` without a microphone or with a
    /// mix format the meter does not read (the session then has no level).
    pub(crate) fn open() -> Option<Self> {
        Self::open_endpoint(eCapture, 0)
    }

    /// Opens the default endpoint of `flow` with the stream `flags` (the
    /// manual test reads the speakers in loopback when no microphone exists).
    fn open_endpoint(flow: EDataFlow, flags: u32) -> Option<Self> {
        // SAFETY: COM is initialized on this thread (the session worker
        // entered the MTA); the class id and context are constants.
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.ok()?;
        // SAFETY: plain COM calls on live interfaces of this thread.
        let device = unsafe { enumerator.GetDefaultAudioEndpoint(flow, eConsole) }.ok()?;
        // SAFETY: as above; no activation parameters.
        let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }.ok()?;
        // SAFETY: GetMixFormat returns a CoTaskMemAlloc'd format, read here
        // and freed once below.
        let format = unsafe { client.GetMixFormat() }.ok()?;
        if format.is_null() {
            return None;
        }
        let parsed = read_format(format);
        let initialized = parsed.map(|_| {
            // SAFETY: `format` is the endpoint's own mix format, valid until
            // the free below; shared mode with no flags.
            unsafe {
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, BUFFER_HNS, 0, format, None)
            }
        });
        // SAFETY: frees the block GetMixFormat allocated; not used after.
        unsafe { CoTaskMemFree(Some(format.cast_const().cast())) };
        let (layout, block) = parsed?;
        initialized?.ok()?;
        // SAFETY: the client is initialized; the service is its capture side.
        let capture: IAudioCaptureClient = unsafe { client.GetService() }.ok()?;
        // SAFETY: starts the stream of the initialized client.
        unsafe { client.Start() }.ok()?;
        Some(Self {
            client,
            capture,
            layout,
            block,
            throttle: LevelThrottle::new(),
            samples: Vec::new(),
        })
    }

    /// Drains what was captured since the last read; `Ok(Some(level))` when
    /// the level moved enough to be sent, `Err` when the device went away
    /// (the session goes on without a level).
    pub(crate) fn read(&mut self) -> windows::core::Result<Option<f32>> {
        self.samples.clear();
        loop {
            // SAFETY: COM call on the started capture client.
            let packet = unsafe { self.capture.GetNextPacketSize() }?;
            if packet == 0 {
                break;
            }
            let mut data: *mut u8 = std::ptr::null_mut();
            let mut frames = 0_u32;
            let mut flags = 0_u32;
            // SAFETY: out-pointers to locals; the buffer stays valid until
            // the matching ReleaseBuffer below.
            unsafe {
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
            }?;
            let bytes = frames as usize * self.block;
            if flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data.is_null() {
                let channels = self.block / bytes_per_sample(self.layout);
                self.samples
                    .extend(std::iter::repeat_n(0.0, frames as usize * channels));
            } else {
                // SAFETY: WASAPI hands `frames` frames of `block` bytes at
                // `data`, readable until ReleaseBuffer.
                let slice = unsafe { std::slice::from_raw_parts(data, bytes) };
                speech_map::push_samples(slice, self.layout, &mut self.samples);
            }
            // SAFETY: releases exactly the frames GetBuffer gave.
            unsafe { self.capture.ReleaseBuffer(frames) }?;
        }
        if self.samples.is_empty() {
            return Ok(None);
        }
        Ok(self.throttle.next(level_from_samples(&self.samples)))
    }
}

impl Drop for MicMeter {
    fn drop(&mut self) {
        // SAFETY: stops the stream started in `open`; the interfaces are
        // released after this.
        let _ = unsafe { self.client.Stop() };
    }
}

fn bytes_per_sample(layout: CaptureSamples) -> usize {
    match layout {
        CaptureSamples::Pcm16 => 2,
        CaptureSamples::Pcm24 => 3,
        CaptureSamples::Float32 | CaptureSamples::Pcm32 => 4,
    }
}

/// Sample layout and bytes per frame of a mix format.
fn read_format(format: *const WAVEFORMATEX) -> Option<(CaptureSamples, usize)> {
    // SAFETY: `format` is the non-null mix format of GetMixFormat; the
    // struct is packed, so it is read unaligned.
    let base = unsafe { format.read_unaligned() };
    let tag = if base.wFormatTag == speech_map::WAVE_FORMAT_EXTENSIBLE && base.cbSize >= 22 {
        // SAFETY: cbSize says the extensible tail is present.
        let ext = unsafe { format.cast::<WAVEFORMATEXTENSIBLE>().read_unaligned() };
        let sub = ext.SubFormat;
        u16::try_from(sub.data1).ok()?
    } else {
        base.wFormatTag
    };
    let layout = speech_map::capture_samples(tag, base.wBitsPerSample)?;
    let block = usize::from(base.nBlockAlign);
    let channels = usize::from(base.nChannels);
    (channels > 0 && block == channels * bytes_per_sample(layout)).then_some((layout, block))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mix_formats_are_read() {
        let float = WAVEFORMATEX {
            wFormatTag: speech_map::WAVE_FORMAT_IEEE_FLOAT,
            nChannels: 2,
            nSamplesPerSec: 48_000,
            nAvgBytesPerSec: 384_000,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        assert_eq!(read_format(&float), Some((CaptureSamples::Float32, 8)));
        let ext = WAVEFORMATEXTENSIBLE {
            Format: WAVEFORMATEX {
                wFormatTag: speech_map::WAVE_FORMAT_EXTENSIBLE,
                nBlockAlign: 4,
                nChannels: 2,
                wBitsPerSample: 16,
                cbSize: 22,
                ..float
            },
            SubFormat: windows::core::GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71),
            ..WAVEFORMATEXTENSIBLE::default()
        };
        let ptr = std::ptr::addr_of!(ext).cast::<WAVEFORMATEX>();
        assert_eq!(read_format(ptr), Some((CaptureSamples::Pcm16, 4)));
        let odd = WAVEFORMATEX {
            nBlockAlign: 5,
            ..float
        };
        assert_eq!(read_format(&odd), None, "block must match the channels");
    }

    /// Manual check (not run by default): speak while it runs.
    /// `cargo test -p iron-platform-windows live_mic_meter -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a microphone"]
    fn live_mic_meter_prints_levels() {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        // SAFETY: test thread enters the MTA for the meter.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let meter = MicMeter::open().map(|m| ("microphone", m)).or_else(|| {
            use windows::Win32::Media::Audio::{eRender, AUDCLNT_STREAMFLAGS_LOOPBACK};
            MicMeter::open_endpoint(eRender, AUDCLNT_STREAMFLAGS_LOOPBACK).map(|m| ("loopback", m))
        });
        let Some((source, mut meter)) = meter else {
            eprintln!("SKIPPED (no audio endpoint): there is no capture endpoint or its format is unreadable");
            return;
        };
        println!("reading {source}");
        for _ in 0..90 {
            std::thread::sleep(METER_PERIOD);
            match meter.read() {
                Ok(Some(level)) => println!("{level:.2}"),
                Ok(None) => {}
                Err(e) => println!("read failed: {e}"),
            }
        }
    }
}

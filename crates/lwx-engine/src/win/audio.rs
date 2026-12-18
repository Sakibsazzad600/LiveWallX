//! Audio:
//! * `Capture`: WASAPI loopback of the default speakers -> 64 bands per channel,
//!   the same 128-value array Wallpaper Engine gives to `wallpaperRegisterAudioListener`.
//!   Runs only while some wallpaper is listening.
//! * `Sessions`: tells whether another app is playing sound (for auto-mute).

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::System::Com::*;
use windows::core::Interface;

pub const BANDS: usize = 64;

pub struct Capture {
    stop: Arc<AtomicBool>,
    pub bands: Arc<Mutex<[f32; BANDS * 2]>>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    pub fn start() -> Capture {
        let stop = Arc::new(AtomicBool::new(false));
        let bands = Arc::new(Mutex::new([0f32; BANDS * 2]));
        let (s, b) = (stop.clone(), bands.clone());
        let thread = std::thread::Builder::new()
            .name("lwx-audio".into())
            .spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                while !s.load(Ordering::Relaxed) {
                    if let Err(e) = unsafe { capture_loop(&s, &b) } {
                        crate::log!("audio capture: {e}; retrying");
                    }
                    // Device changed or failed: decay and retry shortly.
                    if let Ok(mut b) = b.lock() {
                        *b = [0.0; BANDS * 2];
                    }
                    for _ in 0..20 {
                        if s.load(Ordering::Relaxed) {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                }
                unsafe { CoUninitialize() };
            })
            .ok();
        Capture { stop, bands, thread }
    }

    pub fn snapshot(&self) -> [f32; BANDS * 2] {
        self.bands.lock().map(|b| *b).unwrap_or([0.0; BANDS * 2])
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

const N: usize = 1024;

unsafe fn capture_loop(stop: &AtomicBool, out: &Mutex<[f32; BANDS * 2]>) -> windows::core::Result<()> {
    unsafe {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let dev = en.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
        let fmt = client.GetMixFormat()?;
        let f = &*fmt;
        let channels = f.nChannels.max(1) as usize;
        let bits = f.wBitsPerSample;
        let rate = f.nSamplesPerSec.max(1) as f32;
        let is_float = f.wFormatTag == 3 || (f.wFormatTag == 0xFFFE && bits == 32);
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 2_000_000, 0, fmt, None)?;
        CoTaskMemFree(Some(fmt as *const _));
        let cap: IAudioCaptureClient = client.GetService()?;
        client.Start()?;

        let mut left = vec![0f32; N];
        let mut right = vec![0f32; N];
        let mut pos = 0usize;
        let mut smooth = [0f32; BANDS * 2];
        let mut last = std::time::Instant::now();
        let edges = band_edges(rate);
        let window: Vec<f32> = (0..N)
            .map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / (N - 1) as f32).cos())
            .collect();

        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(10));
            loop {
                let n = cap.GetNextPacketSize()?;
                if n == 0 {
                    break;
                }
                let mut data: *mut u8 = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                cap.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let silent = flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0;
                for i in 0..frames as usize {
                    let (l, r) = if silent || data.is_null() {
                        (0.0, 0.0)
                    } else if is_float {
                        let p = data as *const f32;
                        let l = *p.add(i * channels);
                        let r = if channels > 1 { *p.add(i * channels + 1) } else { l };
                        (l, r)
                    } else if bits == 16 {
                        let p = data as *const i16;
                        let l = *p.add(i * channels) as f32 / 32768.0;
                        let r = if channels > 1 { *p.add(i * channels + 1) as f32 / 32768.0 } else { l };
                        (l, r)
                    } else {
                        (0.0, 0.0)
                    };
                    left[pos] = l;
                    right[pos] = r;
                    pos = (pos + 1) % N;
                }
                cap.ReleaseBuffer(frames)?;
            }
            if last.elapsed().as_millis() >= 30 {
                last = std::time::Instant::now();
                let bl = spectrum(&left, pos, &window, &edges);
                let br = spectrum(&right, pos, &window, &edges);
                for i in 0..BANDS {
                    for (k, v) in [(i, bl[i]), (BANDS + i, br[i])] {
                        // Fast attack, slower release (like Wallpaper Engine).
                        smooth[k] = if v > smooth[k] { v } else { smooth[k] * 0.82 + v * 0.18 };
                    }
                }
                if let Ok(mut o) = out.lock() {
                    *o = smooth;
                }
            }
        }
        let _ = client.Stop();
        Ok(())
    }
}

/// FFT bin ranges for 64 log-spaced bands between 30 Hz and 16 kHz.
fn band_edges(rate: f32) -> Vec<(usize, usize)> {
    let (lo, hi) = (30f32, 16000f32.min(rate / 2.0));
    let bin_hz = rate / N as f32;
    (0..BANDS)
        .map(|i| {
            let f0 = lo * (hi / lo).powf(i as f32 / BANDS as f32);
            let f1 = lo * (hi / lo).powf((i + 1) as f32 / BANDS as f32);
            let b0 = ((f0 / bin_hz) as usize).max(1);
            let b1 = ((f1 / bin_hz) as usize).max(b0 + 1).min(N / 2);
            (b0, b1)
        })
        .collect()
}

fn spectrum(ring: &[f32], start: usize, window: &[f32], edges: &[(usize, usize)]) -> [f32; BANDS] {
    let mut re = [0f32; N];
    let mut im = [0f32; N];
    for i in 0..N {
        re[i] = ring[(start + i) % N] * window[i];
    }
    fft(&mut re, &mut im);
    let mut out = [0f32; BANDS];
    for (b, &(b0, b1)) in edges.iter().enumerate() {
        let mut m = 0f32;
        for k in b0..b1 {
            m = m.max((re[k] * re[k] + im[k] * im[k]).sqrt());
        }
        // Map magnitude to roughly 0..1 with a log curve; tilt up highs a bit.
        let tilt = 1.0 + b as f32 / BANDS as f32;
        let db = 20.0 * (m * tilt / (N as f32 / 8.0) + 1e-9).log10();
        out[b] = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
    }
    out
}

/// In-place iterative radix-2 FFT.
fn fft(re: &mut [f32; N], im: &mut [f32; N]) {
    let mut j = 0;
    for i in 1..N {
        let mut bit = N >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= N {
        let ang = -2.0 * std::f32::consts::PI / len as f32;
        let (wr, wi) = (ang.cos(), ang.sin());
        let mut i = 0;
        while i < N {
            let (mut cr, mut ci) = (1f32, 0f32);
            for k in 0..len / 2 {
                let (ar, ai) = (re[i + k], im[i + k]);
                let (br, bi) = (re[i + k + len / 2], im[i + k + len / 2]);
                let (tr, ti) = (br * cr - bi * ci, br * ci + bi * cr);
                re[i + k] = ar + tr;
                im[i + k] = ai + ti;
                re[i + k + len / 2] = ar - tr;
                im[i + k + len / 2] = ai - ti;
                let ncr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = ncr;
            }
            i += len;
        }
        len <<= 1;
    }
}

/// Watches the audio sessions of the default output device.
pub struct Sessions {
    manager: Option<IAudioSessionManager2>,
}

impl Sessions {
    pub fn new() -> Sessions {
        Sessions { manager: unsafe { Self::open().ok() } }
    }

    unsafe fn open() -> windows::core::Result<IAudioSessionManager2> {
        unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let dev = en.GetDefaultAudioEndpoint(eRender, eConsole)?;
            dev.Activate(CLSCTX_ALL, None)
        }
    }

    /// Is any process outside `ours` making sound right now?
    pub fn other_playing(&mut self, ours: &HashSet<u32>) -> bool {
        match unsafe { self.check(ours) } {
            Ok(v) => v,
            Err(_) => {
                // Default device probably changed; reopen next time.
                self.manager = unsafe { Self::open().ok() };
                false
            }
        }
    }

    unsafe fn check(&self, ours: &HashSet<u32>) -> windows::core::Result<bool> {
        unsafe {
            let Some(m) = &self.manager else { return Ok(false) };
            let en = m.GetSessionEnumerator()?;
            for i in 0..en.GetCount()? {
                let ctl = en.GetSession(i)?;
                if ctl.GetState()? != AudioSessionStateActive {
                    continue;
                }
                let ctl2: IAudioSessionControl2 = ctl.cast()?;
                if ctl2.IsSystemSoundsSession() == windows::Win32::Foundation::S_OK {
                    continue;
                }
                let pid = ctl2.GetProcessId().unwrap_or(0);
                if pid == 0 || ours.contains(&pid) {
                    continue;
                }
                let meter: IAudioMeterInformation = ctl.cast()?;
                if meter.GetPeakValue()? > 0.01 {
                    return Ok(true);
                }
            }
            Ok(false)
        }
    }
}

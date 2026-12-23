//! Real-time PipeWire sink-monitor audio spectrum analyzer for the Media pill equalizer.
//!
//! Spawns `pw-record` passively against the default sink monitor ONLY while unmuted media is
//! actively playing, runs a pure-Rust 512-sample Hann-windowed radix-2 FFT into 4 log-spaced
//! energy bands (45–180, 180–650, 650–2600, 2600–9000 Hz) with per-band AGC and
//! attack/decay smoothing, and kills the child process immediately when playback pauses/stops.
//!
//! Zero CPU and zero extra PipeWire nodes when idle.

use anti_webui::prelude::*;
use anti_webui::shell::prelude::*;
use std::cell::{Cell, RefCell};
use std::f32::consts::PI;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

const SAMPLE_RATE: f32 = 24_000.0;
const FFT_SIZE: usize = 512;
const HOP_SAMPLES: usize = 400; // ~16.7ms / 60 fps updates when audio is playing
const MIN_PUSH_DELTA: f32 = 0.015;

const BAND_RANGES_HZ: [(f32, f32); 4] = [
    (45.0, 180.0),
    (180.0, 650.0),
    (650.0, 2600.0),
    (2600.0, 9000.0),
];

const ZERO_BANDS: [f32; 4] = [0.0; 4];

struct BandAgc {
    peak: [f32; 4],
    floor: [f32; 4],
}

impl BandAgc {
    fn new() -> Self {
        Self {
            peak: [0.0012; 4],
            floor: [0.0; 4],
        }
    }

    /// Each bar uses its own dynamic range (fast attack, ~1.5 s release); a band is never
    /// amplified above -38 dB of the loudest band, so true silence stays low.
    fn normalize(&mut self, raw: [f32; 4]) -> [f32; 4] {
        let frame_max = raw.iter().copied().fold(0.0_f32, f32::max);
        let mut out = [0.0; 4];
        for i in 0..4 {
            let r = raw[i];
            self.peak[i] = (self.peak[i] * 0.992)
                .max(r)
                .max(frame_max * 0.012)
                .max(0.0012);
            let k = if r < self.floor[i] { 0.5 } else { 0.01 };
            self.floor[i] += (r - self.floor[i]) * k;
            let floor = self.floor[i].min(self.peak[i] * 0.55);
            out[i] = ((r - floor) / (self.peak[i] - floor).max(1e-6)).clamp(0.0, 1.0);
        }
        out
    }
}

struct Worker {
    stop: Arc<AtomicBool>,
    child: Arc<std::sync::Mutex<Option<Child>>>,
}

impl Worker {
    fn shutdown(&self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Ok(mut guard) = self.child.lock()
            && let Some(mut c) = guard.take()
        {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

thread_local! {
    static BANDS: Cell<Option<Signal<[f32; 4]>>> = const { Cell::new(None) };
    static WORKER: RefCell<Option<Worker>> = const { RefCell::new(None) };
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

fn bands_signal() -> Signal<[f32; 4]> {
    BANDS.with(|cell| {
        if let Some(s) = cell.get() {
            return s;
        }
        let (sig, _) = create_root(|| signal(ZERO_BANDS));
        cell.set(Some(sig));
        sig
    })
}

/// Live normalized 4-band audio spectrum `[0.0..=1.0; 4]` (zeroed when idle).
pub fn bands() -> Signal<[f32; 4]> {
    bands_signal()
}

/// Starts the reactive playback monitor that runs `pw-record` strictly while unmuted audio plays.
pub fn install() {
    if INSTALLED.with(|c| c.replace(true)) {
        return;
    }
    let sig = bands_signal();
    create_root(move || {
        let m = media();
        let a = audio();
        let should_run = memo(move || {
            let mpris_playing = m
                .players()
                .into_iter()
                .any(|p| p.status == PlaybackStatus::Playing);
            let stream_playing = a.streams().into_iter().any(|s| {
                !s.input
                    && s.running
                    && !s.muted
                    && s.pid != Some(std::process::id())
                    && !s.app_name.eq_ignore_ascii_case("shoji-bar-4")
                    && !s.media_name.to_ascii_lowercase().contains("shoji-spectrum")
            });
            mpris_playing || stream_playing
        });
        effect(move || {
            if should_run.get() {
                start_worker(sig);
            } else {
                stop_worker();
                if sig.is_alive() && sig.with_untracked(|v| *v != ZERO_BANDS) {
                    sig.set(ZERO_BANDS);
                }
            }
        });
    });
}

fn stop_worker() {
    if let Some(w) = WORKER.with(|cell| cell.borrow_mut().take()) {
        w.shutdown();
    }
}

fn start_worker(sig: Signal<[f32; 4]>) {
    if WORKER.with(|cell| cell.borrow().is_some()) {
        return;
    }
    let stop = Arc::new(AtomicBool::new(false));
    let child_slot: Arc<std::sync::Mutex<Option<Child>>> = Arc::new(std::sync::Mutex::new(None));
    let stop_bg = stop.clone();
    let child_bg = child_slot.clone();

    let to_ui = ui_channel(move |next: [f32; 4]| {
        if sig.is_alive() {
            sig.set(next);
        }
    });

    WORKER.with(|cell| {
        *cell.borrow_mut() = Some(Worker {
            stop: stop.clone(),
            child: child_slot.clone(),
        });
    });

    let _ = thread::Builder::new()
        .name("shoji-bar-4 spectrum".into())
        .spawn(move || {
            let child = Command::new("pw-record")
                .args([
                    "--raw",
                    "--format",
                    "f32",
                    "--rate",
                    "24000",
                    "--channels",
                    "1",
                    "--latency",
                    "20ms",
                    "-P",
                    r#"{ stream.capture.sink=true node.passive=true application.name="shoji-bar-4" media.name="shoji-spectrum" }"#,
                    "-",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();

            let Ok(mut proc_child) = child else {
                to_ui.send(ZERO_BANDS);
                return;
            };
            let Some(mut stdout) = proc_child.stdout.take() else {
                let _ = proc_child.kill();
                let _ = proc_child.wait();
                to_ui.send(ZERO_BANDS);
                return;
            };
            if let Ok(mut guard) = child_bg.lock() {
                if stop_bg.load(Ordering::Relaxed) {
                    let _ = proc_child.kill();
                    let _ = proc_child.wait();
                    return;
                }
                *guard = Some(proc_child);
            }

            let window = hann_window(FFT_SIZE);
            let mut ring = [0.0_f32; FFT_SIZE];
            let mut ring_pos = 0usize;
            let mut hop_fill = 0usize;
            let mut buf = [0u8; HOP_SAMPLES * 4];
            let mut agc = BandAgc::new();
            let mut smoothed = ZERO_BANDS;
            let mut last_pushed = ZERO_BANDS;
            let mut re = [0.0_f32; FFT_SIZE];
            let mut im = [0.0_f32; FFT_SIZE];

            while !stop_bg.load(Ordering::Relaxed) {
                let n = match stdout.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                for chunk in buf[..n].chunks_exact(4) {
                    let sample = f32::from_ne_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                    let clean = if sample.is_finite() { sample } else { 0.0 };
                    ring[ring_pos] = clean;
                    ring_pos = (ring_pos + 1) % FFT_SIZE;
                    hop_fill += 1;
                    if hop_fill < HOP_SAMPLES {
                        continue;
                    }
                    hop_fill = 0;

                    for i in 0..FFT_SIZE {
                        re[i] = ring[(ring_pos + i) % FFT_SIZE] * window[i];
                        im[i] = 0.0;
                    }
                    fft_radix2(&mut re, &mut im);
                    let raw = extract_4_bands(&re, &im, SAMPLE_RATE);
                    crate::player_light::hear(raw);

                    let norm = agc.normalize(raw);

                    for i in 0..4 {
                        let target = norm[i].powf(0.7);
                        let alpha = if target > smoothed[i] { 0.62 } else { 0.22 };
                        smoothed[i] += (target - smoothed[i]) * alpha;
                    }

                    let delta = (0..4)
                        .map(|i| (smoothed[i] - last_pushed[i]).abs())
                        .fold(0.0_f32, f32::max);
                    if delta > MIN_PUSH_DELTA {
                        last_pushed = smoothed;
                        to_ui.send(smoothed);
                    }
                }
            }

            crate::player_light::quiet();
            if let Ok(mut guard) = child_bg.lock()
                && let Some(mut c) = guard.take()
            {
                let _ = c.kill();
                let _ = c.wait();
            }
            if last_pushed != ZERO_BANDS {
                to_ui.send(ZERO_BANDS);
            }
        });
}

fn hann_window(n: usize) -> [f32; FFT_SIZE] {
    let mut w = [0.0_f32; FFT_SIZE];
    let denom = (n.saturating_sub(1)) as f32;
    for (i, slot) in w.iter_mut().enumerate() {
        *slot = 0.5 * (1.0 - (2.0 * PI * i as f32 / denom).cos());
    }
    w
}

/// In-place iterative Cooley-Tukey radix-2 FFT (power-of-two length).
fn fft_radix2(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && im.len() == n);

    // Bit-reversal permutation.
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    let mut len = 2usize;
    while len <= n {
        let half = len >> 1;
        let angle = -2.0 * PI / (len as f32);
        let w_step_re = angle.cos();
        let w_step_im = angle.sin();
        let mut start = 0usize;
        while start < n {
            let mut w_re = 1.0_f32;
            let mut w_im = 0.0_f32;
            for k in 0..half {
                let even = start + k;
                let odd = even + half;
                let t_re = w_re * re[odd] - w_im * im[odd];
                let t_im = w_re * im[odd] + w_im * re[odd];
                re[odd] = re[even] - t_re;
                im[odd] = im[even] - t_im;
                re[even] += t_re;
                im[even] += t_im;
                let next_w_re = w_re * w_step_re - w_im * w_step_im;
                w_im = w_re * w_step_im + w_im * w_step_re;
                w_re = next_w_re;
            }
            start += len;
        }
        len <<= 1;
    }
}

/// Computes RMS magnitude energy across 4 log-spaced frequency bands.
fn extract_4_bands(re: &[f32], im: &[f32], sample_rate: f32) -> [f32; 4] {
    let n = re.len();
    let half = n / 2;
    let hz_per_bin = sample_rate / n as f32;
    let mut out = [0.0_f32; 4];

    for (band_idx, &(f_lo, f_hi)) in BAND_RANGES_HZ.iter().enumerate() {
        let b_lo = (f_lo / hz_per_bin).floor().max(1.0) as usize;
        let b_hi = (f_hi / hz_per_bin).ceil().min((half - 1) as f32) as usize;
        if b_hi < b_lo {
            continue;
        }
        let mut energy = 0.0_f32;
        let mut count = 0usize;
        for bin in b_lo..=b_hi {
            let mag = (re[bin] * re[bin] + im[bin] * im[bin]).sqrt() / (half as f32);
            energy += mag * mag;
            count += 1;
        }
        if count > 0 {
            out[band_idx] = (energy / count as f32).sqrt();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analyze_sine(freq_hz: f32, amp: f32) -> [f32; 4] {
        let window = hann_window(FFT_SIZE);
        let mut re = [0.0_f32; FFT_SIZE];
        let mut im = [0.0_f32; FFT_SIZE];
        for i in 0..FFT_SIZE {
            let t = i as f32 / SAMPLE_RATE;
            re[i] = amp * (2.0 * PI * freq_hz * t).sin() * window[i];
        }
        fft_radix2(&mut re, &mut im);
        extract_4_bands(&re, &im, SAMPLE_RATE)
    }

    fn argmax(v: [f32; 4]) -> usize {
        v.iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
            .unwrap()
    }

    #[test]
    fn fft_routes_reference_tones_into_expected_bands_and_silence_to_zero() {
        assert_eq!(argmax(analyze_sine(90.0, 0.5)), 0);
        assert_eq!(argmax(analyze_sine(400.0, 0.5)), 1);
        assert_eq!(argmax(analyze_sine(1500.0, 0.5)), 2);
        assert_eq!(argmax(analyze_sine(5000.0, 0.5)), 3);

        let silent = analyze_sine(1000.0, 0.0);
        assert!(silent.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn per_band_agc_keeps_every_bar_moving() {
        let mut agc = BandAgc::new();
        let mut min_v = [f32::MAX; 4];
        let mut max_v = [f32::MIN; 4];
        for frame in 0..600 {
            let t = frame as f32;
            let o = 0.65 + 0.35 * (t * 0.4).sin();
            let raw = [1.0 * o, 0.3 * o, 0.08 * o, 0.02 * o];
            let norm = agc.normalize(raw);
            if frame >= 200 {
                for i in 0..4 {
                    min_v[i] = min_v[i].min(norm[i]);
                    max_v[i] = max_v[i].max(norm[i]);
                }
            }
        }
        for i in 0..4 {
            assert!(
                max_v[i] >= 0.6,
                "band {i} max too low: {} (min {})",
                max_v[i],
                min_v[i]
            );
            assert!(
                min_v[i] <= 0.5,
                "band {i} min too high: {} (max {})",
                min_v[i],
                max_v[i]
            );
        }
        assert!(max_v[3] >= 0.6, "band 3 max too low: {}", max_v[3]);
    }
}

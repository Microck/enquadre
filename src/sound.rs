//! Optional capture and completion sounds, off by default (`sound on|off` in `settings.txt`).
//!
//! Instead of shipping ~167 KB of pre-rendered stereo WAVs, the two cues are synthesized lazily
//! in memory on first play from Cuelume's exact `mech` `tap` (shutter) and `success` (done)
//! recipes, producing 48 kHz 16-bit stereo PCM WAVs with zero audio asset bytes in the binary
//! and zero RAM or audio-library cost while `sound` is off.
//!
//! Sound recipes and synthesis parameters adapted from Cuelume (https://github.com/danielwh2/cuelume):
//!
//! MIT License
//!
//! Copyright (c) 2026 Daniel Belyi
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy
//! of this software and associated documentation files (the "Software"), to deal
//! in the Software without restriction, including without limitation the rights
//! to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! copies of the Software, and to permit persons to whom the Software is
//! furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all
//! copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//! AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
//! SOFTWARE.

use std::{
    f64::consts::{LN_10, PI},
    sync::{Condvar, Mutex, Once, OnceLock},
    time::{Duration, Instant},
};

/// Which capture cue to play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    /// Short mechanical shutter click when a capture region is confirmed (`mech/tap`).
    Shutter = 0,
    /// Short mechanical chord when a copy or save finishes (`mech/success`).
    Done = 1,
}

/// Minimum gap between a shutter click and an immediately following Done chime (for example
/// in Quick Copy mode) so the two cues read cleanly instead of cutting off or colliding.
const SHUTTER_DONE_GAP: Duration = Duration::from_millis(100);

struct Queue {
    pending: [Option<Cue>; 4],
    len: usize,
    busy: bool,
    playing_until: Option<Instant>,
}

struct Worker {
    state: Mutex<Queue>,
    changed: Condvar,
}

static WORKER: OnceLock<Worker> = OnceLock::new();
static WORKER_THREAD: Once = Once::new();

/// Plays `cue` asynchronously if `sound` is enabled in `settings.txt`.
/// When `sound` is off (the default), this does not spawn the worker, synthesize audio,
/// or load any platform sound library.
pub fn play(cue: Cue) {
    if !crate::settings::load().sound {
        return;
    }
    play_now(cue);
}

/// Plays `cue` asynchronously without re-reading `settings.txt` (used for the Settings
/// toggle preview right after turning sound on).
pub fn play_now(cue: Cue) {
    let w = WORKER.get_or_init(|| Worker {
        state: Mutex::new(Queue {
            pending: [None; 4],
            len: 0,
            busy: false,
            playing_until: None,
        }),
        changed: Condvar::new(),
    });
    WORKER_THREAD.call_once(|| {
        std::thread::spawn(move || run_worker(w));
    });
    let mut guard = w.state.lock().unwrap();
    if guard.len == guard.pending.len() {
        guard.pending.copy_within(1.., 0);
        guard.len -= 1;
    }
    let idx = guard.len;
    guard.pending[idx] = Some(cue);
    guard.len += 1;
    w.changed.notify_one();
}

/// Waits for any queued sound in this process to finish playing before exit.
/// Returns immediately without starting the worker if no sound was played.
pub fn flush() {
    let Some(w) = WORKER.get() else {
        return;
    };
    let guard = w.state.lock().unwrap();
    let (mut guard, _) = w
        .changed
        .wait_timeout_while(guard, Duration::from_millis(600), |q| q.busy || q.len > 0)
        .unwrap();
    let until = guard.playing_until.take();
    drop(guard);
    if let Some(until) = until
        && let Some(remaining) = until.checked_duration_since(Instant::now())
    {
        std::thread::sleep(remaining.min(Duration::from_millis(600)));
    }
}

fn run_worker(w: &'static Worker) {
    let mut player = PlatformPlayer::default();
    let mut last_shutter: Option<Instant> = None;

    loop {
        let cue = {
            let mut guard = w.state.lock().unwrap();
            while guard.len == 0 {
                guard = w.changed.wait(guard).unwrap();
            }
            let cue = guard.pending[0].take().unwrap();
            let len = guard.len;
            guard.pending.copy_within(1..len, 0);
            guard.len = len - 1;
            guard.pending[len - 1] = None;
            guard.busy = true;
            cue
        };

        if cue == Cue::Done
            && let Some(started) = last_shutter
            && let Some(wait) = SHUTTER_DONE_GAP.checked_sub(started.elapsed())
        {
            std::thread::sleep(wait);
        }
        let span = crate::debug::span("sound.play");
        let clip = clip_for(cue);
        let start = Instant::now();
        let async_playback = player.play(cue, clip);
        span.finish_with(|| match cue {
            Cue::Shutter => "shutter".into(),
            Cue::Done => "done".into(),
        });
        if cue == Cue::Shutter {
            last_shutter = Some(start);
        }

        let mut guard = w.state.lock().unwrap();
        guard.busy = false;
        guard.playing_until = if async_playback {
            Some(Instant::now() + clip.duration)
        } else {
            None
        };
        w.changed.notify_all();
    }
}

// ---- Synthesis (Cuelume mech/tap + mech/success) ------------------------------------------------

const SAMPLE_RATE: usize = 48_000;
const SR: f64 = SAMPLE_RATE as f64;
const SOURCE_STOP_PADDING: f64 = 0.05;
const OUTPUT_GAIN: f64 = 5.8;
const SUBSONIC_HZ: f64 = 40.0;
const FLAT_Q: f64 = -3.0;
const NOISE_SAMPLES: usize = 2 * SAMPLE_RATE;
const NOISE_SEED: u32 = 1;
const ROOM_SECONDS: f64 = 0.25;
const ROOM_PREDELAY: f64 = 0.008;
const ROOM_LOWPASS: f64 = 3500.0;
const ROOM_SEND: f64 = 0.08;
const ROOM_DECAY_DB: f64 = 60.0;
const ROOM_SEEDS: [u32; 2] = [3110, 5639];
/// Peak normalization target (-2.2 dBFS): clear at normal desktop volume without clipping.
const NORMALIZE_PEAK: f64 = 0.78;
/// Short silent lead-in (25 ms) so waking an idle OS audio sink or Bluetooth/USB DAC does not
/// swallow the 1 ms shutter transient at sample 0.
const LEAD_IN_FRAMES: usize = 1200;
/// Trim trailing silence below -66 dB after room convolution, with a 5 ms fade-out.
const TRIM_THRESHOLD: f64 = 5e-4;
const FADE_OUT_FRAMES: usize = 240;

struct Clip {
    wav: Box<[u8]>,
    duration: Duration,
}

static SHUTTER_CLIP: OnceLock<Clip> = OnceLock::new();
static DONE_CLIP: OnceLock<Clip> = OnceLock::new();

fn clip_for(cue: Cue) -> &'static Clip {
    match cue {
        Cue::Shutter => SHUTTER_CLIP.get_or_init(|| synthesize(Cue::Shutter)),
        Cue::Done => DONE_CLIP.get_or_init(|| synthesize(Cue::Done)),
    }
}

#[derive(Clone, Copy)]
enum Filter {
    Lowpass,
    Highpass,
    Bandpass,
}

#[derive(Clone, Copy)]
enum Layer {
    Tone {
        freq: f64,
        glide: Option<(f64, f64)>,
        attack: f64,
        decay: f64,
        peak: f64,
    },
    Noise {
        filter: Filter,
        freq: f64,
        q: f64,
        attack: f64,
        decay: f64,
        peak: f64,
    },
}

impl Layer {
    const fn end(self) -> f64 {
        let (attack, decay) = match self {
            Layer::Tone { attack, decay, .. } | Layer::Noise { attack, decay, .. } => (attack, decay),
        };
        attack + decay + SOURCE_STOP_PADDING
    }
}

/// Cuelume `mech/tap` (normal emphasis): machined shutter click over a short housing knock.
const SHUTTER_LAYERS: &[Layer] = &[
    Layer::Noise { filter: Filter::Bandpass, freq: 2650.0, q: 1.5, attack: 0.001, decay: 0.00413, peak: 0.08 },
    Layer::Tone { freq: 455.0 * 1.6, glide: Some((455.0, 0.018)), attack: 0.001, decay: 0.0156, peak: 0.02 },
    Layer::Noise { filter: Filter::Bandpass, freq: 4600.0, q: 2.0, attack: 0.001, decay: 0.00222, peak: 0.05 },
];
const SHUTTER_GAIN: f64 = 0.964;

/// Cuelume `mech/success` (normal emphasis): dry struck F-C-A bar chord (modes <= 5 kHz).
/// Each struck bar uses free-bar modal ratios [1, 2.76, 5.40], levels [1, 0.3, 0.1],
/// and damping decay / ratio^0.75 (clamped to >= 0.028 s).
const DONE_LAYERS: &[Layer] = &[
    Layer::Noise { filter: Filter::Lowpass, freq: 2200.0, q: FLAT_Q, attack: 0.001, decay: 0.0035, peak: 0.05 },
    // struck(698.46, 0.121, 0.03, BAR)
    Layer::Tone { freq: 698.46, glide: None, attack: 0.003, decay: 0.121, peak: 0.03 },
    Layer::Tone { freq: 1927.7496, glide: None, attack: 0.003, decay: 0.05650717, peak: 0.009 },
    Layer::Tone { freq: 3771.684, glide: None, attack: 0.003, decay: 0.03415781, peak: 0.003 },
    // struck(1046.5, 0.149, 0.026, BAR)
    Layer::Tone { freq: 1046.5, glide: None, attack: 0.003, decay: 0.149, peak: 0.026 },
    Layer::Tone { freq: 2888.34, glide: None, attack: 0.003, decay: 0.06958321, peak: 0.0078 },
    // struck(1760.0, 0.106, 0.018, BAR)
    Layer::Tone { freq: 1760.0, glide: None, attack: 0.003, decay: 0.106, peak: 0.018 },
    Layer::Tone { freq: 4857.6, glide: None, attack: 0.003, decay: 0.04950215, peak: 0.0054 },
];
const DONE_GAIN: f64 = 0.662;

/// Mulberry32 deterministic PRNG matching Cuelume's `seeded()`.
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        let mut mixed = (self.0 ^ (self.0 >> 15)).wrapping_mul(1 | self.0);
        mixed = (mixed.wrapping_add((mixed ^ (mixed >> 7)).wrapping_mul(61 | mixed))) ^ mixed;
        f64::from(mixed ^ (mixed >> 14)) / 4_294_967_296.0
    }
}

fn seed_of(text: &str) -> u32 {
    let mut hash = 2_166_136_261u32;
    for byte in text.bytes() {
        hash = (hash ^ u32::from(byte)).wrapping_mul(16_777_619);
    }
    hash
}

fn biquad(kind: Filter, freq: f64, q: f64) -> [f64; 5] {
    let w = 2.0 * PI * freq.min(SR / 2.0 - 1.0) / SR;
    let (s, c) = w.sin_cos();
    match kind {
        Filter::Bandpass => {
            let a = s / (2.0 * q);
            let a0 = 1.0 + a;
            [a / a0, 0.0, -a / a0, (-2.0 * c) / a0, (1.0 - a) / a0]
        }
        Filter::Lowpass | Filter::Highpass => {
            // Web Audio interprets lowpass/highpass Q in dB.
            let a = s / (2.0 * 10.0_f64.powf(q / 20.0));
            let a0 = 1.0 + a;
            let b = match kind {
                Filter::Lowpass => [(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0],
                Filter::Highpass => [(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0],
                Filter::Bandpass => unreachable!(),
            };
            [b[0] / a0, b[1] / a0, b[2] / a0, (-2.0 * c) / a0, (1.0 - a) / a0]
        }
    }
}

fn apply_biquad(input: &[f64], k: [f64; 5]) -> Vec<f64> {
    let mut out = vec![0.0; input.len()];
    let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
    for (slot, &x) in out.iter_mut().zip(input) {
        let v = k[0] * x + k[1] * x1 + k[2] * x2 - k[3] * y1 - k[4] * y2;
        x2 = x1;
        x1 = x;
        y2 = y1;
        y1 = v;
        *slot = v;
    }
    out
}

fn envelope(attack: f64, decay: f64, peak: f64, t: f64) -> f64 {
    if t < attack {
        peak * t / attack
    } else {
        // 60 dB exponential fall: tau = decay / (3 * ln(10)).
        peak * ((attack - t) / (decay / (3.0 * LN_10))).exp()
    }
}

fn shared_noise() -> &'static [f32] {
    static NOISE: OnceLock<Box<[f32]>> = OnceLock::new();
    NOISE.get_or_init(|| {
        let mut rng = Rng(NOISE_SEED);
        let mut buf = Vec::with_capacity(NOISE_SAMPLES);
        for _ in 0..NOISE_SAMPLES {
            buf.push((2.0 * rng.next() - 1.0) as f32);
        }
        buf.into_boxed_slice()
    })
}

fn room_impulse(seed: u32) -> Vec<f64> {
    let len = (ROOM_SECONDS * SR) as usize;
    let mut rng = Rng(seed);
    let fall = (ROOM_DECAY_DB / 20.0) * LN_10;
    let mut raw = vec![0.0; len];
    let mut energy = 0.0;
    for (i, slot) in raw.iter_mut().enumerate() {
        let t = i as f64 / SR;
        if t >= ROOM_PREDELAY {
            let v = (2.0 * rng.next() - 1.0) * (-fall * t / ROOM_SECONDS).exp();
            *slot = v;
            energy += v * v;
        }
    }
    let scale = energy.sqrt().recip();
    for v in &mut raw {
        *v *= scale;
    }
    apply_biquad(&raw, biquad(Filter::Lowpass, ROOM_LOWPASS, FLAT_Q))
}

fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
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
    let mut len = 2;
    while len <= n {
        let half = len / 2;
        let angle = -2.0 * PI / len as f64;
        for start in (0..n).step_by(len) {
            for k in 0..half {
                let (s, c) = (angle * k as f64).sin_cos();
                let u = start + k;
                let v = u + half;
                let tr = re[v] * c - im[v] * s;
                let ti = re[v] * s + im[v] * c;
                re[v] = re[u] - tr;
                im[v] = im[u] - ti;
                re[u] += tr;
                im[u] += ti;
            }
        }
        len <<= 1;
    }
}

fn convolve(x: &[f64], h: &[f64]) -> Vec<f64> {
    let n = (x.len() + h.len()).next_power_of_two();
    let mut ar = vec![0.0; n];
    let mut ai = vec![0.0; n];
    let mut br = vec![0.0; n];
    let mut bi = vec![0.0; n];
    ar[..x.len()].copy_from_slice(x);
    br[..h.len()].copy_from_slice(h);
    fft(&mut ar, &mut ai);
    fft(&mut br, &mut bi);
    for i in 0..n {
        let r = ar[i] * br[i] - ai[i] * bi[i];
        let im = ar[i] * bi[i] + ai[i] * br[i];
        ar[i] = r;
        ai[i] = -im;
    }
    fft(&mut ar, &mut ai);
    let inv = 1.0 / n as f64;
    ar[..x.len()].iter().map(|&v| v * inv).collect()
}

fn synthesize(cue: Cue) -> Clip {
    let (layers, master_gain, seed_label) = match cue {
        Cue::Shutter => (SHUTTER_LAYERS, SHUTTER_GAIN, "mech.tap.normal.both.0"),
        Cue::Done => (DONE_LAYERS, DONE_GAIN, "mech.success.normal.both.0"),
    };
    let max_end = layers.iter().map(|l| l.end()).fold(0.0_f64, f64::max);
    let total_len = ((max_end + ROOM_SECONDS + 0.05) * SR).ceil() as usize;
    let mut dry = vec![0.0; total_len];
    let noise = shared_noise();
    let mut rng = Rng(seed_of(seed_label));

    for &layer in layers {
        let n = (layer.end() * SR).round() as usize;
        let limit = n.min(dry.len());
        let noise_from = (rng.next() * noise.len() as f64).floor() as usize;
        match layer {
            Layer::Tone { freq, glide, attack, decay, peak } => {
                let mut phase = 0.0;
                for (i, slot) in dry.iter_mut().take(limit).enumerate() {
                    let t = i as f64 / SR;
                    let f = match glide {
                        Some((to, dur)) if t < dur => freq * (to / freq).powf(t / dur),
                        Some((to, _)) => to,
                        None => freq,
                    };
                    phase += 2.0 * PI * f / SR;
                    *slot += envelope(attack, decay, peak, t) * phase.sin();
                }
            }
            Layer::Noise { filter, freq, q, attack, decay, peak } => {
                let k = biquad(filter, freq, q);
                let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
                for (i, slot) in dry.iter_mut().take(limit).enumerate() {
                    let t = i as f64 / SR;
                    let x = f64::from(noise[(noise_from + i) % noise.len()]);
                    let y = k[0] * x + k[1] * x1 + k[2] * x2 - k[3] * y1 - k[4] * y2;
                    x2 = x1;
                    x1 = x;
                    y2 = y1;
                    y1 = y;
                    *slot += envelope(attack, decay, peak, t) * y;
                }
            }
        }
    }

    let gain = master_gain * OUTPUT_GAIN;
    let highpass = biquad(Filter::Highpass, SUBSONIC_HZ, FLAT_Q);
    let mut channels: [Vec<f64>; 2] = std::array::from_fn(|ch| {
        let wet = convolve(&dry, &room_impulse(ROOM_SEEDS[ch]));
        let mixed: Vec<f64> = dry
            .iter()
            .zip(&wet)
            .map(|(&d, &w)| (d + w * ROOM_SEND) * gain)
            .collect();
        apply_biquad(&mixed, highpass)
    });

    let peak = channels
        .iter()
        .flat_map(|c| c.iter())
        .fold(0.0_f64, |acc, &v| acc.max(v.abs()));
    if peak > 0.0 {
        let scale = NORMALIZE_PEAK / peak;
        for ch in &mut channels {
            for sample in ch {
                *sample *= scale;
            }
        }
    }

    let mut frames = channels[0].len();
    while frames > 1
        && channels[0][frames - 1].abs().max(channels[1][frames - 1].abs()) < TRIM_THRESHOLD
    {
        frames -= 1;
    }
    let fade = FADE_OUT_FRAMES.min(frames);
    let fade_start = frames - fade;
    for i in 0..fade {
        let w = (fade - 1 - i) as f64 / fade as f64;
        channels[0][fade_start + i] *= w;
        channels[1][fade_start + i] *= w;
    }

    let wav = encode_wav(&channels[0][..frames], &channels[1][..frames]);
    let duration = Duration::from_secs_f64((LEAD_IN_FRAMES + frames) as f64 / SR);
    Clip { wav, duration }
}

fn encode_wav(left: &[f64], right: &[f64]) -> Box<[u8]> {
    let total_frames = LEAD_IN_FRAMES + left.len();
    let data_bytes = (total_frames * 4) as u32;
    let mut buf = Vec::with_capacity(44 + data_bytes as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    buf.extend_from_slice(b"WAVEfmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&2u16.to_le_bytes()); // stereo
    buf.extend_from_slice(&(SAMPLE_RATE as u32).to_le_bytes());
    buf.extend_from_slice(&((SAMPLE_RATE * 4) as u32).to_le_bytes());
    buf.extend_from_slice(&4u16.to_le_bytes()); // block align
    buf.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    buf.resize(44 + LEAD_IN_FRAMES * 4, 0);
    let quantize = |v: f64| (v * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
    for (&l, &r) in left.iter().zip(right) {
        buf.extend_from_slice(&quantize(l).to_le_bytes());
        buf.extend_from_slice(&quantize(r).to_le_bytes());
    }
    buf.into_boxed_slice()
}

// ---- Platform playback --------------------------------------------------------------------------

#[cfg(windows)]
#[derive(Default)]
struct PlatformPlayer;

#[cfg(windows)]
impl PlatformPlayer {
    fn play(&mut self, _cue: Cue, clip: &'static Clip) -> bool {
        const SND_ASYNC: u32 = 0x0001;
        const SND_NODEFAULT: u32 = 0x0002;
        const SND_MEMORY: u32 = 0x0004;

        // winmm.dll is delay-loaded in build.rs, so it stays unloaded while sound is off.
        #[link(name = "winmm")]
        unsafe extern "system" {
            fn PlaySoundW(sound: *const u8, module: *mut core::ffi::c_void, flags: u32) -> i32;
        }
        unsafe {
            PlaySoundW(clip.wav.as_ptr(), core::ptr::null_mut(), SND_MEMORY | SND_ASYNC | SND_NODEFAULT) != 0
        }
    }
}

#[cfg(target_os = "macos")]
#[derive(Default)]
struct PlatformPlayer {
    /// Kept alive across plays; dropping an `NSSound` immediately stops playback.
    cached: [Option<objc2::rc::Retained<objc2_app_kit::NSSound>>; 2],
}

#[cfg(target_os = "macos")]
impl PlatformPlayer {
    fn play(&mut self, cue: Cue, clip: &'static Clip) -> bool {
        use objc2::{AnyThread, rc::autoreleasepool};
        use objc2_app_kit::NSSound;
        use objc2_foundation::NSData;

        autoreleasepool(|_| {
            let slot = &mut self.cached[cue as usize];
            if slot.is_none() {
                let data = NSData::with_bytes(&clip.wav);
                *slot = NSSound::initWithData(NSSound::alloc(), &data);
            }
            let Some(sound) = slot.as_ref() else {
                return false;
            };
            let _ = sound.stop();
            sound.play()
        })
    }
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct PlatformPlayer {
    pulse: Option<Option<PulseApi>>,
}

#[cfg(target_os = "linux")]
#[repr(C)]
struct PaSampleSpec {
    format: core::ffi::c_int,
    rate: u32,
    channels: u8,
}

#[cfg(target_os = "linux")]
#[repr(C)]
struct PaBufferAttr {
    maxlength: u32,
    tlength: u32,
    prebuf: u32,
    minreq: u32,
    fragsize: u32,
}

#[cfg(target_os = "linux")]
type PaSimpleNew = unsafe extern "C" fn(
    *const core::ffi::c_char,
    *const core::ffi::c_char,
    core::ffi::c_int,
    *const core::ffi::c_char,
    *const core::ffi::c_char,
    *const PaSampleSpec,
    *const core::ffi::c_void,
    *const core::ffi::c_void,
    *mut core::ffi::c_int,
) -> *mut core::ffi::c_void;
#[cfg(target_os = "linux")]
type PaSimpleWrite = unsafe extern "C" fn(
    *mut core::ffi::c_void,
    *const core::ffi::c_void,
    usize,
    *mut core::ffi::c_int,
) -> core::ffi::c_int;
#[cfg(target_os = "linux")]
type PaSimpleDrain =
    unsafe extern "C" fn(*mut core::ffi::c_void, *mut core::ffi::c_int) -> core::ffi::c_int;
#[cfg(target_os = "linux")]
type PaSimpleFree = unsafe extern "C" fn(*mut core::ffi::c_void);

#[cfg(target_os = "linux")]
#[derive(Clone, Copy)]
struct PulseApi {
    new: PaSimpleNew,
    write: PaSimpleWrite,
    drain: PaSimpleDrain,
    free: PaSimpleFree,
}

#[cfg(target_os = "linux")]
impl PulseApi {
    fn load() -> Option<Self> {
        use core::ffi::{c_char, c_int, c_void};
        const RTLD_LAZY: c_int = 1;
        unsafe extern "C" {
            fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
            fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        }
        unsafe {
            let handle = dlopen(c"libpulse-simple.so.0".as_ptr(), RTLD_LAZY);
            if handle.is_null() {
                return None;
            }
            let new = dlsym(handle, c"pa_simple_new".as_ptr());
            let write = dlsym(handle, c"pa_simple_write".as_ptr());
            let drain = dlsym(handle, c"pa_simple_drain".as_ptr());
            let free = dlsym(handle, c"pa_simple_free".as_ptr());
            if new.is_null() || write.is_null() || drain.is_null() || free.is_null() {
                return None;
            }
            Some(Self {
                new: core::mem::transmute::<*mut c_void, PaSimpleNew>(new),
                write: core::mem::transmute::<*mut c_void, PaSimpleWrite>(write),
                drain: core::mem::transmute::<*mut c_void, PaSimpleDrain>(drain),
                free: core::mem::transmute::<*mut c_void, PaSimpleFree>(free),
            })
        }
    }

    fn play_pcm(&self, pcm: &[u8]) -> bool {
        use core::ptr::null;
        const PA_STREAM_PLAYBACK: core::ffi::c_int = 1;
        const PA_SAMPLE_S16LE: core::ffi::c_int = 3;
        let spec = PaSampleSpec {
            format: PA_SAMPLE_S16LE,
            rate: SAMPLE_RATE as u32,
            channels: 2,
        };
        // Request a small 25 ms playback buffer so short cues start immediately and drain
        // promptly instead of sitting behind PulseAudio's default ~250 ms buffer.
        let attr = PaBufferAttr {
            maxlength: u32::MAX,
            tlength: (SAMPLE_RATE * 4 * 25 / 1000) as u32,
            prebuf: u32::MAX,
            minreq: u32::MAX,
            fragsize: u32::MAX,
        };
        let mut error = 0;
        unsafe {
            let stream = (self.new)(
                null(),
                c"Enquadre".as_ptr(),
                PA_STREAM_PLAYBACK,
                null(),
                c"Capture".as_ptr(),
                &spec,
                null(),
                (&raw const attr).cast(),
                &mut error,
            );
            if stream.is_null() {
                return false;
            }
            let wrote = (self.write)(stream, pcm.as_ptr().cast(), pcm.len(), &mut error) >= 0;
            if wrote {
                let _ = (self.drain)(stream, &mut error);
            }
            (self.free)(stream);
            wrote
        }
    }
}

#[cfg(target_os = "linux")]
impl PlatformPlayer {
    fn play(&mut self, _cue: Cue, clip: &'static Clip) -> bool {
        // Opens a short-lived PulseAudio/PipeWire stream via libpulse-simple so the tray never
        // holds an idle audio sink open; falls back to ALSA `aplay` when PulseAudio is absent.
        let api = *self.pulse.get_or_insert_with(PulseApi::load);
        if let Some(api) = api
            && api.play_pcm(&clip.wav[44..])
        {
            return false;
        }
        use std::io::Write;
        use std::process::{Command, Stdio};
        if let Ok(mut child) = Command::new("aplay")
            .args(["-q", "-t", "wav", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(&clip.wav);
            }
            let _ = child.wait();
        }
        false
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
#[derive(Default)]
struct PlatformPlayer;

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
impl PlatformPlayer {
    fn play(&mut self, _cue: Cue, _clip: &'static Clip) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(wav: &[u8]) -> Vec<(i16, i16)> {
        assert!(wav.len() > 44);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(u16::from_le_bytes([wav[20], wav[21]]), 1);
        assert_eq!(u16::from_le_bytes([wav[22], wav[23]]), 2);
        assert_eq!(u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]), SAMPLE_RATE as u32);
        assert_eq!(u16::from_le_bytes([wav[34], wav[35]]), 16);
        assert_eq!(&wav[36..40], b"data");
        let data_len = u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]) as usize;
        assert_eq!(wav.len(), 44 + data_len);
        wav[44..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|frame| {
                (
                    i16::from_le_bytes([frame[0], frame[1]]),
                    i16::from_le_bytes([frame[2], frame[3]]),
                )
            })
            .collect()
    }

    #[test]
    fn synthesized_cues_are_valid_normalized_wavs() {
        let shutter = clip_for(Cue::Shutter);
        let done = clip_for(Cue::Done);

        assert!(shutter.duration >= Duration::from_millis(100) && shutter.duration <= Duration::from_millis(260));
        assert!(done.duration >= Duration::from_millis(160) && done.duration <= Duration::from_millis(340));
        assert_ne!(&*shutter.wav, &*done.wav);

        for clip in [shutter, done] {
            let frames = samples(&clip.wav);
            let peak = frames
                .iter()
                .map(|&(l, r)| l.unsigned_abs().max(r.unsigned_abs()))
                .max()
                .unwrap_or(0);
            let norm = f64::from(peak) / 32767.0;
            assert!((0.75..=0.80).contains(&norm), "unexpected peak {norm}");
            let &(last_l, last_r) = frames.last().unwrap();
            assert!(last_l.abs() <= 4 && last_r.abs() <= 4, "end click: {last_l}, {last_r}");
        }
    }

    #[test]
    fn shutter_attacks_sharply_and_done_rings_longer() {
        let shutter = samples(&clip_for(Cue::Shutter).wav);
        let done = samples(&clip_for(Cue::Done).wav);

        let peak_index = |frames: &[(i16, i16)]| {
            frames
                .iter()
                .enumerate()
                .max_by_key(|&(_, &(l, r))| l.unsigned_abs().max(r.unsigned_abs()))
                .map(|(i, _)| i)
                .unwrap()
        };
        assert!(
            peak_index(&shutter) >= LEAD_IN_FRAMES && peak_index(&shutter) < LEAD_IN_FRAMES + SAMPLE_RATE / 50,
            "shutter peak should land within 20 ms after the silent lead-in"
        );
        assert!(done.len() > shutter.len(), "done chord should ring longer than shutter click");
    }

    #[test]
    fn flush_is_noop_when_no_sound_played() {
        flush();
        assert!(WORKER.get().is_none());
    }
}

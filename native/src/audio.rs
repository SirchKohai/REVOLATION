use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

fn pop_stereo_frame(
    guard: &mut VecDeque<f32>,
    hold_l: &mut f32,
    hold_r: &mut f32,
    underruns: &AtomicU64,
    gain: f32,
) -> (f32, f32) {
    let (l, r) = if guard.len() >= 2 {
        let sl = guard.pop_front().unwrap_or(0.0);
        let sr = guard.pop_front().unwrap_or(sl);
        *hold_l = sl;
        *hold_r = sr;
        (sl, sr)
    } else {
        underruns.fetch_add(1, Ordering::Relaxed);
        *hold_l *= 0.992;
        *hold_r *= 0.992;
        (*hold_l, *hold_r)
    };
    ((l * gain).clamp(-1.0, 1.0), (r * gain).clamp(-1.0, 1.0))
}

struct ResamplerState {
    frac_pos: f64,
    prev_l: f32,
    prev_r: f32,
}

pub struct NativeAudioEngine {
    _stream: Option<cpal::Stream>,
    buffer: Arc<Mutex<VecDeque<f32>>>,
    resampler: Mutex<ResamplerState>,
    output_rate: u32,
    channels: usize,
    volume_bits: Arc<AtomicU32>,
    muted: Arc<AtomicBool>,
    underrun_frames: Arc<AtomicU64>,
    trim_events: Arc<AtomicU64>,
    pub available: bool,
    pub device_name: String,
    pub last_error: String,
}

impl NativeAudioEngine {
    /// Liste les périphériques de sortie audio disponibles sur le système.
    pub fn list_output_devices() -> Vec<String> {
        let host = cpal::default_host();
        let mut out = Vec::new();
        if let Ok(devs) = host.output_devices() {
            for dev in devs {
                if let Ok(name) = dev.name() {
                    let trimmed = name.trim().to_string();
                    if !trimmed.is_empty() && !out.iter().any(|x| x == &trimmed) {
                        out.push(trimmed);
                    }
                }
            }
        }
        out
    }

    fn resolve_output_device(host: &cpal::Host, preferred: &str) -> Option<cpal::Device> {
        let pref = preferred.trim();
        if !pref.is_empty() {
            if let Ok(mut devs) = host.output_devices() {
                if let Some(found) = devs.find(|d| d.name().ok().is_some_and(|n| n.trim() == pref)) {
                    return Some(found);
                }
            }
        }
        host.default_output_device()
    }

    #[allow(dead_code)]
    pub fn new(volume: f32, muted: bool) -> Self {
        Self::new_with_device(volume, muted, "")
    }

    pub fn new_with_device(volume: f32, muted: bool, preferred: &str) -> Self {
        let buffer = Arc::new(Mutex::new(VecDeque::<f32>::with_capacity(32768)));
        let resampler = Mutex::new(ResamplerState {
            frac_pos: 0.0,
            prev_l: 0.0,
            prev_r: 0.0,
        });
        let volume_bits = Arc::new(AtomicU32::new(volume.clamp(0.0, 1.0).to_bits()));
        let muted_flag = Arc::new(AtomicBool::new(muted));
        let underrun_frames = Arc::new(AtomicU64::new(0));
        let trim_events = Arc::new(AtomicU64::new(0));
        let (stream, output_rate, channels, available, device_name, last_error) =
            Self::open_output_stream(preferred, &buffer, &volume_bits, &muted_flag, &underrun_frames);
        Self {
            _stream: stream,
            buffer,
            resampler,
            output_rate,
            channels,
            volume_bits,
            muted: muted_flag,
            underrun_frames,
            trim_events,
            available,
            device_name,
            last_error,
        }
    }

    /// Change le périphérique de sortie à chaud tout en conservant l'état audio courant.
    pub fn set_output_device(&mut self, preferred: &str) {
        self.clear();
        self._stream = None;
        let (stream, output_rate, channels, available, device_name, last_error) =
            Self::open_output_stream(preferred, &self.buffer, &self.volume_bits, &self.muted, &self.underrun_frames);
        self._stream = stream;
        self.output_rate = output_rate;
        self.channels = channels;
        self.available = available;
        self.device_name = device_name;
        self.last_error = last_error;
    }

    fn open_output_stream(
        preferred: &str,
        buffer: &Arc<Mutex<VecDeque<f32>>>,
        volume_bits: &Arc<AtomicU32>,
        muted_flag: &Arc<AtomicBool>,
        underrun_frames: &Arc<AtomicU64>,
    ) -> (Option<cpal::Stream>, u32, usize, bool, String, String) {
        let host = cpal::default_host();
        let Some(device) = Self::resolve_output_device(&host, preferred) else {
            return (
                None,
                48000,
                2,
                false,
                "Aucun".into(),
                "Aucun périphérique audio trouvé".into(),
            );
        };

        let device_name = device.name().unwrap_or_else(|_| "Audio Windows".into());
        let supported = match device.default_output_config() {
            Ok(c) => c,
            Err(e) => {
                return (None, 48000, 2, false, device_name, e.to_string());
            }
        };

        let output_rate = supported.sample_rate().0;
        let channels = supported.channels() as usize;
        let sample_fmt = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();

        let buf_cb = Arc::clone(&buffer);
        let vol_cb = Arc::clone(&volume_bits);
        let mute_cb = Arc::clone(&muted_flag);
        let under_cb = Arc::clone(&underrun_frames);

        let err_fn = |err| {
            eprintln!("[REVOLATION AUDIO] Erreur stream: {}", err);
        };

        let stream_res = match sample_fmt {
            cpal::SampleFormat::F32 => {
                let mut hold_l = 0.0_f32;
                let mut hold_r = 0.0_f32;
                device.build_output_stream(
                    &config,
                    move |data: &mut [f32], _| {
                        let is_muted = mute_cb.load(Ordering::Relaxed);
                        let vol = f32::from_bits(vol_cb.load(Ordering::Relaxed));
                        let gain = if is_muted { 0.0 } else { vol };
                        let mut guard = buf_cb.lock().unwrap();
                        for frame in data.chunks_mut(channels) {
                            let (l, r) = pop_stereo_frame(&mut guard, &mut hold_l, &mut hold_r, &under_cb, gain);
                            if channels >= 2 {
                                frame[0] = l;
                                frame[1] = r;
                                for extra in &mut frame[2..] {
                                    *extra = 0.0;
                                }
                            } else if !frame.is_empty() {
                                frame[0] = (l + r) * 0.5;
                            }
                        }
                    },
                    err_fn,
                    None,
                )
            }
            cpal::SampleFormat::I16 => {
                let mut hold_l = 0.0_f32;
                let mut hold_r = 0.0_f32;
                device.build_output_stream(
                    &config,
                    move |data: &mut [i16], _| {
                        let is_muted = mute_cb.load(Ordering::Relaxed);
                        let vol = f32::from_bits(vol_cb.load(Ordering::Relaxed));
                        let gain = if is_muted { 0.0 } else { vol };
                        let mut guard = buf_cb.lock().unwrap();
                        for frame in data.chunks_mut(channels) {
                            let (l, r) = pop_stereo_frame(&mut guard, &mut hold_l, &mut hold_r, &under_cb, gain);
                            let sl = (l * 32767.0) as i16;
                            let sr = (r * 32767.0) as i16;
                            if channels >= 2 {
                                frame[0] = sl;
                                frame[1] = sr;
                                for extra in &mut frame[2..] {
                                    *extra = 0;
                                }
                            } else if !frame.is_empty() {
                                frame[0] = ((sl as i32 + sr as i32) / 2) as i16;
                            }
                        }
                    },
                    err_fn,
                    None,
                )
            }
            cpal::SampleFormat::U16 => {
                let mut hold_l = 0.0_f32;
                let mut hold_r = 0.0_f32;
                device.build_output_stream(
                    &config,
                    move |data: &mut [u16], _| {
                        let is_muted = mute_cb.load(Ordering::Relaxed);
                        let vol = f32::from_bits(vol_cb.load(Ordering::Relaxed));
                        let gain = if is_muted { 0.0 } else { vol };
                        let mut guard = buf_cb.lock().unwrap();
                        for frame in data.chunks_mut(channels) {
                            let (l, r) = pop_stereo_frame(&mut guard, &mut hold_l, &mut hold_r, &under_cb, gain);
                            let ul = ((l * 0.5 + 0.5) * 65535.0) as u16;
                            let ur = ((r * 0.5 + 0.5) * 65535.0) as u16;
                            if channels >= 2 {
                                frame[0] = ul;
                                frame[1] = ur;
                            } else if !frame.is_empty() {
                                frame[0] = ((ul as u32 + ur as u32) / 2) as u16;
                            }
                        }
                    },
                    err_fn,
                    None,
                )
            }
            _ => {
                return (
                    None,
                    48000,
                    2,
                    false,
                    device_name,
                    format!("Format audio non supporte: {:?}", sample_fmt),
                );
            }
        };

        match stream_res {
            Ok(stream) => {
                if let Err(e) = stream.play() {
                    return (None, output_rate, channels, false, device_name, e.to_string());
                }
                (Some(stream), output_rate, channels, true, device_name, String::new())
            }
            Err(e) => (None, output_rate, channels, false, device_name, e.to_string()),
        }
    }

    pub fn output_rate(&self) -> u32 {
        self.output_rate
    }

    pub fn set_volume(&self, v: f32) {
        self.volume_bits.store(v.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn set_muted(&self, m: bool) {
        self.muted.store(m, Ordering::Relaxed);
        if m {
            self.clear();
        }
    }

    pub fn clear(&self) {
        if let Ok(mut g) = self.buffer.lock() {
            g.clear();
        }
        if let Ok(mut rs) = self.resampler.lock() {
            rs.frac_pos = 0.0;
            rs.prev_l = 0.0;
            rs.prev_r = 0.0;
        }
    }

    pub fn diag_summary(&self) -> (usize, u64, u64) {
        let buf_ms = self
            .buffer
            .lock()
            .map(|g| (g.len() / 2) * 1000 / self.output_rate.max(1) as usize)
            .unwrap_or(0);
        (
            buf_ms,
            self.underrun_frames.load(Ordering::Relaxed),
            self.trim_events.load(Ordering::Relaxed),
        )
    }

    pub fn buffered_ms(&self) -> usize {
        self.diag_summary().0
    }

    /// Resampler continu phase-locked avec Dynamic Rate Control (DRC ±0.8 %) :
    /// - Supprime les clics a chaque frontiere de frame (44.1 kHz PS1 -> 48 kHz WASAPI)
    /// - Maintient automatiquement le buffer autour de ~70 ms sans coupures ni glissements
    pub fn push_i16_stereo(&self, interleaved: &[i16], in_rate: f64) {
        self.push_i16_stereo_seam(interleaved, in_rate, false);
    }

    /// Comme `push_i16_stereo`, avec fondu court d'entree (~1,5 ms) si des trames ont ete sautees (mode Turbo).
    pub fn push_i16_stereo_seam(&self, interleaved: &[i16], in_rate: f64, blend_seam: bool) {
        if !self.available || self.muted.load(Ordering::Relaxed) || interleaved.len() < 2 {
            return;
        }
        let in_frames = interleaved.len() / 2;
        if in_frames == 0 {
            return;
        }

        let src_rate = if in_rate > 4000.0 { in_rate } else { self.output_rate as f64 };
        let base_ratio = src_rate / (self.output_rate as f64);

        let target_samples = (self.output_rate as usize * 70 / 1000) * 2; // ~70 ms cible
        let max_samples = (self.output_rate as usize * 180 / 1000) * 2;   // ~180 ms max

        let Ok(mut guard) = self.buffer.lock() else { return; };
        let Ok(mut rs) = self.resampler.lock() else { return; };
        let seam_start = guard.len();

        // Dynamic Rate Control : ajuste tres legerement le pas (±0.8 %, imperceptible a l'oreille)
        let fill_err = ((guard.len() as f64) - (target_samples as f64)) / (target_samples as f64).max(1.0);
        let drc_skew = (fill_err * 0.008).clamp(-0.008, 0.008);
        let step = base_ratio * (1.0 + drc_skew);

        let mut pos = rs.frac_pos;
        let in_len_f = in_frames as f64;

        while pos < in_len_f {
            let i0 = pos.floor() as isize;
            let frac = (pos - (i0 as f64)) as f32;

            let (l0, r0) = if i0 < 0 {
                (rs.prev_l, rs.prev_r)
            } else {
                let k = (i0 as usize).min(in_frames - 1);
                (interleaved[k * 2] as f32 / 32768.0, interleaved[k * 2 + 1] as f32 / 32768.0)
            };
            let i1 = (i0 + 1).max(0) as usize;
            let (l1, r1) = if i1 < in_frames {
                (interleaved[i1 * 2] as f32 / 32768.0, interleaved[i1 * 2 + 1] as f32 / 32768.0)
            } else {
                (l0, r0)
            };

            guard.push_back(l0 + (l1 - l0) * frac);
            guard.push_back(r0 + (r1 - r0) * frac);
            pos += step;
        }

        if blend_seam {
            let added_frames = (guard.len().saturating_sub(seam_start)) / 2;
            let fade_frames = added_frames.min(64);
            for f in 0..fade_frames {
                let t = (f + 1) as f32 / fade_frames as f32;
                let idx = seam_start + f * 2;
                if let (Some(l), Some(r)) = (guard.get(idx).copied(), guard.get(idx + 1).copied()) {
                    guard[idx] = rs.prev_l + (l - rs.prev_l) * t;
                    guard[idx + 1] = rs.prev_r + (r - rs.prev_r) * t;
                }
            }
        }

        rs.frac_pos = pos - in_len_f;
        rs.prev_l = interleaved[(in_frames - 1) * 2] as f32 / 32768.0;
        rs.prev_r = interleaved[(in_frames - 1) * 2 + 1] as f32 / 32768.0;

        // Si le buffer depasse 180 ms (ex: sortie de pause/lag), reduire proprement vers ~90 ms
        if guard.len() > max_samples {
            self.trim_events.fetch_add(1, Ordering::Relaxed);
            let trim_to = (self.output_rate as usize * 90 / 1000) * 2;
            while guard.len() > trim_to {
                guard.pop_front();
                guard.pop_front();
            }
        }
    }

    /// Joue le jingle dore 8-bit quand un succes RetroAchievements est debloque.
    pub fn play_unlock_chime(&self) {
        if !self.available || self.muted.load(Ordering::Relaxed) {
            return;
        }
        let sr = self.output_rate as f32;
        let notes: &[(f32, f32)] = &[
            (523.25, 0.075),
            (659.25, 0.075),
            (783.99, 0.085),
            (1046.50, 0.22),
        ];
        let Ok(mut guard) = self.buffer.lock() else {
            return;
        };
        for &(freq, dur) in notes {
            let n = (sr * dur) as usize;
            for i in 0..n {
                let t = i as f32 / sr;
                let s = (2.0 * std::f32::consts::PI * freq * t).sin();
                let wave = s.signum() * 0.55 + s * 0.45;
                let env = (-t * 5.0).exp();
                let v = wave * env * 0.35;
                guard.push_back(v);
                guard.push_back(v);
            }
        }
    }
}

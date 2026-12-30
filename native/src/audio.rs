use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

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
    pub available: bool,
    pub device_name: String,
    pub last_error: String,
}

impl NativeAudioEngine {
    pub fn new(volume: f32, muted: bool) -> Self {
        let buffer = Arc::new(Mutex::new(VecDeque::<f32>::with_capacity(32768)));
        let resampler = Mutex::new(ResamplerState {
            frac_pos: 0.0,
            prev_l: 0.0,
            prev_r: 0.0,
        });
        let volume_bits = Arc::new(AtomicU32::new(volume.clamp(0.0, 1.0).to_bits()));
        let muted_flag = Arc::new(AtomicBool::new(muted));

        let host = cpal::default_host();
        let Some(device) = host.default_output_device() else {
            return Self {
                _stream: None,
                buffer,
                resampler,
                output_rate: 48000,
                channels: 2,
                volume_bits,
                muted: muted_flag,
                available: false,
                device_name: "Aucun".into(),
                last_error: "Aucun périphérique audio trouvé".into(),
            };
        };

        let device_name = device.name().unwrap_or_else(|_| "Audio Windows".into());
        let supported = match device.default_output_config() {
            Ok(c) => c,
            Err(e) => {
                return Self {
                    _stream: None,
                    buffer,
                    resampler,
                    output_rate: 48000,
                    channels: 2,
                    volume_bits,
                    muted: muted_flag,
                    available: false,
                    device_name,
                    last_error: e.to_string(),
                };
            }
        };

        let output_rate = supported.sample_rate().0;
        let channels = supported.channels() as usize;
        let sample_fmt = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();

        let buf_cb = Arc::clone(&buffer);
        let vol_cb = Arc::clone(&volume_bits);
        let mute_cb = Arc::clone(&muted_flag);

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
                            let (l, r) = if guard.len() >= 2 {
                                let sl = guard.pop_front().unwrap_or(0.0);
                                let sr = guard.pop_front().unwrap_or(sl);
                                hold_l = sl;
                                hold_r = sr;
                                (sl, sr)
                            } else {
                                // Decroissance douce anti-clic en cas de micro-underrun
                                hold_l *= 0.992;
                                hold_r *= 0.992;
                                (hold_l, hold_r)
                            };
                            if channels >= 2 {
                                frame[0] = (l * gain).clamp(-1.0, 1.0);
                                frame[1] = (r * gain).clamp(-1.0, 1.0);
                                for extra in &mut frame[2..] {
                                    *extra = 0.0;
                                }
                            } else if !frame.is_empty() {
                                frame[0] = ((l + r) * 0.5 * gain).clamp(-1.0, 1.0);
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
                            let (l, r) = if guard.len() >= 2 {
                                let sl = guard.pop_front().unwrap_or(0.0);
                                let sr = guard.pop_front().unwrap_or(sl);
                                hold_l = sl;
                                hold_r = sr;
                                (sl, sr)
                            } else {
                                hold_l *= 0.992;
                                hold_r *= 0.992;
                                (hold_l, hold_r)
                            };
                            let sl = ((l * gain).clamp(-1.0, 1.0) * 32767.0) as i16;
                            let sr = ((r * gain).clamp(-1.0, 1.0) * 32767.0) as i16;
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
                            let (l, r) = if guard.len() >= 2 {
                                let sl = guard.pop_front().unwrap_or(0.0);
                                let sr = guard.pop_front().unwrap_or(sl);
                                hold_l = sl;
                                hold_r = sr;
                                (sl, sr)
                            } else {
                                hold_l *= 0.992;
                                hold_r *= 0.992;
                                (hold_l, hold_r)
                            };
                            let ul = (((l * gain).clamp(-1.0, 1.0) * 0.5 + 0.5) * 65535.0) as u16;
                            let ur = (((r * gain).clamp(-1.0, 1.0) * 0.5 + 0.5) * 65535.0) as u16;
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
                return Self {
                    _stream: None,
                    buffer,
                    resampler,
                    output_rate,
                    channels,
                    volume_bits,
                    muted: muted_flag,
                    available: false,
                    device_name,
                    last_error: format!("Format audio non supporte: {:?}", sample_fmt),
                };
            }
        };

        match stream_res {
            Ok(stream) => {
                if let Err(e) = stream.play() {
                    return Self {
                        _stream: None,
                        buffer,
                        resampler,
                        output_rate,
                        channels,
                        volume_bits,
                        muted: muted_flag,
                        available: false,
                        device_name,
                        last_error: e.to_string(),
                    };
                }
                Self {
                    _stream: Some(stream),
                    buffer,
                    resampler,
                    output_rate,
                    channels,
                    volume_bits,
                    muted: muted_flag,
                    available: true,
                    device_name,
                    last_error: String::new(),
                }
            }
            Err(e) => Self {
                _stream: None,
                buffer,
                resampler,
                output_rate,
                channels,
                volume_bits,
                muted: muted_flag,
                available: false,
                device_name,
                last_error: e.to_string(),
            },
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

    /// Resampler continu phase-locked avec Dynamic Rate Control (DRC ±0.8 %) :
    /// - Supprime les clics a chaque frontiere de frame (44.1 kHz PS1 -> 48 kHz WASAPI)
    /// - Maintient automatiquement le buffer autour de ~70 ms sans coupures ni glissements
    pub fn push_i16_stereo(&self, interleaved: &[i16], in_rate: f64) {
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

        rs.frac_pos = pos - in_len_f;
        rs.prev_l = interleaved[(in_frames - 1) * 2] as f32 / 32768.0;
        rs.prev_r = interleaved[(in_frames - 1) * 2 + 1] as f32 / 32768.0;

        // Si le buffer depasse 180 ms (ex: sortie de pause/lag), reduire proprement vers ~90 ms
        if guard.len() > max_samples {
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

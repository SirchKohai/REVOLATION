//! Son de la Game Boy : deux carrés, une onde libre, un bruit.

use crate::apu::Mixer;
use crate::gb::CLOCK;
use crate::state::{Stream, Sync};
use crate::sync_fields;

#[derive(Default, Clone)]
struct Voice {
    on: bool,
    dac: bool,
    length: u16,
    length_on: bool,
    freq: u16,
    timer: i32,
    pos: u8,
    volume: u8,
    env_timer: u8,
}

impl Sync for Voice {
    fn sync(&mut self, s: &mut Stream) {
        sync_fields!(s, self; on, dac, length, length_on, freq, timer, pos, volume, env_timer);
    }
}

pub struct Apu {
    /// Registres FF10 à FF25.
    regs: Vec<u8>,
    wave: [u8; 16],
    v: [Voice; 4],
    on: bool,
    step: u8,
    sweep_timer: u8,
    sweep_on: bool,
    sweep_freq: u16,
    sweep_neg: bool,
    lfsr: u16,
    mixer: Mixer,
}

const DUTY: [u8; 4] = [0b0000_0001, 0b1000_0001, 0b1000_0111, 0b0111_1110];
/// Bits toujours lus à 1.
const MASK: [u8; 22] =
    [0x80, 0x3F, 0, 0xFF, 0xBF, 0xFF, 0x3F, 0, 0xFF, 0xBF, 0x7F, 0xFF, 0x9F, 0xFF, 0xBF, 0xFF, 0xFF, 0, 0, 0xBF, 0, 0];

impl Apu {
    pub fn new() -> Self {
        Self {
            regs: vec![0; 22],
            wave: [0; 16],
            v: Default::default(),
            on: false,
            step: 0,
            sweep_timer: 0,
            sweep_on: false,
            sweep_freq: 0,
            sweep_neg: false,
            lfsr: 0x7FFF,
            mixer: Mixer::new(CLOCK / 2),
        }
    }

    fn period(&self, i: usize) -> i32 {
        match i {
            0 | 1 => (2048 - self.v[i].freq as i32) * 4,
            2 => (2048 - self.v[2].freq as i32) * 2,
            _ => [8, 16, 32, 48, 64, 80, 96, 112][(self.regs[0x12] & 7) as usize] << (self.regs[0x12] >> 4),
        }
    }

    pub fn run(&mut self, dots: u32, out: &mut Vec<i16>) {
        for _ in 0..dots / 2 {
            let (mut left, mut right) = (0.0, 0.0);
            if self.on {
                for i in 0..4 {
                    if !self.v[i].dac {
                        continue;
                    }
                    let level = if self.v[i].on { self.voice(i) } else { 0 };
                    let level = level as f32 / 15.0;
                    if self.regs[0x15] >> (i + 4) & 1 != 0 {
                        left += level;
                    }
                    if self.regs[0x15] >> i & 1 != 0 {
                        right += level;
                    }
                }
                left *= ((self.regs[0x14] >> 4 & 7) + 1) as f32 / 32.0;
                right *= ((self.regs[0x14] & 7) + 1) as f32 / 32.0;
            }
            self.mixer.push(left, right, out);
        }
    }

    /// Avance une voix de deux cycles et donne son niveau (0 à 15).
    #[inline]
    fn voice(&mut self, i: usize) -> u8 {
        self.v[i].timer -= 2;
        while self.v[i].timer <= 0 {
            self.v[i].timer += self.period(i).max(2);
            match i {
                0 | 1 => self.v[i].pos = (self.v[i].pos + 1) & 7,
                2 => self.v[i].pos = (self.v[i].pos + 1) & 31,
                _ => {
                    let bit = (self.lfsr ^ self.lfsr >> 1) & 1;
                    self.lfsr = self.lfsr >> 1 | bit << 14;
                    if self.regs[0x12] & 8 != 0 {
                        self.lfsr = self.lfsr & !0x40 | bit << 6;
                    }
                }
            }
        }
        let v = &self.v[i];
        let high = match i {
            0 | 1 => DUTY[(self.regs[[1, 6][i]] >> 6) as usize] >> (7 - v.pos) & 1 != 0,
            2 => {
                let b = self.wave[v.pos as usize / 2];
                let n = if v.pos & 1 == 0 { b >> 4 } else { b & 15 };
                return [0, n, n >> 1, n >> 2][(self.regs[0x0C] >> 5 & 3) as usize];
            }
            _ => self.lfsr & 1 == 0,
        };
        if high {
            v.volume
        } else {
            0
        }
    }

    /// 512 fois par seconde : durées, glissement de fréquence, enveloppes.
    pub fn sequencer(&mut self) {
        if !self.on {
            return;
        }
        if self.step & 1 == 0 {
            for v in &mut self.v {
                if v.length_on && v.length > 0 {
                    v.length -= 1;
                    v.on &= v.length > 0;
                }
            }
        }
        if self.step & 3 == 2 {
            self.sweep_timer = self.sweep_timer.saturating_sub(1);
            if self.sweep_timer == 0 {
                let period = self.regs[0] >> 4 & 7;
                self.sweep_timer = if period == 0 { 8 } else { period };
                if self.sweep_on && period != 0 {
                    let f = self.sweep();
                    if f < 2048 && self.regs[0] & 7 != 0 {
                        self.sweep_freq = f;
                        self.v[0].freq = f;
                        self.sweep();
                    }
                }
            }
        }
        if self.step == 7 {
            for (i, reg) in [(0, 0x02), (1, 0x07), (3, 0x11)] {
                let r = self.regs[reg];
                let v = &mut self.v[i];
                if r & 7 != 0 && v.env_timer > 0 {
                    v.env_timer -= 1;
                    if v.env_timer == 0 {
                        v.env_timer = r & 7;
                        v.volume = if r & 8 != 0 { (v.volume + 1).min(15) } else { v.volume.saturating_sub(1) };
                    }
                }
            }
        }
        self.step = (self.step + 1) & 7;
    }

    fn sweep(&mut self) -> u16 {
        let r = self.regs[0];
        let d = self.sweep_freq >> (r & 7);
        let f = if r & 8 != 0 {
            self.sweep_neg = true;
            self.sweep_freq.wrapping_sub(d)
        } else {
            self.sweep_freq + d
        };
        if f > 2047 {
            self.v[0].on = false;
        }
        f
    }

    fn wave_at(&self, i: usize) -> usize {
        if self.v[2].on {
            self.v[2].pos as usize / 2
        } else {
            i - 0x30
        }
    }

    pub fn read(&self, i: usize) -> u8 {
        match i {
            0x10..=0x25 => self.regs[i - 0x10] | MASK[i - 0x10],
            0x26 => 0x70 | (self.on as u8) << 7 | (0..4).fold(0, |b, c| b | (self.v[c].on as u8) << c),
            0x30..=0x3F => self.wave[self.wave_at(i)],
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, i: usize, v: u8) {
        if i >= 0x30 {
            let at = self.wave_at(i);
            self.wave[at] = v;
            return;
        }
        let r = i - 0x10;
        if r == 0x16 {
            let on = v & 0x80 != 0;
            if self.on && !on {
                self.regs.fill(0);
                for c in &mut self.v {
                    *c = Voice { length: c.length, ..Default::default() };
                }
            } else if on && !self.on {
                self.step = 0;
            }
            self.on = on;
            return;
        }
        if r > 0x16 {
            return;
        }
        let ch = (r / 5).min(3);
        // Éteint, seules les durées restent modifiables.
        match r {
            0x01 | 0x06 | 0x10 => self.v[ch].length = 64 - (v & 63) as u16,
            0x0B => self.v[2].length = 256 - v as u16,
            _ => {}
        }
        if !self.on {
            return;
        }
        self.regs[r] = v;
        match r {
            0x00 if self.sweep_neg && v & 8 == 0 => self.v[0].on = false,
            0x02 | 0x07 | 0x11 => {
                self.v[ch].dac = v & 0xF8 != 0;
                self.v[ch].on &= self.v[ch].dac;
            }
            0x0A => {
                self.v[2].dac = v & 0x80 != 0;
                self.v[2].on &= self.v[2].dac;
            }
            0x03 | 0x08 | 0x0D => self.v[ch].freq = self.v[ch].freq & 0x700 | v as u16,
            0x04 | 0x09 | 0x0E | 0x13 => {
                let c = &mut self.v[ch];
                if ch < 3 {
                    c.freq = c.freq & 0xFF | (v as u16 & 7) << 8;
                }
                // Activer une durée dans la seconde moitié du pas la décompte aussitôt.
                let extra = self.step & 1 == 1;
                let was = std::mem::replace(&mut c.length_on, v & 0x40 != 0);
                if extra && !was && c.length_on && c.length > 0 {
                    c.length -= 1;
                    if c.length == 0 && v & 0x80 == 0 {
                        c.on = false;
                    }
                }
                if v & 0x80 != 0 {
                    self.trigger(ch, extra);
                }
            }
            _ => {}
        }
    }

    fn trigger(&mut self, ch: usize, extra: bool) {
        let full = if ch == 2 { 256 } else { 64 };
        if self.v[ch].length == 0 {
            self.v[ch].length = full - (extra && self.v[ch].length_on) as u16;
        }
        self.v[ch].on = self.v[ch].dac;
        self.v[ch].timer = self.period(ch) + if ch == 2 { 6 } else { 0 };
        if ch != 2 {
            let env = self.regs[[0x02, 0x07, 0, 0x11][ch]];
            self.v[ch].volume = env >> 4;
            self.v[ch].env_timer = env & 7;
        }
        match ch {
            0 => {
                let r = self.regs[0];
                let period = r >> 4 & 7;
                self.sweep_freq = self.v[0].freq;
                self.sweep_timer = if period == 0 { 8 } else { period };
                self.sweep_on = period != 0 || r & 7 != 0;
                self.sweep_neg = false;
                if r & 7 != 0 {
                    self.sweep();
                }
            }
            2 => self.v[2].pos = 0,
            3 => self.lfsr = 0x7FFF,
            _ => {}
        }
    }
}

impl Sync for Apu {
    fn sync(&mut self, s: &mut Stream) {
        sync_fields!(s, self; regs, wave, on, step, sweep_timer, sweep_on, sweep_freq, sweep_neg, lfsr, mixer);
        for v in &mut self.v {
            v.sync(s);
        }
    }
}

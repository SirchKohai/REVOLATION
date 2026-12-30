//! Son de la NES : deux carrés, un triangle, un bruit et la lecture d'échantillons.

use crate::apu::Mixer;
use crate::nes::CLOCK;
use crate::state::{Stream, Sync};
use crate::sync_fields;

#[rustfmt::skip]
const LENGTH: [u8; 32] = [
    10, 254, 20, 2, 40, 4, 80, 6, 160, 8, 60, 10, 14, 12, 26, 14, 12, 16, 24, 18, 48, 20, 96, 22, 192, 24, 72, 26, 16, 28, 32, 30,
];
const NOISE: [u16; 16] = [4, 8, 16, 32, 64, 96, 128, 160, 202, 254, 380, 508, 762, 1016, 2034, 4068];
const DMC: [u16; 16] = [428, 380, 340, 320, 286, 254, 226, 214, 190, 160, 142, 128, 106, 84, 72, 54];
const DUTY: [u8; 4] = [0b0100_0000, 0b0110_0000, 0b0111_1000, 0b1001_1111];

#[derive(Default)]
struct Voice {
    on: bool,
    r: [u8; 4],
    period: u16,
    timer: u16,
    pos: u8,
    length: u8,
    // Enveloppe
    start: bool,
    divider: u8,
    decay: u8,
    // Glissement de fréquence
    sweep: u8,
    sweep_reload: bool,
}

impl Sync for Voice {
    fn sync(&mut self, s: &mut Stream) {
        sync_fields!(s, self; on, r, period, timer, pos, length, start, divider, decay, sweep, sweep_reload);
    }
}

impl Voice {
    fn envelope(&mut self) {
        let n = self.r[0] & 15;
        if std::mem::take(&mut self.start) {
            self.decay = 15;
            self.divider = n;
        } else if self.divider > 0 {
            self.divider -= 1;
        } else {
            self.divider = n;
            if self.decay > 0 {
                self.decay -= 1;
            } else if self.r[0] & 0x20 != 0 {
                self.decay = 15;
            }
        }
    }

    fn volume(&self) -> u8 {
        if self.r[0] & 0x10 != 0 {
            self.r[0] & 15
        } else {
            self.decay
        }
    }

    fn sweep_target(&self, first: bool) -> u16 {
        let d = self.period >> (self.r[1] & 7);
        if self.r[1] & 8 == 0 {
            self.period + d
        } else {
            self.period.saturating_sub(d + first as u16)
        }
    }

    fn clock_sweep(&mut self, first: bool) {
        let target = self.sweep_target(first);
        if self.sweep == 0 && self.r[1] & 0x80 != 0 && self.r[1] & 7 != 0 && self.period >= 8 && target < 0x800 {
            self.period = target;
        }
        if self.sweep == 0 || self.sweep_reload {
            self.sweep = self.r[1] >> 4 & 7;
            self.sweep_reload = false;
        } else {
            self.sweep -= 1;
        }
    }
}

pub struct Apu {
    v: [Voice; 4],
    linear: u8,
    linear_reload: bool,
    lfsr: u16,
    // Séquenceur
    cycle: u32,
    five: bool,
    frame_irq: bool,
    irq_off: bool,
    half: bool,
    // Échantillons
    dmc: [u8; 4],
    dmc_addr: u16,
    dmc_left: u16,
    dmc_timer: u16,
    dmc_shift: u8,
    dmc_bits: u8,
    dmc_buffer: u8,
    dmc_full: bool,
    dmc_silent: bool,
    dmc_level: u8,
    dmc_irq: bool,
    mixer: Mixer,
}

impl Apu {
    pub fn new() -> Self {
        Self {
            v: Default::default(),
            linear: 0,
            linear_reload: false,
            lfsr: 1,
            cycle: 0,
            five: false,
            frame_irq: false,
            irq_off: false,
            half: false,
            dmc: [0; 4],
            dmc_addr: 0,
            dmc_left: 0,
            dmc_timer: DMC[0],
            dmc_shift: 0,
            dmc_bits: 8,
            dmc_buffer: 0,
            dmc_full: false,
            dmc_silent: true,
            dmc_level: 0,
            dmc_irq: false,
            mixer: Mixer::new(CLOCK),
        }
    }

    pub fn irq(&self) -> bool {
        self.frame_irq || self.dmc_irq
    }

    fn quarter(&mut self) {
        for i in [0, 1, 3] {
            self.v[i].envelope();
        }
        if self.linear_reload {
            self.linear = self.v[2].r[0] & 0x7F;
        } else {
            self.linear = self.linear.saturating_sub(1);
        }
        if self.v[2].r[0] & 0x80 == 0 {
            self.linear_reload = false;
        }
    }

    fn halves(&mut self) {
        self.quarter();
        for (i, v) in self.v.iter_mut().enumerate() {
            let halt = v.r[0] & if i == 2 { 0x80 } else { 0x20 } != 0;
            if !halt {
                v.length = v.length.saturating_sub(1);
            }
            if i < 2 {
                v.clock_sweep(i == 0);
            }
        }
    }

    #[inline]
    pub fn cycle(&mut self, out: &mut Vec<i16>) {
        self.cycle = self.cycle.wrapping_add(1);
        match (self.cycle, self.five) {
            (7457 | 22371, _) => self.quarter(),
            (14913, _) | (37281, true) => self.halves(),
            (29828, false) => self.frame_irq |= !self.irq_off,
            (29829, false) => {
                self.halves();
                self.frame_irq |= !self.irq_off;
            }
            (29830, false) => {
                self.frame_irq |= !self.irq_off;
                self.cycle = 0;
            }
            (37282, true) => self.cycle = 0,
            _ => {}
        }

        self.half = !self.half;
        if self.half {
            for i in 0..2 {
                let v = &mut self.v[i];
                if v.timer == 0 {
                    v.timer = v.period;
                    v.pos = (v.pos + 1) & 7;
                } else {
                    v.timer -= 1;
                }
            }
        }
        let t = &mut self.v[2];
        if t.timer == 0 {
            t.timer = t.period;
            // Fréquences inaudibles : le triangle s'arrête au lieu de siffler.
            if t.length > 0 && self.linear > 0 && t.period >= 2 {
                t.pos = (t.pos + 1) & 31;
            }
        } else {
            t.timer -= 1;
        }
        let n = &mut self.v[3];
        if n.timer == 0 {
            n.timer = NOISE[(n.r[2] & 15) as usize] - 1;
            let tap = if n.r[2] & 0x80 != 0 { 6 } else { 1 };
            let bit = (self.lfsr ^ self.lfsr >> tap) & 1;
            self.lfsr = self.lfsr >> 1 | bit << 14;
        } else {
            n.timer -= 1;
        }
        self.dmc_cycle();

        let square = |i: usize| {
            let v = &self.v[i];
            let on = v.length > 0 && v.period >= 8 && v.sweep_target(i == 0) < 0x800 && DUTY[(v.r[0] >> 6) as usize] >> (7 - v.pos) & 1 != 0;
            if on { v.volume() as f32 } else { 0.0 }
        };
        let pos = self.v[2].pos;
        let triangle = if pos < 16 { 15 - pos } else { pos - 16 } as f32;
        let noise = if self.v[3].length > 0 && self.lfsr & 1 == 0 { self.v[3].volume() as f32 } else { 0.0 };
        let level = 0.00752 * (square(0) + square(1)) + 0.00851 * triangle + 0.00494 * noise + 0.00335 * self.dmc_level as f32;
        self.mixer.push(level, level, out);
    }

    fn dmc_cycle(&mut self) {
        self.dmc_timer -= 1;
        if self.dmc_timer > 0 {
            return;
        }
        self.dmc_timer = DMC[(self.dmc[0] & 15) as usize];
        if !self.dmc_silent {
            if self.dmc_shift & 1 != 0 {
                if self.dmc_level <= 125 {
                    self.dmc_level += 2;
                }
            } else if self.dmc_level >= 2 {
                self.dmc_level -= 2;
            }
            self.dmc_shift >>= 1;
        }
        self.dmc_bits -= 1;
        if self.dmc_bits == 0 {
            self.dmc_bits = 8;
            self.dmc_silent = !self.dmc_full;
            if self.dmc_full {
                self.dmc_shift = self.dmc_buffer;
                self.dmc_full = false;
            }
        }
    }

    /// Adresse du prochain octet à lire en mémoire, s'il en faut un.
    #[inline]
    pub fn dmc_request(&self) -> Option<u16> {
        (!self.dmc_full && self.dmc_left > 0).then_some(self.dmc_addr)
    }

    pub fn dmc_fill(&mut self, v: u8) {
        self.dmc_buffer = v;
        self.dmc_full = true;
        self.dmc_addr = self.dmc_addr.wrapping_add(1) | 0x8000;
        self.dmc_left = self.dmc_left.saturating_sub(1);
        if self.dmc_left == 0 {
            if self.dmc[0] & 0x40 != 0 {
                self.dmc_restart();
            } else {
                self.dmc_irq |= self.dmc[0] & 0x80 != 0;
            }
        }
    }

    fn dmc_restart(&mut self) {
        self.dmc_addr = 0xC000 | (self.dmc[2] as u16) << 6;
        self.dmc_left = (self.dmc[3] as u16) << 4 | 1;
    }

    pub fn status(&mut self) -> u8 {
        let mut s = (0..4).fold(0, |b, i| b | ((self.v[i].length > 0) as u8) << i);
        s |= ((self.dmc_left > 0) as u8) << 4 | (self.frame_irq as u8) << 6 | (self.dmc_irq as u8) << 7;
        self.frame_irq = false;
        s
    }

    pub fn write(&mut self, a: u16, v: u8) {
        let (ch, reg) = ((a as usize & 0x1F) / 4, a as usize & 3);
        match a {
            0x4000..=0x400F => {
                let c = &mut self.v[ch];
                c.r[reg] = v;
                match reg {
                    1 => c.sweep_reload = true,
                    2 if ch < 3 => c.period = c.period & 0x700 | v as u16,
                    3 => {
                        if ch < 3 {
                            c.period = c.period & 0xFF | (v as u16 & 7) << 8;
                        }
                        if c.on {
                            c.length = LENGTH[(v >> 3) as usize];
                        }
                        c.start = true;
                        if ch < 2 {
                            c.pos = 0;
                        }
                        self.linear_reload |= ch == 2;
                    }
                    _ => {}
                }
            }
            0x4010..=0x4013 => {
                self.dmc[reg] = v;
                match reg {
                    0 => self.dmc_irq &= v & 0x80 != 0,
                    1 => self.dmc_level = v & 0x7F,
                    _ => {}
                }
            }
            0x4015 => {
                for (i, c) in self.v.iter_mut().enumerate() {
                    c.on = v >> i & 1 != 0;
                    if !c.on {
                        c.length = 0;
                    }
                }
                self.dmc_irq = false;
                if v & 0x10 == 0 {
                    self.dmc_left = 0;
                } else if self.dmc_left == 0 {
                    self.dmc_restart();
                }
            }
            0x4017 => {
                self.five = v & 0x80 != 0;
                self.irq_off = v & 0x40 != 0;
                self.frame_irq &= !self.irq_off;
                // Le séquenceur repart trois ou quatre cycles plus tard, selon la parité.
                self.cycle = 0u32.wrapping_sub(if self.half { 3 } else { 4 });
                if self.five {
                    self.halves();
                }
            }
            _ => {}
        }
    }
}

impl Sync for Apu {
    fn sync(&mut self, s: &mut Stream) {
        for v in &mut self.v {
            v.sync(s);
        }
        sync_fields!(s, self; linear, linear_reload, lfsr, cycle, five, frame_irq, irq_off, half, dmc, dmc_addr, dmc_left, dmc_timer,
            dmc_shift, dmc_bits, dmc_buffer, dmc_full, dmc_silent, dmc_level, dmc_irq, mixer);
    }
}

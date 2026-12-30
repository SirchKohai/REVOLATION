//! Mise au format 48 kHz : moyenne des niveaux entre deux échantillons, puis filtre qui retire la composante continue.

use crate::state::{Stream, Sync};
use crate::{sync_fields, SAMPLE_RATE};

pub struct Mixer {
    clock: u32,
    phase: u32,
    sum: [f32; 2],
    count: u32,
    last_in: [f32; 2],
    last_out: [f32; 2],
}

impl Mixer {
    /// `clock` : nombre d'appels à `push` par seconde.
    pub fn new(clock: u32) -> Self {
        Self { clock, phase: 0, sum: [0.0; 2], count: 0, last_in: [0.0; 2], last_out: [0.0; 2] }
    }

    /// Niveaux entre -1 et 1.
    #[inline]
    pub fn push(&mut self, left: f32, right: f32, out: &mut Vec<i16>) {
        self.sum[0] += left;
        self.sum[1] += right;
        self.count += 1;
        self.phase += SAMPLE_RATE;
        if self.phase >= self.clock {
            self.phase -= self.clock;
            for i in 0..2 {
                let v = self.sum[i] / self.count as f32;
                let y = v - self.last_in[i] + 0.9985 * self.last_out[i];
                self.last_in[i] = v;
                self.last_out[i] = y;
                out.push((y * 30000.0).clamp(-32768.0, 32767.0) as i16);
            }
            self.sum = [0.0; 2];
            self.count = 0;
        }
    }
}

impl Sync for Mixer {
    fn sync(&mut self, s: &mut Stream) {
        sync_fields!(s, self; phase, count);
        for i in 0..2 {
            self.sum[i].sync(s);
            self.last_in[i].sync(s);
            self.last_out[i].sync(s);
        }
    }
}

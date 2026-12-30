//! Cartouches NES : NROM, MMC1, UxROM, CNROM, MMC3, AxROM, MMC2, Color Dreams, BNROM, GxROM, FME-7, Codemasters, Namco 108.

use crate::state::{Stream, Sync};
use crate::sync_fields;

#[derive(Clone, Copy, PartialEq)]
enum Mirror {
    Horizontal,
    Vertical,
    Low,
    High,
    Four,
}

pub struct Cart {
    mapper: u8,
    prg: Vec<u8>,
    chr: Vec<u8>,
    chr_ram: bool,
    pub ram: Vec<u8>,
    pub battery: bool,
    vram: Vec<u8>,
    header_mirror: Mirror,
    mirror: Mirror,
    /// Début des blocs de 8 Ko du programme et de 1 Ko des motifs.
    prg_at: [u32; 4],
    chr_at: [u32; 8],
    ram_on: bool,
    pub irq: bool,
    regs: [u8; 16],
    // MMC1 : registre à décalage ; MMC3 et FME-7 : sélecteur
    shift: u8,
    select: u8,
    write_gap: u8,
    counter: u8,
    reload: bool,
    irq_on: bool,
    a12: bool,
    timer: u16,
    /// MMC2 : motif FD ou FE vu en dernier dans chaque moitié.
    latch: [bool; 2],
}

impl Cart {
    pub fn new(rom: &[u8]) -> Option<Self> {
        if rom.len() < 16 || &rom[..4] != b"NES\x1A" {
            return None;
        }
        let mapper = rom[6] >> 4 | if rom[12..16] == [0; 4] { rom[7] & 0xF0 } else { 0 };
        if !matches!(mapper, 0..=4 | 7 | 9 | 11 | 34 | 66 | 69 | 71 | 206) {
            return None;
        }
        let start = 16 + if rom[6] & 4 != 0 { 512 } else { 0 };
        let prg_len = rom[4] as usize * 0x4000;
        let chr_len = rom[5] as usize * 0x2000;
        let prg = rom.get(start..start + prg_len).filter(|p| !p.is_empty())?.to_vec();
        let chr = rom.get(start + prg_len..start + prg_len + chr_len)?.to_vec();
        let mirror = match rom[6] & 9 {
            8 | 9 => Mirror::Four,
            1 => Mirror::Vertical,
            _ => Mirror::Horizontal,
        };
        let chr_ram = chr.is_empty();
        let mut c = Self {
            mapper,
            prg,
            chr: if chr_ram { vec![0; 0x2000] } else { chr },
            chr_ram,
            ram: vec![0; 0x2000],
            battery: rom[6] & 2 != 0,
            vram: vec![0; 0x1000],
            header_mirror: mirror,
            mirror,
            prg_at: [0; 4],
            chr_at: [0; 8],
            ram_on: true,
            irq: false,
            regs: [0; 16],
            shift: 0x10,
            select: 0,
            write_gap: 0,
            counter: 0,
            reload: false,
            irq_on: false,
            a12: false,
            timer: 0,
            latch: [true; 2],
        };
        c.reset();
        Some(c)
    }

    pub fn reset(&mut self) {
        self.regs = [0; 16];
        self.mirror = self.header_mirror;
        self.irq = false;
        self.irq_on = false;
        self.shift = 0x10;
        match self.mapper {
            1 => self.regs[0] = 0x0C,
            4 | 206 => self.regs[..8].copy_from_slice(&[0, 2, 4, 5, 6, 7, 0, 1]),
            _ => {}
        }
        self.update();
    }

    fn set_prg(&mut self, slot: usize, size: usize, bank: isize) {
        let banks = (self.prg.len() / 0x2000) as isize;
        for i in 0..size {
            let b = (bank * size as isize + i as isize).rem_euclid(banks);
            self.prg_at[slot + i] = b as u32 * 0x2000;
        }
    }

    fn set_chr(&mut self, slot: usize, size: usize, bank: usize) {
        let banks = self.chr.len() / 0x400;
        for i in 0..size {
            self.chr_at[slot + i] = ((bank * size + i) % banks * 0x400) as u32;
        }
    }

    /// Recalcule les blocs visibles à partir des registres.
    fn update(&mut self) {
        let r = self.regs;
        match self.mapper {
            1 => {
                self.mirror = [Mirror::Low, Mirror::High, Mirror::Vertical, Mirror::Horizontal][(r[0] & 3) as usize];
                // Les cartouches de 512 Ko choisissent leur moitié avec un bit du registre des motifs.
                let half = (r[1] & 0x10) as isize * (self.prg.len() > 0x40000) as isize;
                let bank = (r[3] & 15) as isize;
                match r[0] >> 2 & 3 {
                    0 | 1 => self.set_prg(0, 4, (half | bank) >> 1),
                    2 => {
                        self.set_prg(0, 2, half);
                        self.set_prg(2, 2, half | bank);
                    }
                    _ => {
                        self.set_prg(0, 2, half | bank);
                        self.set_prg(2, 2, half | 15);
                    }
                }
                if r[0] & 0x10 == 0 {
                    self.set_chr(0, 8, (r[1] >> 1) as usize);
                } else {
                    self.set_chr(0, 4, r[1] as usize);
                    self.set_chr(4, 4, r[2] as usize);
                }
                self.ram_on = r[3] & 0x10 == 0;
            }
            2 | 71 => {
                self.set_prg(0, 2, r[0] as isize);
                self.set_prg(2, 2, -1);
                self.set_chr(0, 8, 0);
            }
            4 | 206 => {
                let mode = if self.mapper == 4 { self.select } else { 0 };
                let swap = if mode & 0x40 != 0 { 2 } else { 0 };
                self.set_prg(swap, 1, r[6] as isize);
                self.set_prg(2 - swap, 1, -2);
                self.set_prg(1, 1, r[7] as isize);
                self.set_prg(3, 1, -1);
                let flip = if mode & 0x80 != 0 { 4 } else { 0 };
                self.set_chr(flip, 2, (r[0] >> 1) as usize);
                self.set_chr(flip + 2, 2, (r[1] >> 1) as usize);
                for i in 0..4 {
                    self.set_chr(4 - flip + i, 1, r[2 + i] as usize);
                }
            }
            7 => {
                self.set_prg(0, 4, (r[0] & 15) as isize);
                self.set_chr(0, 8, 0);
                self.mirror = if r[0] & 0x10 != 0 { Mirror::High } else { Mirror::Low };
            }
            9 => {
                self.set_prg(0, 1, (r[0] & 15) as isize);
                for i in 1..4 {
                    self.set_prg(i, 1, i as isize - 4);
                }
                self.set_chr(0, 4, r[if self.latch[0] { 2 } else { 1 }] as usize);
                self.set_chr(4, 4, r[if self.latch[1] { 4 } else { 3 }] as usize);
            }
            11 => {
                self.set_prg(0, 4, (r[0] & 3) as isize);
                self.set_chr(0, 8, (r[0] >> 4) as usize);
            }
            34 => {
                self.set_prg(0, 4, r[0] as isize);
                self.set_chr(0, 8, 0);
            }
            66 => {
                self.set_prg(0, 4, (r[0] >> 4 & 3) as isize);
                self.set_chr(0, 8, (r[0] & 3) as usize);
            }
            69 => {
                for i in 0..8 {
                    self.set_chr(i, 1, r[i] as usize);
                }
                for i in 0..3 {
                    self.set_prg(i, 1, (r[9 + i] & 0x3F) as isize);
                }
                self.set_prg(3, 1, -1);
            }
            _ => {
                // NROM et CNROM : une cartouche de 16 Ko apparaît deux fois.
                self.set_prg(0, 4, 0);
                self.set_chr(0, 8, (r[0] & 3) as usize);
            }
        }
    }

    pub fn read(&mut self, a: u16) -> Option<u8> {
        match a {
            0x8000..=0xFFFF => Some(self.prg[self.prg_at[(a >> 13 & 3) as usize] as usize + (a & 0x1FFF) as usize]),
            0x6000..=0x7FFF if self.mapper == 69 && self.regs[8] & 0x40 == 0 => {
                let banks = self.prg.len() / 0x2000;
                Some(self.prg[(self.regs[8] & 0x3F) as usize % banks * 0x2000 + (a & 0x1FFF) as usize])
            }
            0x6000..=0x7FFF if self.ram_on => Some(self.ram[(a & 0x1FFF) as usize]),
            _ => None,
        }
    }

    pub fn write(&mut self, a: u16, v: u8) {
        if a < 0x6000 {
            return;
        }
        if a < 0x8000 {
            if self.ram_on && (self.mapper != 69 || self.regs[8] & 0xC0 == 0xC0) {
                self.ram[(a & 0x1FFF) as usize] = v;
            }
            return;
        }
        match self.mapper {
            1 => return self.mmc1(a, v),
            4 | 206 => match (a & 0xE001, self.mapper) {
                (0x8000, _) => self.select = v,
                (0x8001, _) => self.regs[(self.select & 7) as usize] = v,
                (0xA000, 4) if self.header_mirror != Mirror::Four => {
                    self.mirror = if v & 1 != 0 { Mirror::Horizontal } else { Mirror::Vertical }
                }
                (0xC000, 4) => self.regs[8] = v,
                (0xC001, 4) => {
                    self.counter = 0;
                    self.reload = true;
                }
                (0xE000, 4) => {
                    self.irq_on = false;
                    self.irq = false;
                }
                (0xE001, 4) => self.irq_on = true,
                _ => {}
            },
            9 => match a >> 12 {
                0xA => self.regs[0] = v,
                n @ 0xB..=0xE => self.regs[n as usize - 0xA] = v & 31,
                0xF => self.mirror = if v & 1 != 0 { Mirror::Horizontal } else { Mirror::Vertical },
                _ => {}
            },
            69 if a < 0xA000 => self.select = v & 15,
            69 if a < 0xC000 => match self.select {
                12 => self.mirror = [Mirror::Vertical, Mirror::Horizontal, Mirror::Low, Mirror::High][(v & 3) as usize],
                13 => {
                    self.irq = false;
                    self.irq_on = v & 1 != 0;
                    self.reload = v & 0x80 != 0;
                }
                14 => self.timer = self.timer & 0xFF00 | v as u16,
                15 => self.timer = self.timer & 0xFF | (v as u16) << 8,
                i => self.regs[i as usize] = v,
            },
            69 => {}
            71 if a < 0xC000 => {
                if a >> 12 == 9 {
                    self.mirror = if v & 0x10 != 0 { Mirror::High } else { Mirror::Low };
                }
            }
            _ => self.regs[0] = v,
        }
        self.update();
    }

    fn mmc1(&mut self, a: u16, v: u8) {
        // La puce ignore la seconde de deux écritures consécutives.
        if std::mem::replace(&mut self.write_gap, 2) > 0 {
            return;
        }
        if v & 0x80 != 0 {
            self.shift = 0x10;
            self.regs[0] |= 0x0C;
        } else {
            let full = self.shift & 1 != 0;
            self.shift = self.shift >> 1 | (v & 1) << 4;
            if full {
                self.regs[(a >> 13 & 3) as usize] = self.shift;
                self.shift = 0x10;
            }
        }
        self.update();
    }

    #[inline]
    pub fn cpu_cycle(&mut self) {
        self.write_gap = self.write_gap.saturating_sub(1);
        if self.mapper == 69 && self.reload {
            let (t, over) = self.timer.overflowing_sub(1);
            self.timer = t;
            self.irq |= over && self.irq_on;
        }
    }

    /// Passage du décor aux personnages : la ligne d'adresse surveillée par la MMC3 monte une fois par ligne.
    pub fn scanline(&mut self, high: bool, background: bool) {
        if self.mapper == 4 {
            if high && !self.a12 {
                self.clock_counter();
            }
            // Décor et personnages dans la même moitié : une seule montée par ligne, côté personnages.
            self.a12 = high && !background;
            if background && !high {
                self.a12 = false;
            }
        }
    }

    pub fn a12(&mut self, high: bool) {
        if self.mapper == 4 {
            if high && !self.a12 {
                self.clock_counter();
            }
            self.a12 = high;
        }
    }

    fn clock_counter(&mut self) {
        if self.counter == 0 || self.reload {
            self.counter = self.regs[8];
            self.reload = false;
        } else {
            self.counter -= 1;
        }
        self.irq |= self.counter == 0 && self.irq_on;
    }

    fn vram_at(&self, a: u16) -> usize {
        let table = a >> 10 & 3;
        let t = match self.mirror {
            Mirror::Horizontal => table >> 1,
            Mirror::Vertical => table & 1,
            Mirror::Low => 0,
            Mirror::High => 1,
            Mirror::Four => table,
        };
        (t << 10 | a & 0x3FF) as usize
    }

    #[inline]
    pub fn ppu_read(&mut self, a: u16) -> u8 {
        if a >= 0x2000 {
            return self.vram[self.vram_at(a)];
        }
        let v = self.chr[self.chr_at[(a >> 10) as usize] as usize + (a & 0x3FF) as usize];
        if self.mapper == 9 {
            let half = (a >> 12) as usize;
            let seen = match a & 0xFF8 {
                0xFD8 => false,
                0xFE8 => true,
                _ => return v,
            };
            if self.latch[half] != seen {
                self.latch[half] = seen;
                self.update();
            }
        }
        v
    }

    pub fn ppu_write(&mut self, a: u16, v: u8) {
        if a >= 0x2000 {
            let i = self.vram_at(a);
            self.vram[i] = v;
        } else if self.chr_ram {
            let i = self.chr_at[(a >> 10) as usize] as usize + (a & 0x3FF) as usize;
            self.chr[i] = v;
        }
    }
}

impl Sync for Cart {
    fn sync(&mut self, s: &mut Stream) {
        sync_fields!(s, self; ram, vram, irq, regs, shift, select, write_gap, counter, reload, irq_on, a12, timer);
        for l in &mut self.latch {
            l.sync(s);
        }
        if self.chr_ram {
            self.chr.sync(s);
        }
        const ALL: [Mirror; 5] = [Mirror::Horizontal, Mirror::Vertical, Mirror::Low, Mirror::High, Mirror::Four];
        let mut m = ALL.iter().position(|&m| m == self.mirror).unwrap_or(0) as u8;
        m.sync(s);
        if s.is_loading() {
            self.mirror = ALL[m.min(4) as usize];
            self.update();
        }
    }
}

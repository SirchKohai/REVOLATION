//! Game Boy et Game Boy Color. Chaque accès mémoire du processeur fait avancer le reste de la console de 4 cycles.

use crate::gb_apu::Apu;
use crate::state::{Stream, Sync};
use crate::{pad, sync_fields, Machine};

const W: usize = 160;
const H: usize = 144;
pub const CLOCK: u32 = 4_194_304;

#[derive(Clone, Copy, PartialEq)]
enum Mapper {
    None,
    Mbc1,
    Mbc2,
    Mbc3,
    Mbc5,
}

const Z: u8 = 0x80;
const N: u8 = 0x40;
const HF: u8 = 0x20;
const C: u8 = 0x10;

pub struct Gb {
    // Processeur : B, C, D, E, H, L, F, A
    r: [u8; 8],
    sp: u16,
    pc: u16,
    ime: bool,
    ime_next: bool,
    halted: bool,
    halt_bug: bool,
    // Mémoire
    rom: Vec<u8>,
    ram: Vec<u8>,
    wram: Vec<u8>,
    vram: Vec<u8>,
    oam: Vec<u8>,
    hram: Vec<u8>,
    io: Vec<u8>,
    ie: u8,
    cgb: bool,
    double: bool,
    speed_switch: bool,
    // Cartouche
    mapper: Mapper,
    rom_mask: usize,
    ram_on: bool,
    rom_bank: u16,
    ram_bank: u8,
    mbc1_mode: bool,
    rtc_latched: [u8; 5],
    // Minuterie et transferts
    div: u16,
    tima_reload: bool,
    serial: u32,
    pad: u8,
    dma_src: u16,
    dma_pos: u16,
    hdma_src: u16,
    hdma_dst: u16,
    hdma_len: u8,
    hdma_on: bool,
    // Image
    dot: u32,
    ly: u8,
    mode: u8,
    mode3: u32,
    stat_line: bool,
    window_line: u8,
    bg_pal: [u8; 64],
    obj_pal: [u8; 64],
    colors: [u32; 64],
    frame: Vec<u32>,
    frame_done: bool,
    frame_dots: u32,
    apu: Apu,
    sound: Vec<i16>,
    /// Octets envoyés sur le port série (programmes de test).
    pub serial_out: Vec<u8>,
}

impl Gb {
    pub fn new(rom: &[u8]) -> Option<Self> {
        if rom.len() < 0x150 {
            return None;
        }
        let mapper = match rom[0x147] {
            0x00 | 0x08 | 0x09 => Mapper::None,
            0x01..=0x03 => Mapper::Mbc1,
            0x05 | 0x06 => Mapper::Mbc2,
            0x0F..=0x13 => Mapper::Mbc3,
            0x19..=0x1E => Mapper::Mbc5,
            _ => return None,
        };
        let ram = match (mapper, rom[0x149]) {
            (Mapper::Mbc2, _) => 512,
            (_, 1) => 0x800,
            (_, 2) => 0x2000,
            (_, 3) => 0x8000,
            (_, 4) => 0x20000,
            (_, 5) => 0x10000,
            _ => 0,
        };
        let banks = rom.len().div_ceil(0x4000).next_power_of_two().max(2);
        let mut data = rom.to_vec();
        data.resize(banks * 0x4000, 0xFF);
        let mut gb = Self {
            r: [0; 8],
            sp: 0,
            pc: 0,
            ime: false,
            ime_next: false,
            halted: false,
            halt_bug: false,
            cgb: rom[0x143] & 0x80 != 0,
            rom: data,
            ram: vec![0xFF; ram],
            wram: vec![0; 0x8000],
            vram: vec![0; 0x4000],
            oam: vec![0; 160],
            hram: vec![0; 128],
            io: vec![0; 128],
            ie: 0,
            double: false,
            speed_switch: false,
            mapper,
            rom_mask: banks - 1,
            ram_on: false,
            rom_bank: 1,
            ram_bank: 0,
            mbc1_mode: false,
            rtc_latched: [0; 5],
            div: 0xABCC,
            tima_reload: false,
            serial: 0,
            pad: 0,
            dma_src: 0,
            dma_pos: 160,
            hdma_src: 0,
            hdma_dst: 0,
            hdma_len: 0xFF,
            hdma_on: false,
            dot: 0,
            ly: 0,
            mode: 0,
            mode3: 172,
            stat_line: false,
            window_line: 0,
            bg_pal: [0xFF; 64],
            obj_pal: [0xFF; 64],
            colors: [0; 64],
            frame: vec![0xFFFFFF; W * H],
            frame_done: false,
            frame_dots: 0,
            apu: Apu::new(),
            sound: Vec::new(),
            serial_out: Vec::new(),
        };
        gb.reset();
        Some(gb)
    }

    // ------------------------------------------------------------- horloge

    /// Quatre cycles du processeur.
    fn tick(&mut self) {
        if self.tima_reload {
            self.tima_reload = false;
            self.io[5] = self.io[6];
            self.io[0x0F] |= 4;
        }
        self.set_div(self.div.wrapping_add(4));
        if self.serial > 0 {
            self.serial -= 1;
            if self.serial == 0 {
                self.io[1] = 0xFF;
                self.io[2] &= 0x7F;
                self.io[0x0F] |= 8;
            }
        }
        if self.dma_pos < 160 {
            let v = self.raw_read(self.dma_src.wrapping_add(self.dma_pos));
            self.oam[self.dma_pos as usize] = v;
            self.dma_pos += 1;
        }
        let dots = if self.double { 2 } else { 4 };
        self.apu.run(dots, &mut self.sound);
        self.ppu(dots);
    }

    fn timer_bit(&self) -> u16 {
        const BIT: [u16; 4] = [1 << 9, 1 << 3, 1 << 5, 1 << 7];
        if self.io[7] & 4 != 0 {
            BIT[(self.io[7] & 3) as usize]
        } else {
            0
        }
    }

    fn set_div(&mut self, v: u16) {
        let fell = self.div & !v;
        self.div = v;
        if fell & self.timer_bit() != 0 {
            self.timer_step();
        }
        if fell & if self.double { 1 << 13 } else { 1 << 12 } != 0 {
            self.apu.sequencer();
        }
    }

    fn timer_step(&mut self) {
        let (v, over) = self.io[5].overflowing_add(1);
        self.io[5] = v;
        self.tima_reload |= over;
    }

    // ------------------------------------------------------------- image

    fn lcd_on(&self) -> bool {
        self.io[0x40] & 0x80 != 0
    }

    fn ppu(&mut self, dots: u32) {
        self.frame_dots += dots;
        if !self.lcd_on() {
            if self.frame_dots >= 70224 {
                self.frame.fill(0xFFFFFF);
                self.frame_done = true;
            }
            return;
        }
        self.dot += dots;
        if self.dot >= 456 {
            self.dot -= 456;
            self.ly += 1;
            if self.ly == 144 {
                self.mode = 1;
                self.io[0x0F] |= 1;
                self.frame_done = true;
            } else if self.ly == 154 {
                self.ly = 0;
                self.window_line = 0;
            }
            if self.ly < 144 {
                self.mode = 2;
            }
        } else if self.ly < 144 {
            if self.mode == 2 && self.dot >= 80 {
                self.mode = 3;
                self.mode3 = 172 + (self.io[0x43] & 7) as u32 + self.line_sprites().1 as u32 * 6;
            } else if self.mode == 3 && self.dot >= 80 + self.mode3 {
                self.draw_line();
                self.mode = 0;
                if self.hdma_on {
                    self.hdma_block();
                }
            }
        }
        self.update_stat();
    }

    /// Ligne lue par le programme : la 153 se présente comme la 0 presque aussitôt.
    fn visible_ly(&self) -> u8 {
        if self.ly == 153 && self.dot >= 4 {
            0
        } else {
            self.ly
        }
    }

    fn update_stat(&mut self) {
        let s = self.io[0x41];
        let same = self.visible_ly() == self.io[0x45];
        let line = self.lcd_on()
            && ((s & 0x40 != 0 && same)
                || (s & 0x08 != 0 && self.mode == 0)
                || (s & 0x10 != 0 && self.mode == 1)
                || (s & 0x20 != 0 && (self.mode == 2 || (self.ly == 144 && self.dot < 4))));
        if line && !self.stat_line {
            self.io[0x0F] |= 2;
        }
        self.stat_line = line;
    }

    fn line_sprites(&self) -> ([u8; 10], usize) {
        let (mut list, mut n) = ([0; 10], 0);
        if self.io[0x40] & 2 != 0 {
            let height = if self.io[0x40] & 4 != 0 { 16 } else { 8 };
            for i in 0..40u8 {
                let y = self.oam[i as usize * 4] as i16 - 16;
                if (y..y + height).contains(&(self.ly as i16)) {
                    list[n] = i;
                    n += 1;
                    if n == 10 {
                        break;
                    }
                }
            }
        }
        (list, n)
    }

    fn draw_line(&mut self) {
        const GREY: [u32; 4] = [0xFFFFFF, 0xAAAAAA, 0x555555, 0x000000];
        let shade = |pal: u8, c: u8| GREY[(pal >> (c * 2) & 3) as usize];
        let lcdc = self.io[0x40];
        let ly = self.ly as usize;
        // Numéro de couleur du décor (0 à 3) et sa priorité sur les personnages.
        let mut bg = [0u8; W];
        let mut front = [false; W];
        let mut line = [GREY[0]; W];

        if self.cgb || lcdc & 1 != 0 {
            let (wx, wy) = (self.io[0x4B] as usize, self.io[0x4A] as usize);
            let window_at = if lcdc & 0x20 != 0 && wy <= ly && wx < 167 { wx.saturating_sub(7) } else { W };
            for (from, to, in_window) in [(0, window_at, false), (window_at, W, true)] {
                let (map, y, x0) = if in_window {
                    (lcdc & 0x40 != 0, self.window_line as usize, 7usize.wrapping_sub(wx))
                } else {
                    (lcdc & 8 != 0, (ly + self.io[0x42] as usize) & 255, self.io[0x43] as usize)
                };
                let row = if map { 0x1C00 } else { 0x1800 } + (y / 8) * 32;
                let mut x = from;
                while x < to {
                    let mx = x.wrapping_add(x0) & 255;
                    let cell = row + mx / 8;
                    let tile = self.vram[cell];
                    let attr = if self.cgb { self.vram[cell + 0x2000] } else { 0 };
                    let base = if lcdc & 0x10 != 0 { tile as usize * 16 } else { (0x1000 + tile as i8 as i32 * 16) as usize };
                    let fy = if attr & 0x40 != 0 { 7 - y % 8 } else { y % 8 };
                    let at = base + fy * 2 + if attr & 8 != 0 { 0x2000 } else { 0 };
                    let (lo, hi) = (self.vram[at], self.vram[at + 1]);
                    for px in mx % 8..8 {
                        if x >= to {
                            break;
                        }
                        let bit = if attr & 0x20 != 0 { px } else { 7 - px };
                        let c = lo >> bit & 1 | (hi >> bit & 1) << 1;
                        bg[x] = c;
                        front[x] = attr & 0x80 != 0;
                        line[x] = if self.cgb { self.colors[((attr & 7) * 4 + c) as usize] } else { shade(self.io[0x47], c) };
                        x += 1;
                    }
                }
            }
            if window_at < W {
                self.window_line += 1;
            }
        }

        let (list, n) = self.line_sprites();
        let height = if lcdc & 4 != 0 { 16 } else { 8 };
        let under = line;
        // Personnage visible sur chaque pixel : le premier en mémoire sur GBC, le plus à gauche sur Game Boy.
        let mut owner = [u16::MAX; W];
        for &i in &list[..n] {
            let o = &self.oam[i as usize * 4..i as usize * 4 + 4];
            let (sy, sx, attr) = (o[0] as i16 - 16, o[1] as i16 - 8, o[3]);
            let tile = if height == 16 { o[2] & 0xFE } else { o[2] } as usize;
            let mut row = (self.ly as i16 - sy) as usize;
            if attr & 0x40 != 0 {
                row = height - 1 - row;
            }
            let at = tile * 16 + row * 2 + if self.cgb && attr & 8 != 0 { 0x2000 } else { 0 };
            let (lo, hi) = (self.vram[at], self.vram[at + 1]);
            let rank = if self.cgb { i as u16 } else { o[1] as u16 };
            for px in 0..8i16 {
                let x = sx + px;
                if !(0..W as i16).contains(&x) {
                    continue;
                }
                let x = x as usize;
                let bit = if attr & 0x20 != 0 { px } else { 7 - px };
                let c = lo >> bit & 1 | (hi >> bit & 1) << 1;
                if c == 0 || owner[x] <= rank {
                    continue;
                }
                owner[x] = rank;
                let hidden = bg[x] != 0 && (attr & 0x80 != 0 || front[x]) && (!self.cgb || lcdc & 1 != 0);
                line[x] = if hidden {
                    under[x]
                } else if self.cgb {
                    self.colors[(32 + (attr & 7) * 4 + c) as usize]
                } else {
                    shade(self.io[if attr & 0x10 != 0 { 0x49 } else { 0x48 }], c)
                };
            }
        }
        self.frame[ly * W..(ly + 1) * W].copy_from_slice(&line);
    }

    /// Couleurs telles que les montrait l'écran de la Game Boy Color.
    fn set_color(&mut self, i: usize) {
        let p = if i < 32 { &self.bg_pal[i * 2..] } else { &self.obj_pal[(i - 32) * 2..] };
        let v = p[0] as u32 | (p[1] as u32) << 8;
        let (r, g, b) = (v & 31, v >> 5 & 31, v >> 10 & 31);
        self.colors[i] = ((r * 13 + g * 2 + b) >> 1) << 16 | ((g * 3 + b) << 1) << 8 | (r * 3 + g * 2 + b * 11) >> 1;
    }

    fn hdma_block(&mut self) {
        let bank = (self.io[0x4F] & 1) as usize * 0x2000;
        for _ in 0..16 {
            let v = self.raw_read(self.hdma_src);
            self.vram[(self.hdma_dst & 0x1FFF) as usize + bank] = v;
            self.hdma_src = self.hdma_src.wrapping_add(1);
            self.hdma_dst = self.hdma_dst.wrapping_add(1);
        }
        self.hdma_len = self.hdma_len.wrapping_sub(1);
        if self.hdma_len & 0x7F == 0x7F {
            self.hdma_len = 0xFF;
            self.hdma_on = false;
        }
    }

    // ------------------------------------------------------------- mémoire

    fn vram_at(&self, a: u16) -> usize {
        (a & 0x1FFF) as usize + (self.io[0x4F] & 1) as usize * 0x2000
    }

    fn wram_at(&self, a: u16) -> usize {
        let bank = if a & 0x1000 == 0 {
            0
        } else if self.cgb {
            (self.io[0x70] & 7).max(1) as usize
        } else {
            1
        };
        bank * 0x1000 + (a & 0xFFF) as usize
    }

    fn rom_at(&self, a: u16) -> usize {
        let bank = match (self.mapper, a < 0x4000) {
            (Mapper::Mbc1, true) if self.mbc1_mode => (self.ram_bank as usize) << 5,
            (_, true) => 0,
            (Mapper::Mbc1, _) => self.rom_bank as usize | (self.ram_bank as usize) << 5,
            _ => self.rom_bank as usize,
        };
        (bank & self.rom_mask) * 0x4000 + (a & 0x3FFF) as usize
    }

    fn ram_at(&self, a: u16) -> usize {
        let bank = match self.mapper {
            Mapper::Mbc1 if !self.mbc1_mode => 0,
            _ => self.ram_bank as usize,
        };
        (bank * 0x2000 + (a & 0x1FFF) as usize) % self.ram.len().max(1)
    }

    /// Horloge de la cartouche : elle suit celle de l'ordinateur.
    fn clock_now(&self) -> [u8; 5] {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let days = t / 86400 % 140; // sous la limite où les jeux remettent le compteur à zéro
        [(t % 60) as u8, (t / 60 % 60) as u8, (t / 3600 % 24) as u8, days as u8, 0]
    }

    fn raw_read(&self, a: u16) -> u8 {
        match a {
            0..=0x7FFF => self.rom[self.rom_at(a)],
            0x8000..=0x9FFF => self.vram[self.vram_at(a)],
            0xA000..=0xBFFF => {
                if !self.ram_on {
                    0xFF
                } else if self.mapper == Mapper::Mbc3 && self.ram_bank >= 8 {
                    self.rtc_latched.get(self.ram_bank as usize - 8).copied().unwrap_or(0xFF)
                } else if self.ram.is_empty() {
                    0xFF
                } else if self.mapper == Mapper::Mbc2 {
                    self.ram[(a & 0x1FF) as usize] | 0xF0
                } else {
                    self.ram[self.ram_at(a)]
                }
            }
            0xC000..=0xFDFF => self.wram[self.wram_at(a)],
            0xFE00..=0xFE9F => self.oam[(a & 0xFF) as usize],
            0xFEA0..=0xFEFF => 0,
            0xFF00..=0xFF7F => self.io_read((a & 0x7F) as usize),
            0xFF80..=0xFFFE => self.hram[(a & 0x7F) as usize],
            0xFFFF => self.ie,
        }
    }

    fn io_read(&self, i: usize) -> u8 {
        match i {
            0x00 => {
                let sel = self.io[0];
                let mut low = 0x0F;
                if sel & 0x10 == 0 {
                    low &= !(self.pad & 0x0F);
                }
                if sel & 0x20 == 0 {
                    low &= !(self.pad >> 4);
                }
                0xC0 | sel & 0x30 | low
            }
            0x01 | 0x05 | 0x06 | 0x40 | 0x42 | 0x43 | 0x45..=0x4B => self.io[i],
            0x02 => self.io[2] | if self.cgb { 0x7C } else { 0x7E },
            0x04 => (self.div >> 8) as u8,
            0x07 => self.io[7] | 0xF8,
            0x0F => self.io[0x0F] | 0xE0,
            0x10..=0x3F => self.apu.read(i),
            0x41 => {
                let mode = if self.lcd_on() { self.mode } else { 0 };
                0x80 | self.io[0x41] & 0x78 | ((self.visible_ly() == self.io[0x45]) as u8) << 2 | mode
            }
            0x44 => self.visible_ly(),
            _ if !self.cgb => 0xFF,
            0x4D => 0x7E | (self.double as u8) << 7 | self.speed_switch as u8,
            0x4F => self.io[i] | 0xFE,
            0x55 if self.hdma_on => self.hdma_len & 0x7F,
            0x55 => self.hdma_len | 0x80,
            0x68 | 0x6A => self.io[i] | 0x40,
            0x69 => self.bg_pal[(self.io[0x68] & 63) as usize],
            0x6B => self.obj_pal[(self.io[0x6A] & 63) as usize],
            0x70 => self.io[i] | 0xF8,
            0x72..=0x74 => self.io[i],
            _ => 0xFF,
        }
    }

    fn read(&mut self, a: u16) -> u8 {
        self.tick();
        // Pendant la copie des personnages, ils sont illisibles.
        if self.dma_pos < 160 && (0xFE00..0xFEA0).contains(&a) {
            return 0xFF;
        }
        self.raw_read(a)
    }

    fn write(&mut self, a: u16, v: u8) {
        self.tick();
        match a {
            0..=0x7FFF => self.mapper_write(a, v),
            0x8000..=0x9FFF => {
                let i = self.vram_at(a);
                self.vram[i] = v;
            }
            0xA000..=0xBFFF => {
                if self.ram_on && !self.ram.is_empty() && !(self.mapper == Mapper::Mbc3 && self.ram_bank >= 8) {
                    let i = if self.mapper == Mapper::Mbc2 { (a & 0x1FF) as usize } else { self.ram_at(a) };
                    self.ram[i] = v;
                }
            }
            0xC000..=0xFDFF => {
                let i = self.wram_at(a);
                self.wram[i] = v;
            }
            0xFE00..=0xFE9F => {
                if self.dma_pos >= 160 {
                    self.oam[(a & 0xFF) as usize] = v;
                }
            }
            0xFEA0..=0xFEFF => {}
            0xFF00..=0xFF7F => self.io_write((a & 0x7F) as usize, v),
            0xFF80..=0xFFFE => self.hram[(a & 0x7F) as usize] = v,
            0xFFFF => self.ie = v,
        }
    }

    fn mapper_write(&mut self, a: u16, v: u8) {
        match (self.mapper, a >> 13) {
            (Mapper::None, _) => {}
            (Mapper::Mbc2, 0 | 1) => {
                if a & 0x100 == 0 {
                    self.ram_on = v & 15 == 10;
                } else {
                    self.rom_bank = (v & 15).max(1) as u16;
                }
            }
            (Mapper::Mbc2, _) => {}
            (_, 0) => self.ram_on = v & 15 == 10,
            (Mapper::Mbc1, 1) => self.rom_bank = (v & 31).max(1) as u16,
            (Mapper::Mbc1, 2) => self.ram_bank = v & 3,
            (Mapper::Mbc1, _) => self.mbc1_mode = v & 1 != 0,
            (Mapper::Mbc3, 1) => self.rom_bank = v.max(1) as u16,
            (Mapper::Mbc3, 2) => self.ram_bank = v & 15,
            (Mapper::Mbc3, _) => self.rtc_latched = self.clock_now(),
            (Mapper::Mbc5, 1) if a < 0x3000 => self.rom_bank = self.rom_bank & 0x100 | v as u16,
            (Mapper::Mbc5, 1) => self.rom_bank = self.rom_bank & 0xFF | (v as u16 & 1) << 8,
            (Mapper::Mbc5, 2) => self.ram_bank = v & 15,
            (Mapper::Mbc5, _) => {}
        }
    }

    fn io_write(&mut self, i: usize, v: u8) {
        match i {
            0x02 => {
                self.io[2] = v;
                if v & 0x81 == 0x81 {
                    if self.serial_out.len() < 1 << 16 {
                        self.serial_out.push(self.io[1]);
                    }
                    self.serial = 1024;
                }
            }
            0x04 => self.set_div(0),
            0x05 => {
                self.io[5] = v;
                self.tima_reload = false;
            }
            0x07 => {
                let before = self.div & self.timer_bit() != 0;
                self.io[7] = v;
                if before && self.div & self.timer_bit() == 0 {
                    self.timer_step();
                }
            }
            0x10..=0x3F => self.apu.write(i, v),
            0x40 => {
                let was = self.lcd_on();
                self.io[0x40] = v;
                if was != self.lcd_on() {
                    self.dot = 0;
                    self.ly = 0;
                    self.window_line = 0;
                    self.mode = if was { 0 } else { 2 };
                    if was && self.hdma_on {
                        self.hdma_block();
                    }
                }
                self.update_stat();
            }
            0x41 => {
                self.io[0x41] = v & 0x78;
                self.update_stat();
            }
            0x44 => {}
            0x45 => {
                self.io[0x45] = v;
                self.update_stat();
            }
            0x46 => {
                self.io[0x46] = v;
                self.dma_src = (v as u16) << 8;
                self.dma_pos = 0;
            }
            0x4D if self.cgb => self.speed_switch = v & 1 != 0,
            0x4F if !self.cgb => {}
            0x51 => self.hdma_src = self.hdma_src & 0xFF | (v as u16) << 8,
            0x52 => self.hdma_src = self.hdma_src & 0xFF00 | (v & 0xF0) as u16,
            0x53 => self.hdma_dst = self.hdma_dst & 0xFF | ((v & 0x1F) as u16) << 8,
            0x54 => self.hdma_dst = self.hdma_dst & 0xFF00 | (v & 0xF0) as u16,
            0x55 if self.cgb => {
                if self.hdma_on && v & 0x80 == 0 {
                    self.hdma_on = false;
                    self.hdma_len |= 0x80;
                } else if v & 0x80 != 0 {
                    self.hdma_len = v & 0x7F;
                    self.hdma_on = true;
                    if !self.lcd_on() || self.mode == 0 {
                        self.hdma_block();
                    }
                } else {
                    self.hdma_len = v;
                    for _ in 0..=v {
                        self.hdma_block();
                        for _ in 0..if self.double { 16 } else { 8 } {
                            self.tick();
                        }
                    }
                }
            }
            0x69 | 0x6B if self.cgb => {
                let index = self.io[i - 1];
                let at = (index & 63) as usize;
                if i == 0x69 {
                    self.bg_pal[at] = v;
                    self.set_color(at / 2);
                } else {
                    self.obj_pal[at] = v;
                    self.set_color(32 + at / 2);
                }
                if index & 0x80 != 0 {
                    self.io[i - 1] = 0x80 | (index + 1) & 63;
                }
            }
            _ => self.io[i] = v,
        }
    }

    // ------------------------------------------------------------- processeur

    fn fetch(&mut self) -> u8 {
        let v = self.read(self.pc);
        if self.halt_bug {
            self.halt_bug = false;
        } else {
            self.pc = self.pc.wrapping_add(1);
        }
        v
    }

    fn fetch16(&mut self) -> u16 {
        let lo = self.fetch() as u16;
        lo | (self.fetch() as u16) << 8
    }

    fn pair(&self, i: u8) -> u16 {
        (self.r[i as usize * 2] as u16) << 8 | self.r[i as usize * 2 + 1] as u16
    }

    fn set_pair(&mut self, i: u8, v: u16) {
        self.r[i as usize * 2] = (v >> 8) as u8;
        self.r[i as usize * 2 + 1] = v as u8;
    }

    /// Opérande dans l'ordre du code machine : B, C, D, E, H, L, (HL), A.
    fn get(&mut self, i: u8) -> u8 {
        if i == 6 {
            self.read(self.pair(2))
        } else {
            self.r[i as usize]
        }
    }

    fn set(&mut self, i: u8, v: u8) {
        if i == 6 {
            self.write(self.pair(2), v);
        } else {
            self.r[i as usize] = v;
        }
    }

    fn push(&mut self, v: u16) {
        self.tick();
        self.sp = self.sp.wrapping_sub(1);
        self.write(self.sp, (v >> 8) as u8);
        self.sp = self.sp.wrapping_sub(1);
        self.write(self.sp, v as u8);
    }

    fn pop(&mut self) -> u16 {
        let lo = self.read(self.sp) as u16;
        self.sp = self.sp.wrapping_add(1);
        let hi = self.read(self.sp) as u16;
        self.sp = self.sp.wrapping_add(1);
        hi << 8 | lo
    }

    fn flags(z: bool, n: bool, h: bool, c: bool) -> u8 {
        (z as u8) << 7 | (n as u8) << 6 | (h as u8) << 5 | (c as u8) << 4
    }

    fn alu(&mut self, op: u8, v: u8) {
        let a = self.r[7];
        let carry = (self.r[6] & C != 0) as u8;
        let (res, n, h, c) = match op {
            0 | 1 => {
                let c = if op == 1 { carry } else { 0 };
                let sum = a as u16 + v as u16 + c as u16;
                (sum as u8, false, (a & 15) + (v & 15) + c > 15, sum > 255)
            }
            2 | 3 | 7 => {
                let c = if op == 3 { carry } else { 0 };
                (a.wrapping_sub(v).wrapping_sub(c), true, a & 15 < (v & 15) + c, (a as u16) < v as u16 + c as u16)
            }
            4 => (a & v, false, true, false),
            5 => (a ^ v, false, false, false),
            _ => (a | v, false, false, false),
        };
        self.r[6] = Self::flags(res == 0, n, h, c);
        if op != 7 {
            self.r[7] = res;
        }
    }

    fn cond(&self, i: u8) -> bool {
        let f = self.r[6];
        match i & 3 {
            0 => f & Z == 0,
            1 => f & Z != 0,
            2 => f & C == 0,
            _ => f & C != 0,
        }
    }

    fn rotate(&mut self, op: u8, v: u8) -> u8 {
        let c = (self.r[6] & C != 0) as u8;
        let (res, out) = match op {
            0 => (v.rotate_left(1), v >> 7),
            1 => (v.rotate_right(1), v & 1),
            2 => (v << 1 | c, v >> 7),
            3 => (v >> 1 | c << 7, v & 1),
            4 => (v << 1, v >> 7),
            5 => ((v as i8 >> 1) as u8, v & 1),
            6 => (v.rotate_left(4), 0),
            _ => (v >> 1, v & 1),
        };
        self.r[6] = Self::flags(res == 0, false, false, out != 0);
        res
    }

    fn add_sp(&mut self) -> u16 {
        let v = self.fetch();
        let sp = self.sp;
        self.r[6] = Self::flags(false, false, (sp & 15) + (v & 15) as u16 > 15, (sp & 255) + v as u16 > 255);
        self.tick();
        sp.wrapping_add(v as i8 as u16)
    }

    fn pending(&self) -> u8 {
        self.ie & self.io[0x0F] & 31
    }

    fn interrupts(&mut self) {
        if self.pending() == 0 {
            return;
        }
        self.halted = false;
        if !self.ime {
            return;
        }
        self.ime = false;
        self.tick();
        self.push(self.pc);
        // La pile vient peut-être d'écraser IE : le choix se fait après.
        let pending = self.pending();
        self.pc = 0;
        if pending != 0 {
            let i = pending.trailing_zeros() as u16;
            self.io[0x0F] &= !(1 << i);
            self.pc = 0x40 + i * 8;
        }
        self.tick();
    }

    pub fn step(&mut self) {
        self.interrupts();
        if self.halted {
            self.tick();
            return;
        }
        // L'instruction qui suit EI s'exécute avant toute interruption.
        self.ime |= std::mem::take(&mut self.ime_next);
        let op = self.fetch();
        let (x, y, z) = (op >> 6, op >> 3 & 7, op & 7);
        match (x, z) {
            (1, _) if op == 0x76 => {
                if !self.ime && self.pending() != 0 {
                    self.halt_bug = true;
                } else {
                    self.halted = true;
                }
            }
            (1, _) => {
                let v = self.get(z);
                self.set(y, v);
            }
            (2, _) => {
                let v = self.get(z);
                self.alu(y, v);
            }
            (0, _) => self.low_block(y, z),
            _ => self.high_block(y, z),
        }
    }

    fn low_block(&mut self, y: u8, z: u8) {
        let p = y >> 1;
        match z {
            0 => match y {
                0 => {}
                1 => {
                    let a = self.fetch16();
                    self.write(a, self.sp as u8);
                    self.write(a.wrapping_add(1), (self.sp >> 8) as u8);
                }
                2 => {
                    self.pc = self.pc.wrapping_add(1);
                    if self.speed_switch {
                        self.speed_switch = false;
                        self.double = !self.double;
                        self.set_div(0);
                        for _ in 0..2050 {
                            self.tick();
                        }
                    }
                }
                _ => {
                    let d = self.fetch() as i8;
                    if y == 3 || self.cond(y - 4) {
                        self.tick();
                        self.pc = self.pc.wrapping_add(d as u16);
                    }
                }
            },
            1 if y & 1 == 0 => {
                let v = self.fetch16();
                if p == 3 {
                    self.sp = v;
                } else {
                    self.set_pair(p, v);
                }
            }
            1 => {
                let (hl, v) = (self.pair(2), if p == 3 { self.sp } else { self.pair(p) });
                let sum = hl as u32 + v as u32;
                self.r[6] = self.r[6] & Z | Self::flags(false, false, (hl & 0xFFF) + (v & 0xFFF) > 0xFFF, sum > 0xFFFF);
                self.set_pair(2, sum as u16);
                self.tick();
            }
            2 => {
                let a = if p < 2 {
                    self.pair(p)
                } else {
                    let hl = self.pair(2);
                    self.set_pair(2, if p == 2 { hl.wrapping_add(1) } else { hl.wrapping_sub(1) });
                    hl
                };
                if y & 1 == 0 {
                    self.write(a, self.r[7]);
                } else {
                    self.r[7] = self.read(a);
                }
            }
            3 => {
                let v = if p == 3 { self.sp } else { self.pair(p) };
                let v = if y & 1 == 0 { v.wrapping_add(1) } else { v.wrapping_sub(1) };
                if p == 3 {
                    self.sp = v;
                } else {
                    self.set_pair(p, v);
                }
                self.tick();
            }
            4 => {
                let v = self.get(y).wrapping_add(1);
                self.r[6] = self.r[6] & C | Self::flags(v == 0, false, v & 15 == 0, false);
                self.set(y, v);
            }
            5 => {
                let v = self.get(y).wrapping_sub(1);
                self.r[6] = self.r[6] & C | Self::flags(v == 0, true, v & 15 == 15, false);
                self.set(y, v);
            }
            6 => {
                let v = self.fetch();
                self.set(y, v);
            }
            _ => match y {
                0..=3 => {
                    self.r[7] = self.rotate(y, self.r[7]);
                    self.r[6] &= C;
                }
                4 => self.decimal_adjust(),
                5 => {
                    self.r[7] = !self.r[7];
                    self.r[6] |= N | HF;
                }
                6 => self.r[6] = self.r[6] & Z | C,
                _ => self.r[6] = self.r[6] & (Z | C) ^ C,
            },
        }
    }

    fn decimal_adjust(&mut self) {
        let (mut a, f) = (self.r[7], self.r[6]);
        let mut carry = f & C != 0;
        if f & N == 0 {
            let low = f & HF != 0 || a & 15 > 9;
            carry |= a > 0x99;
            a = a.wrapping_add(if low { 6 } else { 0 } + if carry { 0x60 } else { 0 });
        } else {
            a = a.wrapping_sub(if f & HF != 0 { 6 } else { 0 } + if carry { 0x60 } else { 0 });
        }
        self.r[7] = a;
        self.r[6] = f & N | Self::flags(a == 0, false, false, carry);
    }

    fn high_block(&mut self, y: u8, z: u8) {
        let port = 0xFF00 | self.r[1] as u16;
        match z {
            0 => match y {
                0..=3 => {
                    self.tick();
                    if self.cond(y) {
                        self.pc = self.pop();
                        self.tick();
                    }
                }
                4 => {
                    let a = 0xFF00 | self.fetch() as u16;
                    self.write(a, self.r[7]);
                }
                5 => {
                    let v = self.add_sp();
                    self.tick();
                    self.sp = v;
                }
                6 => {
                    let a = 0xFF00 | self.fetch() as u16;
                    self.r[7] = self.read(a);
                }
                _ => {
                    let v = self.add_sp();
                    self.set_pair(2, v);
                }
            },
            1 => match y {
                0 | 2 | 4 => {
                    let v = self.pop();
                    self.set_pair(y >> 1, v);
                }
                6 => {
                    let v = self.pop();
                    self.r[7] = (v >> 8) as u8;
                    self.r[6] = v as u8 & 0xF0;
                }
                1 | 3 => {
                    self.pc = self.pop();
                    self.tick();
                    self.ime |= y == 3;
                }
                5 => self.pc = self.pair(2),
                _ => {
                    self.sp = self.pair(2);
                    self.tick();
                }
            },
            2 => match y {
                0..=3 => {
                    let a = self.fetch16();
                    if self.cond(y) {
                        self.tick();
                        self.pc = a;
                    }
                }
                4 => self.write(port, self.r[7]),
                5 => {
                    let a = self.fetch16();
                    self.write(a, self.r[7]);
                }
                6 => self.r[7] = self.read(port),
                _ => {
                    let a = self.fetch16();
                    self.r[7] = self.read(a);
                }
            },
            3 => match y {
                0 => {
                    let a = self.fetch16();
                    self.tick();
                    self.pc = a;
                }
                1 => self.bit_block(),
                6 => {
                    self.ime = false;
                    self.ime_next = false;
                }
                7 => self.ime_next = true,
                _ => self.freeze(),
            },
            4 if y < 4 => {
                let a = self.fetch16();
                if self.cond(y) {
                    self.push(self.pc);
                    self.pc = a;
                }
            }
            5 if y == 6 => self.push((self.r[7] as u16) << 8 | self.r[6] as u16),
            5 if y & 1 == 0 => self.push(self.pair(y >> 1)),
            5 if y == 1 => {
                let a = self.fetch16();
                self.push(self.pc);
                self.pc = a;
            }
            6 => {
                let v = self.fetch();
                self.alu(y, v);
            }
            7 => {
                self.push(self.pc);
                self.pc = y as u16 * 8;
            }
            _ => self.freeze(),
        }
    }

    /// Code invalide : la vraie console se fige aussi.
    fn freeze(&mut self) {
        self.pc = self.pc.wrapping_sub(1);
    }

    fn bit_block(&mut self) {
        let op = self.fetch();
        let (y, z) = (op >> 3 & 7, op & 7);
        let v = self.get(z);
        match op >> 6 {
            0 => {
                let v = self.rotate(y, v);
                self.set(z, v);
            }
            1 => self.r[6] = self.r[6] & C | Self::flags(v >> y & 1 == 0, false, true, false),
            2 => self.set(z, v & !(1 << y)),
            _ => self.set(z, v | 1 << y),
        }
    }
}

impl Machine for Gb {
    fn run_frame(&mut self, buttons: u16, audio: &mut Vec<i16>) {
        let keys = [pad::RIGHT, pad::LEFT, pad::UP, pad::DOWN, pad::A, pad::B, pad::SELECT, pad::START];
        let now = keys.iter().enumerate().fold(0, |b, (i, k)| b | ((buttons & k != 0) as u8) << i);
        if now & !self.pad != 0 {
            self.io[0x0F] |= 16;
        }
        self.pad = now;
        self.frame_done = false;
        while !self.frame_done {
            self.step();
        }
        self.frame_dots = 0;
        audio.append(&mut self.sound);
    }

    fn frame(&self) -> &[u32] {
        &self.frame
    }

    fn size(&self) -> (u32, u32) {
        (W as u32, H as u32)
    }

    fn aspect(&self) -> f32 {
        W as f32 / H as f32
    }

    fn fps(&self) -> f64 {
        CLOCK as f64 / 70224.0
    }

    fn reset(&mut self) {
        // État laissé par le programme de démarrage de la console.
        self.r = if self.cgb { [0, 0, 0xFF, 0x56, 0, 0x0D, 0x80, 0x11] } else { [0, 0x13, 0, 0xD8, 1, 0x4D, 0xB0, 0x01] };
        self.sp = 0xFFFE;
        self.pc = 0x100;
        self.ime = false;
        self.ime_next = false;
        self.halted = false;
        self.halt_bug = false;
        self.double = false;
        self.speed_switch = false;
        self.ie = 0;
        self.io.fill(0);
        for (i, v) in [(0x00, 0x30), (0x0F, 1), (0x40, 0x91), (0x47, 0xFC), (0x48, 0xFF), (0x49, 0xFF)] {
            self.io[i] = v;
        }
        self.rom_bank = 1;
        self.ram_bank = 0;
        self.ram_on = false;
        self.mbc1_mode = false;
        self.dma_pos = 160;
        self.hdma_on = false;
        self.hdma_len = 0xFF;
        self.dot = 0;
        self.ly = 0;
        self.mode = 2;
        self.window_line = 0;
        for i in 0..64 {
            self.set_color(i);
        }
        self.apu = Apu::new();
        for (i, v) in [(0x26, 0x80), (0x10, 0x80), (0x11, 0xBF), (0x12, 0xF3), (0x24, 0x77), (0x25, 0xF3)] {
            self.apu.write(i, v);
        }
    }

    fn save_ram(&mut self) -> &mut [u8] {
        let battery = matches!(self.rom[0x147], 0x03 | 0x06 | 0x09 | 0x0F | 0x10 | 0x13 | 0x1B | 0x1E);
        if battery {
            &mut self.ram
        } else {
            &mut []
        }
    }

    fn work_ram(&mut self) -> &mut [u8] {
        let len = if self.cgb { 0x8000 } else { 0x2000 };
        &mut self.wram[..len]
    }

    fn sync(&mut self, s: &mut Stream) {
        sync_fields!(s, self; r, sp, pc, ime, ime_next, halted, halt_bug, ram, wram, vram, oam, hram, io, ie, double, speed_switch,
            ram_on, rom_bank, ram_bank, mbc1_mode, rtc_latched, div, tima_reload, serial, dma_src, dma_pos, hdma_src, hdma_dst,
            hdma_len, hdma_on, dot, ly, mode, mode3, stat_line, window_line, bg_pal, obj_pal, frame_dots);
        self.apu.sync(s);
        if s.is_loading() {
            for i in 0..64 {
                self.set_color(i);
            }
        }
    }
}

//! Image de la NES, dessinée point par point.

use crate::nes_cart::Cart;
use crate::state::{Stream, Sync};
use crate::sync_fields;

#[rustfmt::skip]
const PALETTE: [u32; 64] = [
    0x626262, 0x001FB2, 0x2404C8, 0x5200B2, 0x730076, 0x800024, 0x730B00, 0x522800, 0x244400, 0x005700, 0x005C00, 0x005324, 0x003C76, 0, 0, 0,
    0xABABAB, 0x0D57FF, 0x4B30FF, 0x8A13FF, 0xBC08D6, 0xD21269, 0xC72E00, 0x9D5400, 0x607B00, 0x209800, 0x00A300, 0x009942, 0x007DB4, 0, 0, 0,
    0xFFFFFF, 0x53AEFF, 0x9085FF, 0xD365FF, 0xFF57FF, 0xFF5DCF, 0xFF7757, 0xFA9E00, 0xBDC700, 0x7AE700, 0x43F611, 0x26EF7E, 0x2CD5F6, 0x4E4E4E, 0, 0,
    0xFFFFFF, 0xB6E1FF, 0xCED1FF, 0xE9C3FF, 0xFFBCFF, 0xFFBDF4, 0xFFC6C3, 0xFFD59A, 0xE9E681, 0xCEF481, 0xB6FB9A, 0xA9FAC3, 0xA9F0F4, 0xB8B8B8, 0, 0,
];

#[derive(Clone, Copy, Default)]
struct Sprite {
    x: u8,
    lo: u8,
    hi: u8,
    attr: u8,
    first: bool,
}

pub struct Ppu {
    ctrl: u8,
    mask: u8,
    status: u8,
    oam_addr: u8,
    oam: Vec<u8>,
    pal: [u8; 32],
    colors: [u32; 32],
    // Défilement : adresse courante, adresse préparée, décalage fin, première ou seconde écriture.
    v: u16,
    t: u16,
    fine: u8,
    second: bool,
    buffer: u8,
    latch: u8,
    line: u16,
    dot: u16,
    odd: bool,
    missed: bool,
    tile: u8,
    attr: u8,
    lo: u8,
    hi: u8,
    bg: [u16; 4],
    sprites: [Sprite; 8],
    count: usize,
    pub frame: Vec<u32>,
    pub frame_done: bool,
}

impl Ppu {
    pub fn new() -> Self {
        Self {
            ctrl: 0,
            mask: 0,
            status: 0,
            oam_addr: 0,
            oam: vec![0; 256],
            pal: [0; 32],
            colors: [0; 32],
            v: 0,
            t: 0,
            fine: 0,
            second: false,
            buffer: 0,
            latch: 0,
            line: 261,
            dot: 0,
            odd: false,
            missed: false,
            tile: 0,
            attr: 0,
            lo: 0,
            hi: 0,
            bg: [0; 4],
            sprites: Default::default(),
            count: 0,
            frame: vec![0; 256 * 240],
            frame_done: false,
        }
    }

    pub fn reset(&mut self) {
        (self.ctrl, self.mask, self.status, self.second) = (0, 0, 0, false);
        self.update_colors();
    }

    pub fn nmi(&self) -> bool {
        self.ctrl & self.status & 0x80 != 0
    }

    fn rendering(&self) -> bool {
        self.mask & 0x18 != 0
    }

    fn update_colors(&mut self) {
        let grey = if self.mask & 1 != 0 { 0x30 } else { 0x3F };
        for i in 0..32 {
            let c = PALETTE[(self.pal[if i & 3 == 0 { 0 } else { i }] & grey) as usize];
            // Accentuation d'une couleur : les deux autres s'assombrissent.
            let dim = |shift: u32, others: u8| {
                let v = c >> shift & 255;
                if self.mask & others != 0 { v * 209 / 256 } else { v }
            };
            self.colors[i] = dim(16, 0xC0) << 16 | dim(8, 0xA0) << 8 | dim(0, 0x60);
        }
    }

    pub fn read(&mut self, reg: u16, cart: &mut Cart) -> u8 {
        match reg {
            2 => {
                self.latch = self.status & 0xE0 | self.latch & 0x1F;
                self.status &= 0x7F;
                self.second = false;
                // Lire juste avant la fin de l'image empêche le signal d'apparaître.
                self.missed = self.line == 241 && self.dot == 1;
            }
            4 => self.latch = self.oam[self.oam_addr as usize],
            7 => {
                let a = self.v & 0x3FFF;
                let v = cart.ppu_read(if a >= 0x3F00 { a - 0x1000 } else { a });
                self.latch = if a >= 0x3F00 { self.pal[Self::pal_at(a)] | self.latch & 0xC0 } else { self.buffer };
                self.buffer = v;
                self.advance(cart);
            }
            _ => {}
        }
        self.latch
    }

    pub fn write(&mut self, reg: u16, v: u8, cart: &mut Cart) {
        self.latch = v;
        match reg {
            0 => {
                self.ctrl = v;
                self.t = self.t & !0x0C00 | (v as u16 & 3) << 10;
            }
            1 => {
                self.mask = v;
                self.update_colors();
            }
            3 => self.oam_addr = v,
            4 => {
                // Les bits 2 à 4 des attributs n'existent pas.
                self.oam[self.oam_addr as usize] = if self.oam_addr & 3 == 2 { v & 0xE3 } else { v };
                self.oam_addr = self.oam_addr.wrapping_add(1);
            }
            5 if !self.second => {
                self.t = self.t & !0x1F | v as u16 >> 3;
                self.fine = v & 7;
                self.second = true;
            }
            5 => {
                self.t = self.t & !0x73E0 | (v as u16 & 7) << 12 | (v as u16 & 0xF8) << 2;
                self.second = false;
            }
            6 if !self.second => {
                self.t = self.t & 0xFF | (v as u16 & 0x3F) << 8;
                self.second = true;
            }
            6 => {
                self.t = self.t & 0xFF00 | v as u16;
                self.v = self.t;
                self.second = false;
                cart.a12(self.v & 0x1000 != 0);
            }
            7 => {
                let a = self.v & 0x3FFF;
                if a >= 0x3F00 {
                    self.pal[Self::pal_at(a)] = v & 0x3F;
                    self.update_colors();
                } else {
                    cart.ppu_write(a, v);
                }
                self.advance(cart);
            }
            _ => {}
        }
    }

    fn advance(&mut self, cart: &mut Cart) {
        self.v = self.v.wrapping_add(if self.ctrl & 4 != 0 { 32 } else { 1 }) & 0x7FFF;
        if !self.rendering() {
            cart.a12(self.v & 0x1000 != 0);
        }
    }

    fn pal_at(a: u16) -> usize {
        let i = (a & 31) as usize;
        if i & 0x13 == 0x10 { i & 15 } else { i }
    }

    #[inline]
    pub fn dot(&mut self, cart: &mut Cart) {
        if self.line < 240 || self.line == 261 {
            if self.rendering() {
                self.render_dot(cart);
            } else if self.line < 240 && (1..=256).contains(&self.dot) {
                // Affichage coupé : couleur de fond, ou celle que désigne l'adresse courante.
                let i = if self.v & 0x3F00 == 0x3F00 { Self::pal_at(self.v) } else { 0 };
                self.frame[self.line as usize * 256 + self.dot as usize - 1] = self.colors[i];
            }
            if self.line == 261 && self.dot == 1 {
                self.status &= 0x1F;
            }
        } else if self.line == 241 && self.dot == 1 {
            if !std::mem::take(&mut self.missed) {
                self.status |= 0x80;
            }
            self.frame_done = true;
        }
        self.dot += 1;
        if self.dot == 341 || (self.dot == 340 && self.line == 261 && self.odd && self.rendering()) {
            self.dot = 0;
            self.line += 1;
            if self.line == 262 {
                self.line = 0;
                self.odd = !self.odd;
            }
        }
    }

    fn render_dot(&mut self, cart: &mut Cart) {
        let d = self.dot;
        if self.line < 240 && (1..=256).contains(&d) {
            self.pixel(d as usize - 1);
        }
        if (1..=256).contains(&d) || (321..=336).contains(&d) {
            for r in &mut self.bg {
                *r <<= 1;
            }
            self.fetch(d, cart);
        }
        match d {
            256 => self.next_row(),
            257 => {
                self.v = self.v & !0x041F | self.t & 0x041F;
                self.load_sprites(cart);
            }
            // Accès aux motifs des personnages puis du décor : c'est ce que compte la puce MMC3.
            260 => cart.scanline(self.ctrl & 0x08 != 0 || self.ctrl & 0x20 != 0, false),
            324 => cart.scanline(self.ctrl & 0x10 != 0, true),
            280..=304 if self.line == 261 => self.v = self.v & !0x7BE0 | self.t & 0x7BE0,
            _ => {}
        }
    }

    #[inline]
    fn fetch(&mut self, d: u16, cart: &mut Cart) {
        let pattern = (self.ctrl as u16 & 0x10) << 8 | (self.tile as u16) << 4 | self.v >> 12 & 7;
        match d & 7 {
            2 => self.tile = cart.ppu_read(0x2000 | self.v & 0xFFF),
            4 => {
                let a = 0x23C0 | self.v & 0xC00 | self.v >> 4 & 0x38 | self.v >> 2 & 7;
                self.attr = cart.ppu_read(a) >> ((self.v >> 4 & 4) | self.v & 2) & 3;
            }
            6 => self.lo = cart.ppu_read(pattern),
            0 => {
                self.hi = cart.ppu_read(pattern | 8);
                self.bg[0] = self.bg[0] & 0xFF00 | self.lo as u16;
                self.bg[1] = self.bg[1] & 0xFF00 | self.hi as u16;
                self.bg[2] = self.bg[2] & 0xFF00 | if self.attr & 1 != 0 { 0xFF } else { 0 };
                self.bg[3] = self.bg[3] & 0xFF00 | if self.attr & 2 != 0 { 0xFF } else { 0 };
                self.v = if self.v & 31 == 31 { (self.v & !31) ^ 0x400 } else { self.v + 1 };
            }
            _ => {}
        }
    }

    fn next_row(&mut self) {
        if self.v & 0x7000 != 0x7000 {
            self.v += 0x1000;
            return;
        }
        self.v &= !0x7000;
        self.v = match self.v >> 5 & 31 {
            29 => (self.v & !0x3E0) ^ 0x800,
            31 => self.v & !0x3E0,
            _ => self.v + 0x20,
        };
    }

    #[inline]
    fn pixel(&mut self, x: usize) {
        let mut color = 0;
        if self.mask & 8 != 0 && (x >= 8 || self.mask & 2 != 0) {
            let bit = 15 - self.fine;
            let get = |r: u16| (r >> bit & 1) as usize;
            color = get(self.bg[0]) | get(self.bg[1]) << 1;
            if color != 0 {
                color |= get(self.bg[2]) << 2 | get(self.bg[3]) << 3;
            }
        }
        if self.mask & 16 != 0 && (x >= 8 || self.mask & 4 != 0) {
            for s in &self.sprites[..self.count] {
                let dx = x.wrapping_sub(s.x as usize);
                if dx >= 8 {
                    continue;
                }
                let c = (s.lo >> (7 - dx) & 1) as usize | ((s.hi >> (7 - dx) & 1) as usize) << 1;
                if c == 0 {
                    continue;
                }
                if s.first && color != 0 && x != 255 {
                    self.status |= 0x40;
                }
                if color == 0 || s.attr & 0x20 == 0 {
                    color = 0x10 | ((s.attr & 3) as usize) << 2 | c;
                }
                break;
            }
        }
        self.frame[self.line as usize * 256 + x] = self.colors[color];
    }

    /// Choisit les huit personnages de la ligne suivante et lit leurs motifs.
    fn load_sprites(&mut self, cart: &mut Cart) {
        self.count = 0;
        self.oam_addr = 0;
        if self.line == 261 {
            return;
        }
        let height = if self.ctrl & 0x20 != 0 { 16 } else { 8 };
        for i in 0..64 {
            let o = [self.oam[i * 4], self.oam[i * 4 + 1], self.oam[i * 4 + 2], self.oam[i * 4 + 3]];
            let mut row = self.line.wrapping_sub(o[0] as u16);
            if row >= height {
                continue;
            }
            if self.count == 8 {
                self.status |= 0x20;
                break;
            }
            if o[2] & 0x80 != 0 {
                row = height - 1 - row;
            }
            let a = if height == 16 {
                (o[1] as u16 & 1) << 12 | (o[1] as u16 & 0xFE) << 4 | (row & 8) << 1 | row & 7
            } else {
                (self.ctrl as u16 & 8) << 9 | (o[1] as u16) << 4 | row
            };
            let (mut lo, mut hi) = (cart.ppu_read(a), cart.ppu_read(a | 8));
            if o[2] & 0x40 != 0 {
                (lo, hi) = (lo.reverse_bits(), hi.reverse_bits());
            }
            self.sprites[self.count] = Sprite { x: o[3], lo, hi, attr: o[2], first: i == 0 };
            self.count += 1;
        }
    }
}

impl Sync for Ppu {
    fn sync(&mut self, s: &mut Stream) {
        sync_fields!(s, self; ctrl, mask, status, oam_addr, oam, pal, v, t, fine, second, buffer, latch, line, dot, odd, missed, tile, attr, lo, hi);
        for r in &mut self.bg {
            r.sync(s);
        }
        let mut n = self.count as u8;
        n.sync(s);
        self.count = n.min(8) as usize;
        for p in &mut self.sprites {
            sync_fields!(s, p; x, lo, hi, attr, first);
        }
        if s.is_loading() {
            self.update_colors();
        }
    }
}

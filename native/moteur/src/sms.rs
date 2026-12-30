//! Master System et Game Gear : image en mode 4, son PSG, cartouches Sega, Codemasters et coréennes.

use crate::apu::Mixer;
use crate::state::{Stream, Sync};
use crate::z80::{Bus, Z80};
use crate::{pad, sync_fields, Machine};

const CLOCK: u32 = 3_579_545;
const LINE: i32 = 228;

/// Couleurs fixes des anciens modes, hérités de la SG-1000.
#[rustfmt::skip]
const OLD_COLORS: [u32; 16] = [
    0, 0, 0x00AA00, 0x00FF00, 0x000055, 0x0000FF, 0x550000, 0x00FFFF, 0xAA0000, 0xFF0000, 0x555500, 0xFFFF00, 0x005500, 0xFF00FF, 0x555555, 0xFFFFFF,
];

struct Vdp {
    vram: Vec<u8>,
    cram: [u8; 64],
    colors: [u32; 32],
    reg: [u8; 16],
    addr: u16,
    code: u8,
    low: u8,
    second: bool,
    buffer: u8,
    status: u8,
    line_irq: bool,
    counter: u8,
    vscroll: u8,
    line: u16,
    gg: bool,
}

impl Vdp {
    fn new(gg: bool) -> Self {
        let mut v = Self {
            vram: vec![0; 0x4000],
            cram: [0; 64],
            colors: [0; 32],
            reg: [0; 16],
            addr: 0,
            code: 0,
            low: 0,
            second: false,
            buffer: 0,
            status: 0,
            line_irq: false,
            counter: 0xFF,
            vscroll: 0,
            line: 0,
            gg,
        };
        // Réglages laissés par le programme de démarrage de la console.
        v.reg[..11].copy_from_slice(&[0x36, 0x80, 0xFF, 0xFF, 0xFF, 0xFF, 0xFB, 0, 0, 0, 0xFF]);
        v
    }

    /// Hauteur de l'image : les modes étendus n'existent que sur la seconde version de la puce.
    fn height(&self) -> u16 {
        match (self.reg[0] & 6 == 6, self.reg[1] & 0x18) {
            (true, 0x10) => 224,
            (true, 0x08) => 240,
            _ => 192,
        }
    }

    fn irq(&self) -> bool {
        self.status & 0x80 != 0 && self.reg[1] & 0x20 != 0 || self.line_irq && self.reg[0] & 0x10 != 0
    }

    fn v_counter(&self) -> u8 {
        let last = match self.height() {
            224 => 0xEA,
            240 => 0x105,
            _ => 0xDA,
        };
        (if self.line > last { self.line - 6 } else { self.line }) as u8
    }

    fn read_status(&mut self) -> u8 {
        let s = self.status | 0x1F;
        self.status = 0;
        self.line_irq = false;
        self.second = false;
        s
    }

    fn read_data(&mut self) -> u8 {
        self.second = false;
        let v = self.buffer;
        self.buffer = self.vram[self.addr as usize];
        self.addr = (self.addr + 1) & 0x3FFF;
        v
    }

    fn write_data(&mut self, v: u8) {
        self.second = false;
        self.buffer = v;
        if self.code != 3 {
            self.vram[self.addr as usize] = v;
        } else if self.gg {
            let i = (self.addr & 0x3F) as usize;
            // La couleur n'est enregistrée qu'à l'écriture de son second octet.
            if i & 1 == 0 {
                self.low = v;
            } else {
                self.cram[i - 1] = self.low;
                self.cram[i] = v;
                self.update_color(i >> 1);
            }
        } else {
            let i = (self.addr & 0x1F) as usize;
            self.cram[i] = v;
            self.update_color(i);
        }
        self.addr = (self.addr + 1) & 0x3FFF;
    }

    fn update_color(&mut self, i: usize) {
        self.colors[i] = if self.gg {
            let (rg, b) = (self.cram[i * 2] as u32, self.cram[i * 2 + 1] as u32);
            (rg & 15) * 17 << 16 | (rg >> 4) * 17 << 8 | (b & 15) * 17
        } else {
            let c = self.cram[i] as u32;
            (c & 3) * 85 << 16 | (c >> 2 & 3) * 85 << 8 | (c >> 4 & 3) * 85
        };
    }

    fn write_control(&mut self, v: u8) {
        self.second = !self.second;
        if self.second {
            self.addr = self.addr & 0x3F00 | v as u16;
            return;
        }
        self.addr = self.addr & 0xFF | (v as u16 & 0x3F) << 8;
        self.code = v >> 6;
        match self.code {
            0 => {
                self.buffer = self.vram[self.addr as usize];
                self.addr = (self.addr + 1) & 0x3FFF;
            }
            2 => self.reg[(v & 15) as usize] = self.addr as u8,
            _ => {}
        }
    }

    /// Début de ligne : dessin, compteur de lignes et interruption de fin d'image.
    fn begin_line(&mut self, line: u16, frame: &mut [u32]) {
        self.line = line;
        let height = self.height();
        if line == 0 {
            self.vscroll = self.reg[9];
        }
        if line < height {
            let mut row = [0u32; 256];
            self.render(line as usize, &mut row);
            if !self.gg {
                frame[line as usize * 256..][..256].copy_from_slice(&row);
            } else {
                let y = (line as usize).wrapping_sub((height as usize - 144) / 2);
                if y < 144 {
                    frame[y * 160..][..160].copy_from_slice(&row[48..208]);
                }
            }
        }
        if line <= height {
            let (c, under) = self.counter.overflowing_sub(1);
            self.counter = if under { self.reg[10] } else { c };
            self.line_irq |= under;
        } else {
            self.counter = self.reg[10];
        }
        if line == height + 1 {
            self.status |= 0x80;
        }
    }

    fn render(&mut self, line: usize, row: &mut [u32; 256]) {
        if self.reg[0] & 4 == 0 {
            return self.render_old(line, row);
        }
        let backdrop = self.colors[16 + (self.reg[7] & 15) as usize];
        if self.reg[1] & 0x40 == 0 {
            row.fill(backdrop);
            return;
        }
        let tall = self.height() != 192;
        // Décor : couleur (5 bits), et bit 7 si le motif passe devant les personnages.
        let mut pixels = [0u8; 256 + 8];
        let table = if tall { (self.reg[2] as usize & 0x0C) << 10 | 0x700 } else { (self.reg[2] as usize & 0x0E) << 10 };
        let scroll = if self.reg[0] & 0x40 != 0 && line < 16 { 0 } else { self.reg[8] as usize };
        let fine = scroll & 7;
        for col in 0..32 {
            let y = if self.reg[0] & 0x80 != 0 && col >= 24 { line } else { line + self.vscroll as usize };
            let y = y % if tall { 256 } else { 224 };
            let tx = (col + 32 - (scroll >> 3)) & 31;
            let at = (table + (y >> 3) * 64 + tx * 2) & 0x3FFF;
            let e = self.vram[at] as usize | (self.vram[at + 1] as usize) << 8;
            let ty = if e & 0x400 != 0 { 7 - (y & 7) } else { y & 7 };
            let planes = self.tile_row((e & 0x1FF) * 32 + ty * 4, e & 0x200 != 0);
            let high = (e >> 7 & 0x10) as u8;
            let front = e & 0x1000 != 0;
            for (i, c) in planes.into_iter().enumerate() {
                pixels[col * 8 + fine + i] = c | high | if front && c != 0 { 0x80 } else { 0 };
            }
        }
        self.sprites(line, &mut pixels, tall);
        for (out, p) in row.iter_mut().zip(pixels) {
            *out = self.colors[(p & 31) as usize];
        }
        if self.reg[0] & 0x20 != 0 {
            row[..8].fill(backdrop);
        }
    }

    fn render_old(&mut self, line: usize, row: &mut [u32; 256]) {
        let r = self.reg.map(|v| v as usize);
        row.fill(OLD_COLORS[r[7] & 15]);
        if r[1] & 0x40 == 0 {
            return;
        }
        let (names, y) = ((r[2] & 15) << 10, line & 7);
        let detailed = r[0] & 2 != 0;
        let third = if detailed { (line >> 6) << 8 } else { 0 };
        let patterns = if detailed { (r[4] & 4) << 11 } else { (r[4] & 7) << 11 };
        let text = r[1] & 0x10 != 0;
        let (cols, width, left) = if text { (40, 6, 8) } else { (32, 8, 0) };
        for col in 0..cols {
            let tile = self.vram[names + (line >> 3) * cols + col] as usize | third;
            let bits = self.vram[(patterns + tile * 8 + y) & 0x3FFF];
            let color = if text {
                r[7]
            } else if detailed {
                self.vram[((r[3] & 0x80) << 6) + tile * 8 + y] as usize
            } else {
                self.vram[(r[3] << 6 | tile >> 3) & 0x3FFF] as usize
            };
            for i in 0..width {
                let c = if bits << i & 0x80 != 0 { color >> 4 } else { color & 15 };
                if c != 0 {
                    row[left + col * width + i] = OLD_COLORS[c];
                }
            }
        }
        if text {
            return;
        }
        let table = (r[5] & 0x7F) << 7;
        let zoom = r[1] & 1;
        let size = if r[1] & 2 != 0 { 16 } else { 8 };
        let mut taken = [false; 256];
        let mut count = 0;
        for i in 0..32 {
            let [y, x, tile, attr] = [0, 1, 2, 3].map(|k| self.vram[table + i * 4 + k]);
            if y == 0xD0 {
                break;
            }
            let top = if y >= 224 { y as isize - 255 } else { y as isize + 1 };
            let dy = line as isize - top;
            if dy < 0 || dy >= (size << zoom) as isize {
                continue;
            }
            if count == 4 {
                self.status |= 0x40;
                break;
            }
            count += 1;
            let dy = dy as usize >> zoom;
            let at = ((r[6] & 7) << 11) + if size == 16 { tile as usize & 0xFC } else { tile as usize } * 8 + dy;
            let bits = (self.vram[at & 0x3FFF] as u16) << 8 | if size == 16 { self.vram[(at + 16) & 0x3FFF] as u16 } else { 0 };
            for dx in 0..size << zoom {
                let px = x as isize + dx as isize - if attr & 0x80 != 0 { 32 } else { 0 };
                if bits << (dx >> zoom) & 0x8000 == 0 || !(0..256).contains(&px) {
                    continue;
                }
                if std::mem::replace(&mut taken[px as usize], true) {
                    self.status |= 0x20;
                } else if attr & 15 != 0 {
                    row[px as usize] = OLD_COLORS[(attr & 15) as usize];
                }
            }
        }
    }

    #[inline]
    fn tile_row(&self, at: usize, flip: bool) -> [u8; 8] {
        let mut out = [0u8; 8];
        for (plane, &b) in self.vram[at & 0x3FFC..][..4].iter().enumerate() {
            let b = if flip { b.reverse_bits() } else { b };
            for (i, o) in out.iter_mut().enumerate() {
                *o |= (b >> (7 - i) & 1) << plane;
            }
        }
        out
    }

    fn sprites(&mut self, line: usize, pixels: &mut [u8; 264], tall: bool) {
        let table = (self.reg[5] as usize & 0x7E) << 7;
        let zoom = (self.reg[1] & 1) as usize;
        let double = self.reg[1] & 2 != 0;
        let height = if double { 16 } else { 8 } << zoom;
        let mut taken = [false; 256];
        let mut count = 0;
        for i in 0..64 {
            let y = self.vram[table + i] as usize;
            if y == 0xD0 && !tall {
                break;
            }
            // Au-delà de 240, le personnage dépasse par le haut de l'écran.
            let top = if y >= 240 { y as isize - 255 } else { y as isize + 1 };
            let dy = line as isize - top;
            if dy < 0 || dy >= height as isize {
                continue;
            }
            if count == 8 {
                self.status |= 0x40;
                break;
            }
            count += 1;
            let x = self.vram[table + 128 + i * 2] as isize - if self.reg[0] & 8 != 0 { 8 } else { 0 };
            let mut tile = self.vram[table + 129 + i * 2] as usize | (self.reg[6] as usize & 4) << 6;
            if double {
                tile &= !1;
            }
            let row = self.tile_row(tile * 32 + (dy as usize >> zoom) * 4, false);
            for dx in 0..8 << zoom {
                let c = row[dx >> zoom];
                let px = x + dx as isize;
                if c == 0 || !(0..256).contains(&px) {
                    continue;
                }
                let px = px as usize;
                if std::mem::replace(&mut taken[px], true) {
                    self.status |= 0x20;
                } else if pixels[px] & 0x80 == 0 {
                    pixels[px] = 0x10 | c;
                }
            }
        }
    }
}

impl Sync for Vdp {
    fn sync(&mut self, s: &mut Stream) {
        sync_fields!(s, self; vram, cram, reg, addr, code, low, second, buffer, status, line_irq, counter, vscroll, line);
        if s.is_loading() {
            for i in 0..32 {
                self.update_color(i);
            }
        }
    }
}

/// Trois carrés et un bruit.
struct Psg {
    tone: [u16; 4],
    volume: [u8; 4],
    timer: [u16; 4],
    high: [bool; 4],
    latch: u8,
    lfsr: u16,
    stereo: u8,
    levels: [f32; 16],
    mixer: Mixer,
}

impl Psg {
    fn new() -> Self {
        let mut levels = [0.0; 16];
        for (i, l) in levels.iter_mut().enumerate().take(15) {
            *l = 0.16 * 10f32.powf(-0.1 * i as f32);
        }
        Self {
            tone: [0; 4],
            volume: [15; 4],
            timer: [0; 4],
            high: [false; 4],
            latch: 0,
            lfsr: 0x8000,
            stereo: 0xFF,
            levels,
            mixer: Mixer::new(CLOCK / 16),
        }
    }

    fn write(&mut self, v: u8) {
        if v & 0x80 != 0 {
            self.latch = v >> 4 & 7;
        }
        let ch = (self.latch >> 1) as usize;
        if self.latch & 1 != 0 {
            self.volume[ch] = v & 15;
        } else if ch == 3 {
            self.tone[3] = v as u16 & 7;
            self.lfsr = 0x8000;
        } else if v & 0x80 != 0 {
            self.tone[ch] = self.tone[ch] & 0x3F0 | v as u16 & 15;
        } else {
            self.tone[ch] = self.tone[ch] & 15 | (v as u16 & 0x3F) << 4;
        }
    }

    /// Un pas toutes les 16 périodes d'horloge.
    fn tick(&mut self, out: &mut Vec<i16>) {
        for i in 0..4 {
            if self.timer[i] > 1 {
                self.timer[i] -= 1;
                continue;
            }
            self.timer[i] = match (i, self.tone[3] & 3) {
                (3, 3) => self.tone[2].max(1),
                (3, n) => 0x10 << n,
                _ => self.tone[i],
            };
            self.high[i] = !self.high[i];
            if i == 3 && self.high[3] {
                let bit = if self.tone[3] & 4 != 0 { (self.lfsr ^ self.lfsr >> 3) & 1 } else { self.lfsr & 1 };
                self.lfsr = self.lfsr >> 1 | bit << 15;
            }
        }
        let (mut left, mut right) = (0.0, 0.0);
        for i in 0..4 {
            // Une période presque nulle donne un niveau fixe, que les jeux modulent pour jouer des voix.
            let on = if i == 3 { self.lfsr & 1 != 0 } else { self.high[i] || self.tone[i] < 2 };
            if on {
                let v = self.levels[self.volume[i] as usize];
                left += if self.stereo & 0x10 << i != 0 { v } else { 0.0 };
                right += if self.stereo & 1 << i != 0 { v } else { 0.0 };
            }
        }
        self.mixer.push(left, right, out);
    }
}

impl Sync for Psg {
    fn sync(&mut self, s: &mut Stream) {
        for i in 0..4 {
            self.tone[i].sync(s);
            self.timer[i].sync(s);
            self.high[i].sync(s);
        }
        sync_fields!(s, self; volume, latch, lfsr, stereo, mixer);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mapper {
    Sega,
    Codemasters,
    Korean,
}

struct Hardware {
    rom: Vec<u8>,
    ram: Vec<u8>,
    save: Vec<u8>,
    mapper: Mapper,
    bank: [u8; 3],
    control: u8,
    vdp: Vdp,
    psg: Psg,
    io: u8,
    keys: u8,
    start: bool,
    gg: bool,
    cycle: i32,
}

impl Hardware {
    #[inline]
    fn rom_at(&self, slot: usize, a: u16) -> u8 {
        let i = self.bank[slot] as usize * 0x4000 + (a & 0x3FFF) as usize;
        self.rom[i % self.rom.len()]
    }

    fn save_at(&self, a: u16) -> usize {
        ((self.control as usize & 4) << 12) | (a & 0x3FFF) as usize
    }
}

impl Bus for Hardware {
    #[inline]
    fn read(&mut self, a: u16) -> u8 {
        match a >> 14 {
            // Le premier kilo-octet ne change jamais : il contient les interruptions.
            0 if a < 0x400 && self.mapper != Mapper::Codemasters => self.rom[a as usize % self.rom.len()],
            0 => self.rom_at(0, a),
            1 => self.rom_at(1, a),
            2 if self.control & 8 != 0 => self.save[self.save_at(a)],
            2 => self.rom_at(2, a),
            _ => self.ram[(a & 0x1FFF) as usize],
        }
    }

    fn write(&mut self, a: u16, v: u8) {
        if a >= 0xC000 {
            self.ram[(a & 0x1FFF) as usize] = v;
        }
        match self.mapper {
            Mapper::Codemasters if matches!(a, 0 | 0x4000 | 0x8000) => self.bank[(a >> 14) as usize] = v,
            Mapper::Korean if a == 0xA000 => self.bank[2] = v,
            Mapper::Codemasters => {}
            _ => match a {
                0x8000..=0xBFFF if self.control & 8 != 0 => {
                    let i = self.save_at(a);
                    self.save[i] = v;
                }
                0xFFFC => self.control = v,
                0xFFFD..=0xFFFF => self.bank[(a - 0xFFFD) as usize] = v,
                _ => {}
            },
        }
    }

    fn input(&mut self, port: u16) -> u8 {
        if self.gg && port & 0xFF < 7 {
            return match port & 0xFF {
                // Bouton START à l'état bas ; console vendue hors du Japon.
                0 => 0x40 | if self.start { 0 } else { 0x80 },
                5 => 0,
                _ => 0xFF,
            };
        }
        match port & 0xC1 {
            0x40 => self.vdp.v_counter(),
            0x41 => {
                let h = (self.cycle.clamp(0, LINE - 1) * 171 / LINE) as u8;
                if h < 0x94 { h } else { h + 0x55 }
            }
            0x80 => self.vdp.read_data(),
            0x81 => self.vdp.read_status(),
            0xC0 => !self.keys,
            // Les jeux y relisent les niveaux envoyés pour reconnaître une console occidentale.
            0xC1 => {
                let level = |out: u8, value: u8| self.io & out != 0 || self.io & value != 0;
                0x3F | (level(2, 0x20) as u8) << 6 | (level(8, 0x80) as u8) << 7
            }
            _ => 0xFF,
        }
    }

    fn output(&mut self, port: u16, v: u8) {
        if self.gg && port & 0xFF < 7 {
            if port & 0xFF == 6 {
                self.psg.stereo = v;
            }
            return;
        }
        match port & 0xC1 {
            0x01 => self.io = v,
            0x40 | 0x41 => self.psg.write(v),
            0x80 => self.vdp.write_data(v),
            0x81 => self.vdp.write_control(v),
            _ => {}
        }
    }
}

pub struct Sms {
    cpu: Z80,
    hw: Hardware,
    frame: Vec<u32>,
    sound: u32,
}

impl Sms {
    pub fn new(rom: &[u8], gg: bool) -> Self {
        // Certaines copies commencent par 512 octets ajoutés par le copieur.
        let rom = if rom.len() % 0x4000 == 512 { &rom[512..] } else { rom };
        let mut rom = rom.to_vec();
        if rom.is_empty() {
            rom.push(0);
        }
        let word = |a: usize| rom.get(a..a + 2).map_or(0, |b| b[0] as u32 | (b[1] as u32) << 8);
        let mapper = if word(0x7FE6) != 0 && word(0x7FE6) + word(0x7FE8) == 0x10000 {
            Mapper::Codemasters
        } else if rom.len() > 0xC000 && ![0x1FF0, 0x3FF0, 0x7FF0].iter().any(|&a| rom.get(a..a + 8) == Some(b"TMR SEGA")) {
            Mapper::Korean
        } else {
            Mapper::Sega
        };
        let mut s = Self {
            cpu: Z80::default(),
            hw: Hardware {
                rom,
                ram: vec![0; 0x2000],
                save: vec![0; 0x8000],
                mapper,
                bank: [0; 3],
                control: 0,
                vdp: Vdp::new(gg),
                psg: Psg::new(),
                io: 0xFF,
                keys: 0,
                start: false,
                gg,
                cycle: 0,
            },
            frame: vec![0; 256 * 240],
            sound: 0,
        };
        s.reset();
        s
    }
}

impl Machine for Sms {
    fn run_frame(&mut self, buttons: u16, audio: &mut Vec<i16>) {
        let keys = [pad::UP, pad::DOWN, pad::LEFT, pad::RIGHT, pad::B, pad::A];
        self.hw.keys = keys.iter().enumerate().fold(0, |b, (i, k)| b | ((buttons & k != 0) as u8) << i);
        let start = buttons & pad::START != 0;
        let pause = start && !self.hw.start && !self.hw.gg;
        self.hw.start = start;
        if pause {
            // PAUSE est relié directement au processeur.
            self.hw.cycle += self.cpu.nmi(&mut self.hw) as i32;
        }
        for line in 0..262 {
            self.hw.vdp.begin_line(line, &mut self.frame);
            while self.hw.cycle < LINE {
                let irq = self.hw.vdp.irq();
                let t = self.cpu.step(&mut self.hw, irq);
                self.hw.cycle += t as i32;
                self.sound += t;
                while self.sound >= 16 {
                    self.sound -= 16;
                    self.hw.psg.tick(audio);
                }
            }
            self.hw.cycle -= LINE;
        }
    }

    fn frame(&self) -> &[u32] {
        &self.frame
    }

    fn size(&self) -> (u32, u32) {
        if self.hw.gg { (160, 144) } else { (256, self.hw.vdp.height() as u32) }
    }

    fn aspect(&self) -> f32 {
        if self.hw.gg { 4.0 / 3.0 } else { 256.0 * 8.0 / 7.0 / 192.0 }
    }

    fn fps(&self) -> f64 {
        CLOCK as f64 / (LINE as f64 * 262.0)
    }

    fn reset(&mut self) {
        self.cpu = Z80::default();
        self.cpu.sp = 0xDFF0;
        let hw = &mut self.hw;
        hw.vdp = Vdp::new(hw.gg);
        hw.psg = Psg::new();
        hw.ram.fill(0);
        hw.bank = if hw.mapper == Mapper::Codemasters { [0, 1, 0] } else { [0, 1, 2] };
        hw.control = 0;
        hw.io = 0xFF;
        hw.cycle = 0;
    }

    fn save_ram(&mut self) -> &mut [u8] {
        &mut self.hw.save
    }

    fn work_ram(&mut self) -> &mut [u8] {
        &mut self.hw.ram
    }

    fn sync(&mut self, s: &mut Stream) {
        sync_fields!(s, self; cpu, sound);
        let mut cycle = self.hw.cycle as u32;
        cycle.sync(s);
        self.hw.cycle = cycle as i32;
        sync_fields!(s, self.hw; ram, save, bank, control, vdp, psg, io, start);
    }
}

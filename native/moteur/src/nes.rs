//! NES : processeur 6502 cycle par cycle, image point par point, son complet et cartouches les plus courantes.

use crate::nes_apu::Apu;
use crate::nes_cart::Cart;
use crate::nes_ppu::Ppu;
use crate::state::Stream;
use crate::{pad, sync_fields, Machine};

pub const CLOCK: u32 = 1_789_773;

const C: u8 = 1;
const Z: u8 = 2;
const I: u8 = 4;
const D: u8 = 8;
const B: u8 = 16;
const U: u8 = 32;
const V: u8 = 64;
const N: u8 = 128;

pub struct Nes {
    a: u8,
    x: u8,
    y: u8,
    s: u8,
    p: u8,
    pc: u16,
    ram: Vec<u8>,
    cart: Cart,
    ppu: Ppu,
    apu: Apu,
    bus: u8,
    nmi_line: bool,
    nmi_latch: bool,
    // Interruptions vues à la fin de l'avant-dernier cycle de l'instruction.
    take_nmi: bool,
    take_irq: bool,
    odd: bool,
    pad: u8,
    shift: u8,
    strobe: bool,
    sound: Vec<i16>,
}

impl Nes {
    pub fn new(rom: &[u8]) -> Option<Self> {
        let mut nes = Self {
            a: 0,
            x: 0,
            y: 0,
            s: 0,
            p: 0,
            pc: 0,
            ram: vec![0; 0x800],
            cart: Cart::new(rom)?,
            ppu: Ppu::new(),
            apu: Apu::new(),
            bus: 0,
            nmi_line: false,
            nmi_latch: false,
            take_nmi: false,
            take_irq: false,
            odd: false,
            pad: 0,
            shift: 0,
            strobe: false,
            sound: Vec::new(),
        };
        nes.reset();
        Some(nes)
    }

    /// Un cycle du processeur : trois points d'image, un pas de son.
    #[inline]
    fn tick(&mut self) {
        self.take_nmi = self.nmi_latch;
        self.take_irq = self.p & I == 0 && (self.apu.irq() || self.cart.irq);
        for _ in 0..3 {
            self.ppu.dot(&mut self.cart);
        }
        let line = self.ppu.nmi();
        self.nmi_latch |= line && !self.nmi_line;
        self.nmi_line = line;
        self.cart.cpu_cycle();
        self.apu.cycle(&mut self.sound);
        self.odd = !self.odd;
    }

    fn dmc_fetch(&mut self) {
        if let Some(a) = self.apu.dmc_request() {
            for _ in 0..3 {
                self.tick();
            }
            let v = self.cart.read(a).unwrap_or(0);
            self.apu.dmc_fill(v);
        }
    }

    fn read(&mut self, a: u16) -> u8 {
        self.dmc_fetch();
        self.tick();
        self.bus = match a {
            0..=0x1FFF => self.ram[(a & 0x7FF) as usize],
            0x2000..=0x3FFF => self.ppu.read(a & 7, &mut self.cart),
            0x4015 => self.apu.status(),
            0x4016 => {
                if self.strobe {
                    self.shift = self.pad;
                }
                let v = self.shift & 1;
                self.shift = self.shift >> 1 | 0x80;
                0x40 | v
            }
            0x4017 => 0x40,
            0x4000..=0x401F => self.bus,
            _ => self.cart.read(a).unwrap_or(self.bus),
        };
        self.bus
    }

    fn write(&mut self, a: u16, v: u8) {
        self.tick();
        self.bus = v;
        match a {
            0..=0x1FFF => self.ram[(a & 0x7FF) as usize] = v,
            0x2000..=0x3FFF => self.ppu.write(a & 7, v, &mut self.cart),
            0x4014 => {
                self.tick();
                if self.odd {
                    self.tick();
                }
                for i in 0..256u16 {
                    let v = self.read((v as u16) << 8 | i);
                    self.write(0x2004, v);
                }
            }
            0x4016 => {
                self.strobe = v & 1 != 0;
                if self.strobe {
                    self.shift = self.pad;
                }
            }
            0x4000..=0x4017 => self.apu.write(a, v),
            0x4018..=0x401F => {}
            _ => self.cart.write(a, v),
        }
    }

    fn fetch(&mut self) -> u8 {
        let v = self.read(self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }

    fn fetch16(&mut self) -> u16 {
        let lo = self.fetch() as u16;
        lo | (self.fetch() as u16) << 8
    }

    fn push(&mut self, v: u8) {
        self.write(0x100 | self.s as u16, v);
        self.s = self.s.wrapping_sub(1);
    }

    fn pull(&mut self) -> u8 {
        self.s = self.s.wrapping_add(1);
        self.read(0x100 | self.s as u16)
    }

    fn nz(&mut self, v: u8) {
        self.p = self.p & !(N | Z) | v & N | if v == 0 { Z } else { 0 };
    }

    fn flag(&mut self, f: u8, on: bool) {
        self.p = if on { self.p | f } else { self.p & !f };
    }

    fn interrupt(&mut self, brk: bool) {
        if !brk {
            self.read(self.pc);
            self.read(self.pc);
        }
        self.push((self.pc >> 8) as u8);
        self.push(self.pc as u8);
        self.push(self.p | U | if brk { B } else { 0 });
        // Une NMI arrivée entre-temps prend la place de l'interruption en cours.
        let vector = if self.nmi_latch {
            self.nmi_latch = false;
            0xFFFA
        } else {
            0xFFFE
        };
        self.p |= I;
        let lo = self.read(vector) as u16;
        self.pc = lo | (self.read(vector + 1) as u16) << 8;
        self.take_nmi = false;
        self.take_irq = false;
    }

    fn indexed(&mut self, base: u16, i: u8, always: bool) -> u16 {
        let a = base.wrapping_add(i as u16);
        if always || (a ^ base) & 0xFF00 != 0 {
            self.read(base & 0xFF00 | a & 0xFF);
        }
        a
    }

    fn pointer(&mut self, zp: u8) -> u16 {
        let lo = self.read(zp as u16) as u16;
        lo | (self.read(zp.wrapping_add(1) as u16) as u16) << 8
    }

    /// Adresse de l'opérande ; `write` : l'instruction écrit et prend toujours le cycle de correction.
    fn address(&mut self, op: u8, write: bool) -> u16 {
        let zero_page_index = |op: u8| matches!(op, 0x96 | 0x97 | 0xB6 | 0xB7);
        let absolute_y = |op: u8| matches!(op, 0x9E | 0x9F | 0xBE | 0xBF);
        match op & 0x1F {
            0x01 | 0x03 => {
                let z = self.fetch();
                self.read(z as u16);
                self.pointer(z.wrapping_add(self.x))
            }
            0x04..=0x07 => self.fetch() as u16,
            0x0C..=0x0F => self.fetch16(),
            0x11 | 0x13 => {
                let z = self.fetch();
                let base = self.pointer(z);
                self.indexed(base, self.y, write)
            }
            0x14..=0x17 => {
                let z = self.fetch();
                self.read(z as u16);
                z.wrapping_add(if zero_page_index(op) { self.y } else { self.x }) as u16
            }
            0x19 | 0x1B => {
                let base = self.fetch16();
                self.indexed(base, self.y, write)
            }
            0x1C..=0x1F => {
                let base = self.fetch16();
                let i = if absolute_y(op) { self.y } else { self.x };
                self.indexed(base, i, write)
            }
            // Immédiat : l'opérande suit l'instruction.
            _ => {
                let a = self.pc;
                self.pc = self.pc.wrapping_add(1);
                a
            }
        }
    }

    fn adc(&mut self, v: u8) {
        let sum = self.a as u16 + v as u16 + (self.p & C) as u16;
        let r = sum as u8;
        self.flag(C, sum > 255);
        self.flag(V, (self.a ^ r) & (v ^ r) & 0x80 != 0);
        self.a = r;
        self.nz(r);
    }

    fn compare(&mut self, r: u8, v: u8) {
        self.flag(C, r >= v);
        self.nz(r.wrapping_sub(v));
    }

    /// ORA, AND, EOR, ADC, (STA), LDA, CMP, SBC
    fn alu(&mut self, op: u8, v: u8) {
        match op {
            0 => self.a |= v,
            1 => self.a &= v,
            2 => self.a ^= v,
            3 => return self.adc(v),
            5 => self.a = v,
            6 => return self.compare(self.a, v),
            _ => return self.adc(!v),
        }
        self.nz(self.a);
    }

    /// ASL, ROL, LSR, ROR, -, -, DEC, INC
    fn modify(&mut self, op: u8, v: u8) -> u8 {
        let c = self.p & C;
        let r = match op {
            0 | 1 => {
                self.flag(C, v & 0x80 != 0);
                v << 1 | if op == 1 { c } else { 0 }
            }
            2 | 3 => {
                self.flag(C, v & 1 != 0);
                v >> 1 | if op == 3 { c << 7 } else { 0 }
            }
            6 => v.wrapping_sub(1),
            _ => v.wrapping_add(1),
        };
        self.nz(r);
        r
    }

    fn branch(&mut self, take: bool) {
        let d = self.fetch() as i8;
        if take {
            self.read(self.pc);
            let to = self.pc.wrapping_add(d as u16);
            if (to ^ self.pc) & 0xFF00 != 0 {
                self.read(self.pc & 0xFF00 | to & 0xFF);
            }
            self.pc = to;
        }
    }

    pub fn step(&mut self) {
        if self.take_nmi || self.take_irq {
            return self.interrupt(false);
        }
        let op = self.fetch();
        let row = op >> 5;
        match op {
            0x00 => {
                self.fetch();
                self.interrupt(true);
            }
            0x20 => {
                let lo = self.fetch() as u16;
                self.read(0x100 | self.s as u16);
                self.push((self.pc >> 8) as u8);
                self.push(self.pc as u8);
                self.pc = lo | (self.read(self.pc) as u16) << 8;
            }
            0x40 => {
                self.read(self.pc);
                self.read(0x100 | self.s as u16);
                self.p = self.pull() & !B | U;
                let lo = self.pull() as u16;
                self.pc = lo | (self.pull() as u16) << 8;
                self.take_irq = self.p & I == 0 && (self.apu.irq() || self.cart.irq);
            }
            0x60 => {
                self.read(self.pc);
                self.read(0x100 | self.s as u16);
                let lo = self.pull() as u16;
                self.pc = lo | (self.pull() as u16) << 8;
                self.fetch();
            }
            0x4C => self.pc = self.fetch16(),
            0x6C => {
                let a = self.fetch16();
                let lo = self.read(a) as u16;
                // Le processeur ne passe pas à la page suivante pour lire l'octet haut.
                self.pc = lo | (self.read(a & 0xFF00 | a.wrapping_add(1) & 0xFF) as u16) << 8;
            }
            0x10 | 0x30 | 0x50 | 0x70 | 0x90 | 0xB0 | 0xD0 | 0xF0 => {
                let f = [N, V, C, Z][(op >> 6) as usize];
                self.branch((self.p & f != 0) == (op & 0x20 != 0));
            }
            0x08 | 0x48 => {
                self.read(self.pc);
                self.push(if op == 0x08 { self.p | B | U } else { self.a });
            }
            0x28 | 0x68 => {
                self.read(self.pc);
                self.read(0x100 | self.s as u16);
                let v = self.pull();
                if op == 0x28 {
                    self.p = v & !B | U;
                } else {
                    self.a = v;
                    self.nz(v);
                }
            }
            0x0A | 0x2A | 0x4A | 0x6A => {
                self.read(self.pc);
                self.a = self.modify(row, self.a);
            }
            // Instructions d'un seul octet
            0x18 | 0x38 | 0x58 | 0x78 | 0xB8 | 0xD8 | 0xF8 | 0x88 | 0xA8 | 0xC8 | 0xE8 | 0x98 | 0x8A | 0x9A | 0xAA | 0xBA | 0xCA | 0xEA
            | 0x1A | 0x3A | 0x5A | 0x7A | 0xDA | 0xFA => {
                self.read(self.pc);
                match op {
                    0x18 => self.p &= !C,
                    0x38 => self.p |= C,
                    0x58 => self.p &= !I,
                    0x78 => self.p |= I,
                    0xB8 => self.p &= !V,
                    0xD8 => self.p &= !D,
                    0xF8 => self.p |= D,
                    0x88 => self.y = self.y.wrapping_sub(1),
                    0xC8 => self.y = self.y.wrapping_add(1),
                    0xCA => self.x = self.x.wrapping_sub(1),
                    0xE8 => self.x = self.x.wrapping_add(1),
                    0xA8 => self.y = self.a,
                    0xAA => self.x = self.a,
                    0x98 => self.a = self.y,
                    0x8A => self.a = self.x,
                    0xBA => self.x = self.s,
                    0x9A => self.s = self.x,
                    _ => {}
                }
                match op {
                    0x88 | 0xC8 | 0xA8 => self.nz(self.y),
                    0xCA | 0xE8 | 0xAA | 0xBA => self.nz(self.x),
                    0x98 | 0x8A => self.nz(self.a),
                    _ => {}
                }
            }
            0x24 | 0x2C => {
                let a = self.address(op, false);
                let v = self.read(a);
                self.p = self.p & !(N | V | Z) | v & (N | V) | if self.a & v == 0 { Z } else { 0 };
            }
            0x84 | 0x8C | 0x94 => {
                let a = self.address(op, true);
                self.write(a, self.y);
            }
            0x86 | 0x8E | 0x96 => {
                let a = self.address(op, true);
                self.write(a, self.x);
            }
            0x87 | 0x8F | 0x97 | 0x83 => {
                let a = self.address(op, true);
                self.write(a, self.a & self.x);
            }
            0xA0 | 0xA4 | 0xAC | 0xB4 | 0xBC => {
                let a = self.address(op, false);
                self.y = self.read(a);
                self.nz(self.y);
            }
            0xA2 | 0xA6 | 0xAE | 0xB6 | 0xBE => {
                let a = self.address(op, false);
                self.x = self.read(a);
                self.nz(self.x);
            }
            0xA3 | 0xA7 | 0xAB | 0xAF | 0xB3 | 0xB7 | 0xBF => {
                let a = self.address(op, false);
                self.a = self.read(a);
                self.x = self.a;
                self.nz(self.a);
            }
            0xC0 | 0xC4 | 0xCC => {
                let a = self.address(op, false);
                let v = self.read(a);
                self.compare(self.y, v);
            }
            0xE0 | 0xE4 | 0xEC => {
                let a = self.address(op, false);
                let v = self.read(a);
                self.compare(self.x, v);
            }
            0x9C | 0x9E | 0x9F | 0x93 | 0x9B => {
                let a = self.address(op, true);
                let high = ((a >> 8) as u8).wrapping_add(1);
                let v = match op {
                    0x9C => self.y,
                    0x9E => self.x,
                    0x9B => {
                        self.s = self.a & self.x;
                        self.s
                    }
                    _ => self.a & self.x,
                };
                self.write(a, v & high);
            }
            0x0B | 0x2B | 0x4B | 0x6B | 0x8B | 0xCB => {
                let v = self.fetch();
                match op {
                    0x0B | 0x2B => {
                        self.alu(1, v);
                        self.flag(C, self.a & 0x80 != 0);
                    }
                    0x4B => {
                        self.a &= v;
                        self.a = self.modify(2, self.a);
                    }
                    0x6B => {
                        self.a = (self.a & v) >> 1 | (self.p & C) << 7;
                        self.nz(self.a);
                        self.flag(C, self.a & 0x40 != 0);
                        self.flag(V, (self.a >> 6 ^ self.a >> 5) & 1 != 0);
                    }
                    0x8B => {
                        self.a = (self.a | 0xEE) & self.x & v;
                        self.nz(self.a);
                    }
                    _ => {
                        let t = self.a & self.x;
                        self.compare(t, v);
                        self.x = t.wrapping_sub(v);
                    }
                }
            }
            0xBB => {
                let a = self.address(op, false);
                self.s &= self.read(a);
                (self.a, self.x) = (self.s, self.s);
                self.nz(self.s);
            }
            0xEB => {
                let v = self.fetch();
                self.adc(!v);
            }
            // Lectures sans effet
            0x80 | 0x82 | 0x89 | 0xC2 | 0xE2 | 0x04 | 0x44 | 0x64 | 0x0C | 0x14 | 0x34 | 0x54 | 0x74 | 0xD4 | 0xF4 | 0x1C | 0x3C | 0x5C
            | 0x7C | 0xDC | 0xFC => {
                let a = self.address(op, false);
                self.read(a);
            }
            _ if op & 0x1F == 0x12 || op & 0x9F == 0x02 => self.pc = self.pc.wrapping_sub(1), // blocage du processeur
            _ if op & 3 == 1 => {
                let a = self.address(op, row == 4);
                if row == 4 {
                    self.write(a, self.a);
                } else {
                    let v = self.read(a);
                    self.alu(row, v);
                }
            }
            // Lire, modifier, écrire ; les codes non officiels enchaînent avec l'opération de la même ligne.
            _ => {
                let a = self.address(op, true);
                let v = self.read(a);
                self.write(a, v);
                let r = self.modify(row, v);
                self.write(a, r);
                if op & 3 == 3 {
                    self.alu(row, r);
                }
            }
        }
    }

    pub fn peek(&mut self, a: u16) -> u8 {
        if a < 0x2000 {
            self.ram[(a & 0x7FF) as usize]
        } else {
            self.cart.read(a).unwrap_or(0)
        }
    }

    pub fn set_pc(&mut self, pc: u16) {
        self.pc = pc;
    }

    pub fn registers(&self) -> (u16, [u8; 5]) {
        (self.pc, [self.a, self.x, self.y, self.p, self.s])
    }
}

impl Machine for Nes {
    fn run_frame(&mut self, buttons: u16, audio: &mut Vec<i16>) {
        let keys = [pad::A, pad::B, pad::SELECT, pad::START, pad::UP, pad::DOWN, pad::LEFT, pad::RIGHT];
        self.pad = keys.iter().enumerate().fold(0, |b, (i, k)| b | ((buttons & k != 0) as u8) << i);
        // Gauche et droite ensemble, impossibles sur la vraie croix, font planter certains jeux.
        if self.pad & 0xC0 == 0xC0 {
            self.pad &= 0x3F;
        }
        if self.pad & 0x30 == 0x30 {
            self.pad &= 0xCF;
        }
        self.ppu.frame_done = false;
        while !self.ppu.frame_done {
            self.step();
        }
        audio.append(&mut self.sound);
    }

    fn frame(&self) -> &[u32] {
        &self.ppu.frame
    }

    fn size(&self) -> (u32, u32) {
        (256, 240)
    }

    fn aspect(&self) -> f32 {
        4.0 / 3.0
    }

    fn fps(&self) -> f64 {
        60.0988
    }

    fn reset(&mut self) {
        self.apu = Apu::new();
        self.ppu.reset();
        self.cart.reset();
        (self.a, self.x, self.y, self.s, self.p) = (0, 0, 0, 0xFD, I | U);
        self.nmi_latch = false;
        self.nmi_line = false;
        self.take_nmi = false;
        self.take_irq = false;
        self.pc = self.cart.read(0xFFFC).unwrap_or(0) as u16 | (self.cart.read(0xFFFD).unwrap_or(0) as u16) << 8;
    }

    fn save_ram(&mut self) -> &mut [u8] {
        if self.cart.battery {
            &mut self.cart.ram
        } else {
            &mut []
        }
    }

    fn work_ram(&mut self) -> &mut [u8] {
        &mut self.ram
    }

    fn sync(&mut self, s: &mut Stream) {
        sync_fields!(s, self; a, x, y, s, p, pc, ram, cart, ppu, apu, bus, nmi_line, nmi_latch, take_nmi, take_irq, odd, shift, strobe);
    }
}

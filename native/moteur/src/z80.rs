//! Processeur Z80, instructions non documentées comprises.

use crate::state::{Stream, Sync};
use crate::sync_fields;

pub trait Bus {
    fn read(&mut self, a: u16) -> u8;
    fn write(&mut self, a: u16, v: u8);
    fn input(&mut self, port: u16) -> u8;
    fn output(&mut self, port: u16, v: u8);
}

const C: u8 = 1;
const N: u8 = 2;
const P: u8 = 4;
const H: u8 = 0x10;
const Z: u8 = 0x40;
const S: u8 = 0x80;
const XY: u8 = 0x28;

// Rangs dans `r` : l'ordre du codage des instructions, F occupant la place libre de (HL).
const RB: usize = 0;
const RC: usize = 1;
const RD: usize = 2;
const RE: usize = 3;
const RH: usize = 4;
const RL: usize = 5;
const F: usize = 6;
const A: usize = 7;

#[rustfmt::skip]
const CYCLES: [u8; 256] = [
    4,10,7,6,4,4,7,4,4,11,7,6,4,4,7,4,       8,10,7,6,4,4,7,4,12,11,7,6,4,4,7,4,
    7,10,16,6,4,4,7,4,7,11,16,6,4,4,7,4,     7,10,13,6,11,11,10,4,7,11,13,6,4,4,7,4,
    4,4,4,4,4,4,7,4,4,4,4,4,4,4,7,4,         4,4,4,4,4,4,7,4,4,4,4,4,4,4,7,4,
    4,4,4,4,4,4,7,4,4,4,4,4,4,4,7,4,         7,7,7,7,7,7,4,7,4,4,4,4,4,4,7,4,
    4,4,4,4,4,4,7,4,4,4,4,4,4,4,7,4,         4,4,4,4,4,4,7,4,4,4,4,4,4,4,7,4,
    4,4,4,4,4,4,7,4,4,4,4,4,4,4,7,4,         4,4,4,4,4,4,7,4,4,4,4,4,4,4,7,4,
    5,10,10,10,10,11,7,11,5,10,10,0,10,17,7,11, 5,10,10,11,10,11,7,11,5,4,10,11,10,0,7,11,
    5,10,10,19,10,11,7,11,5,4,10,4,10,0,7,11,   5,10,10,4,10,11,7,11,5,6,10,4,10,0,7,11,
];

#[derive(Default)]
pub struct Z80 {
    pub r: [u8; 8],
    alt: [u8; 8],
    index: [u16; 2],
    pub sp: u16,
    pub pc: u16,
    wz: u16,
    i: u8,
    refresh: u8,
    iff1: bool,
    iff2: bool,
    im: u8,
    halted: bool,
    delay: bool,
}

impl Sync for Z80 {
    fn sync(&mut self, s: &mut Stream) {
        self.index[0].sync(s);
        self.index[1].sync(s);
        sync_fields!(s, self; r, alt, sp, pc, wz, i, refresh, iff1, iff2, im, halted, delay);
    }
}

fn szxy(v: u8) -> u8 {
    v & (S | XY) | if v == 0 { Z } else { 0 }
}

fn parity(v: u8) -> u8 {
    if v.count_ones() & 1 == 0 { P } else { 0 }
}

impl Z80 {
    fn pair(&self, i: usize) -> u16 {
        (self.r[i] as u16) << 8 | self.r[i + 1] as u16
    }

    fn set_pair(&mut self, i: usize, v: u16) {
        self.r[i] = (v >> 8) as u8;
        self.r[i + 1] = v as u8;
    }

    /// HL, ou IX / IY après un préfixe.
    fn hl(&self, ix: usize) -> u16 {
        if ix == 0 { self.pair(RH) } else { self.index[ix - 1] }
    }

    fn set_hl(&mut self, ix: usize, v: u16) {
        if ix == 0 {
            self.set_pair(RH, v);
        } else {
            self.index[ix - 1] = v;
        }
    }

    fn rp(&self, p: usize, ix: usize) -> u16 {
        match p {
            2 => self.hl(ix),
            3 => self.sp,
            _ => self.pair(p * 2),
        }
    }

    fn set_rp(&mut self, p: usize, ix: usize, v: u16) {
        match p {
            2 => self.set_hl(ix, v),
            3 => self.sp = v,
            _ => self.set_pair(p * 2, v),
        }
    }

    fn reg(&self, i: usize, ix: usize) -> u8 {
        match i {
            RH if ix > 0 => (self.index[ix - 1] >> 8) as u8,
            RL if ix > 0 => self.index[ix - 1] as u8,
            _ => self.r[i],
        }
    }

    fn set_reg(&mut self, i: usize, ix: usize, v: u8) {
        match i {
            RH if ix > 0 => self.index[ix - 1] = self.index[ix - 1] & 0xFF | (v as u16) << 8,
            RL if ix > 0 => self.index[ix - 1] = self.index[ix - 1] & 0xFF00 | v as u16,
            _ => self.r[i] = v,
        }
    }

    fn fetch<T: Bus>(&mut self, b: &mut T) -> u8 {
        let v = b.read(self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }

    fn opcode<T: Bus>(&mut self, b: &mut T) -> u8 {
        self.refresh = self.refresh & 0x80 | self.refresh.wrapping_add(1) & 0x7F;
        self.fetch(b)
    }

    fn fetch16<T: Bus>(&mut self, b: &mut T) -> u16 {
        let lo = self.fetch(b) as u16;
        lo | (self.fetch(b) as u16) << 8
    }

    fn read16<T: Bus>(&mut self, b: &mut T, a: u16) -> u16 {
        self.wz = a.wrapping_add(1);
        b.read(a) as u16 | (b.read(self.wz) as u16) << 8
    }

    fn write16<T: Bus>(&mut self, b: &mut T, a: u16, v: u16) {
        self.wz = a.wrapping_add(1);
        b.write(a, v as u8);
        b.write(self.wz, (v >> 8) as u8);
    }

    fn push<T: Bus>(&mut self, b: &mut T, v: u16) {
        self.sp = self.sp.wrapping_sub(1);
        b.write(self.sp, (v >> 8) as u8);
        self.sp = self.sp.wrapping_sub(1);
        b.write(self.sp, v as u8);
    }

    fn pop<T: Bus>(&mut self, b: &mut T) -> u16 {
        let lo = b.read(self.sp) as u16;
        let hi = b.read(self.sp.wrapping_add(1)) as u16;
        self.sp = self.sp.wrapping_add(2);
        hi << 8 | lo
    }

    /// Adresse de l'opérande mémoire : (HL) ou (IX+d).
    fn memory<T: Bus>(&mut self, b: &mut T, ix: usize, t: &mut u32, extra: u32) -> u16 {
        if ix == 0 {
            return self.pair(RH);
        }
        let d = self.fetch(b) as i8;
        *t += extra;
        self.wz = self.index[ix - 1].wrapping_add(d as u16);
        self.wz
    }

    fn cond(&self, y: u8) -> bool {
        let flag = [Z, C, P, S][(y >> 1) as usize];
        (self.r[F] & flag != 0) == (y & 1 != 0)
    }

    fn alu(&mut self, op: u8, v: u8) {
        let a = self.r[A];
        let c = if op == 1 || op == 3 { self.r[F] & C } else { 0 };
        match op {
            0 | 1 => {
                let w = a as u16 + v as u16 + c as u16;
                let r = w as u8;
                self.r[F] = szxy(r) | (a ^ v ^ r) & H | ((a ^ r) & (v ^ r) & 0x80) >> 5 | (w >> 8) as u8;
                self.r[A] = r;
            }
            2 | 3 | 7 => {
                let w = (a as u16).wrapping_sub(v as u16).wrapping_sub(c as u16);
                let r = w as u8;
                let f = szxy(r) | (a ^ v ^ r) & H | ((a ^ v) & (a ^ r) & 0x80) >> 5 | (w >> 8) as u8 & C | N;
                if op == 7 {
                    self.r[F] = f & !XY | v & XY;
                } else {
                    self.r[F] = f;
                    self.r[A] = r;
                }
            }
            _ => {
                let r = match op {
                    4 => a & v,
                    5 => a ^ v,
                    _ => a | v,
                };
                self.r[F] = szxy(r) | parity(r) | if op == 4 { H } else { 0 };
                self.r[A] = r;
            }
        }
    }

    fn inc(&mut self, v: u8) -> u8 {
        let r = v.wrapping_add(1);
        self.r[F] = self.r[F] & C | szxy(r) | if r & 15 == 0 { H } else { 0 } | if r == 0x80 { P } else { 0 };
        r
    }

    fn dec(&mut self, v: u8) -> u8 {
        let r = v.wrapping_sub(1);
        self.r[F] = self.r[F] & C | szxy(r) | N | if r & 15 == 15 { H } else { 0 } | if r == 0x7F { P } else { 0 };
        r
    }

    /// RLC, RRC, RL, RR, SLA, SRA, SLL, SRL
    fn rotate(&mut self, op: u8, v: u8) -> u8 {
        let old = self.r[F] & C;
        let out = if op & 1 == 0 { v >> 7 } else { v & 1 };
        let r = match op {
            0 => v << 1 | out,
            1 => v >> 1 | out << 7,
            2 => v << 1 | old,
            3 => v >> 1 | old << 7,
            4 => v << 1,
            5 => v >> 1 | v & 0x80,
            6 => v << 1 | 1,
            _ => v >> 1,
        };
        self.r[F] = szxy(r) | parity(r) | out;
        r
    }

    fn bit(&mut self, n: u8, v: u8, xy: u8) {
        let r = v & 1 << n;
        self.r[F] = self.r[F] & C | H | r & S | xy & XY | if r == 0 { Z | P } else { 0 };
    }

    fn daa(&mut self) {
        let (a, f) = (self.r[A], self.r[F]);
        let mut d = 0;
        let mut c = f & C;
        if f & H != 0 || a & 15 > 9 {
            d = 6;
        }
        if c != 0 || a > 0x99 {
            d |= 0x60;
            c = C;
        }
        let r = if f & N != 0 { a.wrapping_sub(d) } else { a.wrapping_add(d) };
        self.r[F] = szxy(r) | parity(r) | (a ^ r) & H | f & N | c;
        self.r[A] = r;
    }

    fn jump_relative<T: Bus>(&mut self, b: &mut T, take: bool) -> u32 {
        let d = self.fetch(b) as i8;
        if !take {
            return 0;
        }
        self.pc = self.pc.wrapping_add(d as u16);
        self.wz = self.pc;
        5
    }

    pub fn nmi<T: Bus>(&mut self, b: &mut T) -> u32 {
        self.halted = false;
        self.iff1 = false;
        self.push(b, self.pc);
        self.pc = 0x66;
        11
    }

    /// Une instruction, ou l'entrée en interruption ; renvoie le nombre de cycles.
    pub fn step<T: Bus>(&mut self, b: &mut T, irq: bool) -> u32 {
        if irq && self.iff1 && !self.delay {
            self.halted = false;
            self.iff1 = false;
            self.iff2 = false;
            self.push(b, self.pc);
            if self.im == 2 {
                self.pc = self.read16(b, (self.i as u16) << 8 | 0xFF);
                return 19;
            }
            self.pc = 0x38;
            return 13;
        }
        self.delay = false;
        if self.halted {
            return 4;
        }
        let mut ix = 0;
        let mut t = 0;
        loop {
            let op = self.opcode(b);
            match op {
                0xDD => ix = 1,
                0xFD => ix = 2,
                0xED => return t + self.extended(b),
                0xCB => return t + self.bits(b, ix),
                _ => return t + self.main(b, op, ix),
            }
            t += 4;
        }
    }

    fn main<T: Bus>(&mut self, b: &mut T, op: u8, ix: usize) -> u32 {
        let mut t = CYCLES[op as usize] as u32;
        let (y, z) = (op >> 3 & 7, (op & 7) as usize);
        let p = (y >> 1) as usize;
        match op >> 6 {
            0 => match z {
                0 => match y {
                    0 => {}
                    1 => {
                        std::mem::swap(&mut self.r[F], &mut self.alt[F]);
                        std::mem::swap(&mut self.r[A], &mut self.alt[A]);
                    }
                    2 => {
                        self.r[RB] = self.r[RB].wrapping_sub(1);
                        t += self.jump_relative(b, self.r[RB] != 0);
                    }
                    3 => {
                        self.jump_relative(b, true);
                    }
                    _ => t += self.jump_relative(b, self.cond(y - 4)),
                },
                1 if y & 1 == 0 => {
                    let v = self.fetch16(b);
                    self.set_rp(p, ix, v);
                }
                1 => {
                    let (x, v) = (self.hl(ix), self.rp(p, ix));
                    let r = x as u32 + v as u32;
                    self.wz = x.wrapping_add(1);
                    let high = (r >> 8) as u8;
                    self.r[F] = self.r[F] & (S | Z | P) | ((x ^ v) >> 8) as u8 & H ^ high & H | high & XY | (r >> 16) as u8;
                    self.set_hl(ix, r as u16);
                }
                2 => match y {
                    0 | 2 => {
                        let a = self.pair(p * 2);
                        b.write(a, self.r[A]);
                        self.wz = (self.r[A] as u16) << 8 | a.wrapping_add(1) & 0xFF;
                    }
                    1 | 3 => {
                        let a = self.pair(p * 2);
                        self.r[A] = b.read(a);
                        self.wz = a.wrapping_add(1);
                    }
                    4 => {
                        let a = self.fetch16(b);
                        self.write16(b, a, self.hl(ix));
                    }
                    5 => {
                        let a = self.fetch16(b);
                        let v = self.read16(b, a);
                        self.set_hl(ix, v);
                    }
                    6 => {
                        let a = self.fetch16(b);
                        b.write(a, self.r[A]);
                        self.wz = (self.r[A] as u16) << 8 | a.wrapping_add(1) & 0xFF;
                    }
                    _ => {
                        let a = self.fetch16(b);
                        self.r[A] = b.read(a);
                        self.wz = a.wrapping_add(1);
                    }
                },
                3 => {
                    let v = self.rp(p, ix);
                    self.set_rp(p, ix, if y & 1 == 0 { v.wrapping_add(1) } else { v.wrapping_sub(1) });
                }
                4 | 5 => {
                    let i = y as usize;
                    if i == 6 {
                        let a = self.memory(b, ix, &mut t, 8);
                        let v = b.read(a);
                        let v = if z == 4 { self.inc(v) } else { self.dec(v) };
                        b.write(a, v);
                    } else {
                        let v = self.reg(i, ix);
                        let v = if z == 4 { self.inc(v) } else { self.dec(v) };
                        self.set_reg(i, ix, v);
                    }
                }
                6 => {
                    if y == 6 {
                        let a = self.memory(b, ix, &mut t, 5);
                        let v = self.fetch(b);
                        b.write(a, v);
                    } else {
                        let v = self.fetch(b);
                        self.set_reg(y as usize, ix, v);
                    }
                }
                _ => match y {
                    0..=3 => {
                        let keep = self.r[F] & (S | Z | P);
                        self.r[A] = self.rotate(y, self.r[A]);
                        self.r[F] = keep | self.r[F] & C | self.r[A] & XY;
                    }
                    4 => self.daa(),
                    5 => {
                        self.r[A] = !self.r[A];
                        self.r[F] = self.r[F] & (S | Z | P | C) | H | N | self.r[A] & XY;
                    }
                    6 => self.r[F] = self.r[F] & (S | Z | P) | (self.r[A] | self.r[F]) & XY | C,
                    _ => {
                        let c = self.r[F] & C;
                        self.r[F] = self.r[F] & (S | Z | P) | (self.r[A] | self.r[F]) & XY | c << 4 | c ^ 1;
                    }
                },
            },
            1 if op == 0x76 => self.halted = true,
            1 => {
                if z == 6 {
                    let a = self.memory(b, ix, &mut t, 8);
                    self.r[y as usize] = b.read(a);
                } else if y == 6 {
                    let a = self.memory(b, ix, &mut t, 8);
                    b.write(a, self.r[z]);
                } else {
                    self.set_reg(y as usize, ix, self.reg(z, ix));
                }
            }
            2 => {
                let v = if z == 6 {
                    let a = self.memory(b, ix, &mut t, 8);
                    b.read(a)
                } else {
                    self.reg(z, ix)
                };
                self.alu(y, v);
            }
            _ => match z {
                0 => {
                    if self.cond(y) {
                        self.pc = self.pop(b);
                        self.wz = self.pc;
                        t += 6;
                    }
                }
                1 if y & 1 == 0 => {
                    let v = self.pop(b);
                    if p == 3 {
                        self.r[A] = (v >> 8) as u8;
                        self.r[F] = v as u8;
                    } else {
                        self.set_rp(p, ix, v);
                    }
                }
                1 => match p {
                    0 => {
                        self.pc = self.pop(b);
                        self.wz = self.pc;
                    }
                    1 => {
                        for i in 0..6 {
                            std::mem::swap(&mut self.r[i], &mut self.alt[i]);
                        }
                    }
                    2 => self.pc = self.hl(ix),
                    _ => self.sp = self.hl(ix),
                },
                2 => {
                    self.wz = self.fetch16(b);
                    if self.cond(y) {
                        self.pc = self.wz;
                    }
                }
                3 => match y {
                    0 => {
                        self.pc = self.fetch16(b);
                        self.wz = self.pc;
                    }
                    2 => {
                        let port = (self.r[A] as u16) << 8 | self.fetch(b) as u16;
                        b.output(port, self.r[A]);
                        self.wz = port & 0xFF00 | port.wrapping_add(1) & 0xFF;
                    }
                    3 => {
                        let port = (self.r[A] as u16) << 8 | self.fetch(b) as u16;
                        self.r[A] = b.input(port);
                        self.wz = port.wrapping_add(1);
                    }
                    4 => {
                        let v = self.pop(b);
                        self.push(b, self.hl(ix));
                        self.set_hl(ix, v);
                        self.wz = v;
                    }
                    5 => {
                        // EX DE,HL ignore les préfixes.
                        self.r.swap(RD, RH);
                        self.r.swap(RE, RL);
                    }
                    6 => {
                        self.iff1 = false;
                        self.iff2 = false;
                    }
                    _ => {
                        self.iff1 = true;
                        self.iff2 = true;
                        self.delay = true;
                    }
                },
                4 => {
                    self.wz = self.fetch16(b);
                    if self.cond(y) {
                        self.push(b, self.pc);
                        self.pc = self.wz;
                        t += 7;
                    }
                }
                5 if y & 1 == 0 => {
                    let v = if p == 3 { (self.r[A] as u16) << 8 | self.r[F] as u16 } else { self.rp(p, ix) };
                    self.push(b, v);
                }
                5 => {
                    self.wz = self.fetch16(b);
                    self.push(b, self.pc);
                    self.pc = self.wz;
                }
                6 => {
                    let v = self.fetch(b);
                    self.alu(y, v);
                }
                _ => {
                    self.push(b, self.pc);
                    self.pc = (y as u16) << 3;
                    self.wz = self.pc;
                }
            },
        }
        t
    }

    fn bits<T: Bus>(&mut self, b: &mut T, ix: usize) -> u32 {
        let mut t = 0;
        let a = self.memory(b, ix, &mut t, 0);
        let op = if ix == 0 { self.opcode(b) } else { self.fetch(b) };
        let (y, z) = (op >> 3 & 7, (op & 7) as usize);
        let in_memory = ix > 0 || z == 6;
        let v = if in_memory { b.read(a) } else { self.r[z] };
        let r = match op >> 6 {
            0 => self.rotate(y, v),
            1 => {
                self.bit(y, v, if in_memory { (self.wz >> 8) as u8 } else { v });
                return if ix > 0 { 16 } else if in_memory { 12 } else { 8 };
            }
            2 => v & !(1 << y),
            _ => v | 1 << y,
        };
        if in_memory {
            b.write(a, r);
        }
        if z != 6 {
            self.r[z] = r;
        }
        if ix > 0 { 19 } else if in_memory { 15 } else { 8 }
    }

    fn extended<T: Bus>(&mut self, b: &mut T) -> u32 {
        let op = self.opcode(b);
        let y = op >> 3 & 7;
        let p = (y >> 1) as usize;
        match op {
            0x40..=0x7F => match op & 7 {
                0 => {
                    let bc = self.pair(RB);
                    let v = b.input(bc);
                    self.wz = bc.wrapping_add(1);
                    self.r[F] = self.r[F] & C | szxy(v) | parity(v);
                    if y != 6 {
                        self.r[y as usize] = v;
                    }
                    12
                }
                1 => {
                    let bc = self.pair(RB);
                    b.output(bc, if y == 6 { 0 } else { self.r[y as usize] });
                    self.wz = bc.wrapping_add(1);
                    12
                }
                2 => {
                    let (x, v, c) = (self.pair(RH), self.rp(p, 0), (self.r[F] & C) as u32);
                    self.wz = x.wrapping_add(1);
                    let add = y & 1 != 0;
                    let w = if add { x as u32 + v as u32 + c } else { (x as u32).wrapping_sub(v as u32).wrapping_sub(c) };
                    let r = w as u16;
                    let over = if add { (x ^ r) & (v ^ r) } else { (x ^ v) & (x ^ r) };
                    self.r[F] = (r >> 8) as u8 & (S | XY)
                        | if r == 0 { Z } else { 0 }
                        | ((x ^ v ^ r) >> 8) as u8 & H
                        | (over >> 13) as u8 & P
                        | if add { 0 } else { N }
                        | (w >> 16) as u8 & C;
                    self.set_pair(RH, r);
                    15
                }
                3 => {
                    let a = self.fetch16(b);
                    if y & 1 == 0 {
                        self.write16(b, a, self.rp(p, 0));
                    } else {
                        let v = self.read16(b, a);
                        self.set_rp(p, 0, v);
                    }
                    20
                }
                4 => {
                    let v = std::mem::take(&mut self.r[A]);
                    self.alu(2, v);
                    8
                }
                5 => {
                    self.pc = self.pop(b);
                    self.wz = self.pc;
                    self.iff1 = self.iff2;
                    14
                }
                6 => {
                    self.im = [0, 0, 1, 2][(y & 3) as usize];
                    8
                }
                _ => match y {
                    0 => {
                        self.i = self.r[A];
                        9
                    }
                    1 => {
                        self.refresh = self.r[A];
                        9
                    }
                    2 | 3 => {
                        self.r[A] = if y == 2 { self.i } else { self.refresh };
                        self.r[F] = self.r[F] & C | szxy(self.r[A]) | if self.iff2 { P } else { 0 };
                        9
                    }
                    4 | 5 => {
                        let hl = self.pair(RH);
                        let (v, a) = (b.read(hl), self.r[A]);
                        self.wz = hl.wrapping_add(1);
                        let (m, low) = if y == 4 { (v >> 4 | a << 4, v & 15) } else { (v << 4 | a & 15, v >> 4) };
                        b.write(hl, m);
                        self.r[A] = a & 0xF0 | low;
                        self.r[F] = self.r[F] & C | szxy(self.r[A]) | parity(self.r[A]);
                        18
                    }
                    _ => 8,
                },
            },
            0xA0..=0xBF if op & 7 < 4 => self.block(b, op),
            _ => 8,
        }
    }

    /// Instructions de bloc : LDI, CPI, INI, OUTI et leurs variantes.
    fn block<T: Bus>(&mut self, b: &mut T, op: u8) -> u32 {
        let step = if op & 8 == 0 { 1u16 } else { 0xFFFF };
        let hl = self.pair(RH);
        let mut again = op & 0x10 != 0;
        self.set_pair(RH, hl.wrapping_add(step));
        match op & 3 {
            k @ (0 | 1) => {
                let v = b.read(hl);
                let bc = self.pair(RB).wrapping_sub(1);
                self.set_pair(RB, bc);
                let left = if bc != 0 { P } else { 0 };
                again &= bc != 0;
                let n;
                if k == 0 {
                    let de = self.pair(RD);
                    b.write(de, v);
                    self.set_pair(RD, de.wrapping_add(step));
                    n = self.r[A].wrapping_add(v);
                    self.r[F] = self.r[F] & (S | Z | C) | left;
                } else {
                    let r = self.r[A].wrapping_sub(v);
                    let half = (self.r[A] ^ v ^ r) & H;
                    n = r.wrapping_sub(half >> 4);
                    self.r[F] = self.r[F] & C | N | half | szxy(r) & (S | Z) | left;
                    self.wz = self.wz.wrapping_add(step);
                    again &= r != 0;
                }
                self.r[F] |= n & 8 | (n & 2) << 4;
            }
            k => {
                let v;
                let sum;
                if k == 2 {
                    let bc = self.pair(RB);
                    v = b.input(bc);
                    b.write(hl, v);
                    self.wz = bc.wrapping_add(step);
                    sum = v as u16 + self.r[RC].wrapping_add(step as u8) as u16;
                    self.r[RB] = self.r[RB].wrapping_sub(1);
                } else {
                    v = b.read(hl);
                    self.r[RB] = self.r[RB].wrapping_sub(1);
                    let bc = self.pair(RB);
                    b.output(bc, v);
                    self.wz = bc.wrapping_add(step);
                    sum = v as u16 + self.r[RL] as u16;
                }
                let left = self.r[RB];
                self.r[F] = szxy(left) | (v & 0x80) >> 6 | if sum > 255 { H | C } else { 0 } | parity(sum as u8 & 7 ^ left);
                again &= left != 0;
            }
        }
        if again {
            self.pc = self.pc.wrapping_sub(2);
            if op & 3 < 2 {
                self.wz = self.pc.wrapping_add(1);
            }
            return 21;
        }
        16
    }
}

//! Essai d'un jeu sans interface : essai <fichier> <images> [capture.ppm] [sortie=serie|6000] [touches=bits@image,...]
use revolation_libretro::{open, state::Stream, z80, Machine};
use std::io::Write;

/// Programmes de contrôle du Z80 prévus pour CP/M.
struct Cpm(Vec<u8>, Vec<u8>);
impl z80::Bus for Cpm {
    fn read(&mut self, a: u16) -> u8 {
        self.0[a as usize]
    }
    fn write(&mut self, a: u16, v: u8) {
        self.0[a as usize] = v;
    }
    fn input(&mut self, _: u16) -> u8 {
        0xFF
    }
    fn output(&mut self, _: u16, _: u8) {}
}

fn cpm(rom: &[u8]) {
    let mut b = Cpm(vec![0; 0x10000], Vec::new());
    b.0[0x100..0x100 + rom.len()].copy_from_slice(rom);
    b.0[6..8].copy_from_slice(&[0, 0xF0]);
    b.0[5] = 0xC9;
    let mut c = z80::Z80::default();
    (c.pc, c.sp) = (0x100, 0xF000);
    while c.pc != 0 {
        if c.pc == 5 {
            match c.r[1] {
                2 => b.1.push(c.r[3]),
                9 => {
                    let mut a = (c.r[2] as usize) << 8 | c.r[3] as usize;
                    while b.0[a] != b'$' {
                        b.1.push(b.0[a]);
                        a += 1;
                    }
                }
                _ => {}
            }
        }
        z80::Z80::step(&mut c, &mut b, false);
    }
    println!("{}", String::from_utf8_lossy(&b.1));
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let rom = std::fs::read(&args[1]).unwrap();
    let ext = args[1].rsplit('.').next().unwrap().to_lowercase();
    if ext == "com" || ext == "cim" {
        return cpm(&rom);
    }
    let frames: u32 = args[2].parse().unwrap();
    let opt = |k: &str| args.iter().find_map(|a| a.strip_prefix(k));
    let keys: Vec<(u16, u32)> =
        opt("touches=").unwrap_or("").split(',').filter_map(|p| p.split_once('@')).map(|(b, f)| (b.parse().unwrap(), f.parse().unwrap())).collect();
    let Some(mut m): Option<Box<dyn Machine>> = open(&rom, &ext) else { return println!("cartouche refusée") };
    let mut audio = Vec::new();
    let (mut sum, mut n) = (0f64, 0usize);
    let start = std::time::Instant::now();
    for f in 0..frames {
        let pad = keys.iter().filter(|k| (k.1..k.1 + 6).contains(&f)).fold(0, |b, k| b | k.0);
        audio.clear();
        m.run_frame(pad, &mut audio);
        sum += audio.iter().map(|&v| (v as f64).powi(2)).sum::<f64>();
        n += audio.len();
        // Un aller-retour d'état au milieu de la partie ne doit rien changer.
        if opt("etat=").is_some() && f == frames / 2 {
            let mut a = Vec::new();
            m.sync(&mut Stream::saving(&mut a));
            let mut other = open(&rom, &ext).unwrap();
            other.sync(&mut Stream::loading(&mut a.clone()));
            m = other;
            println!("état : {} octets", a.len());
        }
    }
    let t = start.elapsed().as_secs_f64();
    let hash = m.frame().iter().fold(0u32, |h, p| h.rotate_left(5) ^ p.wrapping_mul(0x9E3779B1));
    println!("{:.0} images/s, son {:.0} éch./image, niveau {:.0}, image {:08x}", frames as f64 / t, n as f64 / 2.0 / frames as f64, (sum / n.max(1) as f64).sqrt(), hash);
    if let Some(p) = args.get(3).filter(|p| p.ends_with(".ppm")) {
        let (w, h) = m.size();
        let mut o = std::fs::File::create(p).unwrap();
        write!(o, "P6 {w} {h} 255\n").unwrap();
        let px: Vec<u8> = m.frame()[..(w * h) as usize].iter().flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8]).collect();
        o.write_all(&px).unwrap();
    }
}

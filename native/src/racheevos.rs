//! Moteur de succes RetroAchievements en Rust pur (aucune dependance), format « MemAddr »
//! officiel (reference : grammaire leiradel/rcheevos). Le moteur est autonome et testable sans
//! emulateur : l'appelant fournit un acces memoire via le trait [`Memory`] (adresses RA a base 0),
//! lit la memoire emulee et appelle [`Set::eval_frame`] une fois par frame.
//!
//! Ce qui est GERE :
//! - Operandes memoire : `0xH` (8 bits), `0x` (16 bits LE), `0xX` (32 bits LE), `0xW` (24 bits LE),
//!   `0xL`/`0xU` (nibble bas/haut), `0xM`..`0xT` (bit 0..7).
//! - Prefixes d'operande : `d` (delta, frame precedente), `p` (prior, traite comme delta),
//!   `b` (BCD). Le prefixe `~` (invert) est ignore/non gere.
//! - Constantes : `h1F` (hexa), decimal brut (`5`), `v123` (valeur signee, parsee).
//! - Operateurs : `=` `==` `!=` `<` `<=` `>` `>=`.
//! - Flags : (aucun) condition standard, `R:` ResetIf, `P:` PauseIf, `A:` AddSource,
//!   `B:` SubSource, `C:` AddHits.
//! - Compteurs de coups `(N)` ou `.N.` ; groupes separes par `_` (ET) et alt groups par `S`.
//!
//! Ce qui n'est PAS gere (documente, ne plante pas) :
//! - Fonctions Lua `@nom` : la condition est marquee toujours-fausse.
//! - Flottants `f1.5` : marques non geres (toujours-faux).
//! - Autres flags (`M:` Measured, `I:` AddAddress, `N:` AndNext, `O:` OrNext, `Z:` ResetNextIf,
//!   `K:` Remember, etc.) : la condition est ignoree (ne bloque ni ne declenche le groupe).
//! - Tailles BE / bitcount (`0xG`,`0xI`,`0xJ`,`0xK`) : operande marquee non geree (toujours-faux).
//! - `v123` sert aux leaderboards (parse mais hors scope d'evaluation d'un succes).
//!
//! NOTE sur les alt groups : la grammaire officielle rcheevos declenche quand le groupe CORE est
//! vrai ET qu'au moins un alt group est vrai (ou aucun alt). Ici on suit l'intention de la tache
//! (exemple `A_B S C_D` = « (A ET B) OU (C ET D) ») : un succes se declenche des qu'UN groupe
//! (core ou alt) est entierement vrai. Pour un succes sans alt group, le comportement est identique.

use std::collections::HashMap;

/// Acces a la memoire emulee (adresses RetroAchievements a base 0). Implemente par l'appelant.
pub trait Memory {
    fn read(&self, addr: u32) -> u8;
}

/// Taille / extraction d'un operande memoire.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Size {
    Byte,       // 8 bits
    Word,       // 16 bits LE
    TByte,      // 24 bits LE
    DWord,      // 32 bits LE
    LowNibble,  // bits 0..3
    HighNibble, // bits 4..7
    Bit(u8),    // bit n (0..7)
}

/// Un operande d'une condition.
#[derive(Clone, Debug)]
enum Operand {
    Const(i64),
    Mem {
        size: Size,
        addr: u32,
        delta: bool,
        bcd: bool,
    },
    /// Lua (`@`), flottant, ou taille non geree : traite comme toujours-faux.
    Unsupported,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cmp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Flag {
    Standard,
    ResetIf,
    PauseIf,
    AddSource,
    SubSource,
    AddHits,
    /// Flag non gere (M/I/N/O/Z/K...) : condition ignoree.
    Unsupported,
}

/// Une condition compilee.
#[derive(Clone, Debug)]
struct Cond {
    flag: Flag,
    lhs: Operand,
    cmp: Option<Cmp>,
    rhs: Operand,
    target: u32, // compteur de coups vise (0 = aucun)
    hits: u32,   // etat runtime
    /// Un operande (ou les deux) est non gere : la comparaison est toujours fausse.
    bad: bool,
}

/// Un declencheur compile (groupe core + alt groups) avec son etat (hits + snapshot delta).
pub struct Trigger {
    core: Vec<Cond>,
    alts: Vec<Vec<Cond>>,
    prev: HashMap<u32, u8>,
}

/// Parse une chaine MemAddr seule (utile pour les tests).
pub fn parse_memaddr(mem: &str) -> Trigger {
    Trigger::parse(mem)
}

impl Trigger {
    /// Compile une chaine MemAddr.
    pub fn parse(mem: &str) -> Trigger {
        let mut groups = split_groups(mem).into_iter();
        let core = match groups.next() {
            Some(g) => parse_group(&g),
            None => Vec::new(),
        };
        let alts: Vec<Vec<Cond>> = groups.map(|g| parse_group(&g)).collect();
        Trigger {
            core,
            alts,
            prev: HashMap::new(),
        }
    }

    /// Evalue une frame. Renvoie `true` si le declencheur est satisfait cette frame.
    /// Maintient lui-meme l'etat « frame precedente » (delta).
    pub fn evaluate<M: Memory>(&mut self, mem: &M) -> bool {
        let prev = std::mem::take(&mut self.prev);
        let mut frame = Frame {
            mem,
            prev: &prev,
            cur: HashMap::new(),
        };
        let res = self.eval_internal(&mut frame);
        self.prev = frame.cur;
        res
    }

    fn eval_internal<M: Memory>(&mut self, f: &mut Frame<M>) -> bool {
        // 1) Pause par groupe.
        let core_paused = group_pause(&mut self.core, f);
        let mut alt_paused = Vec::with_capacity(self.alts.len());
        for a in &mut self.alts {
            alt_paused.push(group_pause(a, f));
        }

        // 2) ResetIf par groupe (remet a zero les hits du groupe concerne).
        let mut reset_any = false;
        if !core_paused && group_reset(&mut self.core, f) {
            for c in &mut self.core {
                c.hits = 0;
            }
            reset_any = true;
        }
        for (idx, a) in self.alts.iter_mut().enumerate() {
            if !alt_paused[idx] && group_reset(a, f) {
                for c in a.iter_mut() {
                    c.hits = 0;
                }
                reset_any = true;
            }
        }
        if reset_any {
            return false; // pas de declenchement la frame d'un reset
        }

        // 3) Conditions standard (incremente les hits). On evalue TOUS les groupes.
        let core_met = !core_paused && group_standard(&mut self.core, f);
        let has_alt = !self.alts.is_empty();
        let mut any_alt = false;
        for (idx, a) in self.alts.iter_mut().enumerate() {
            let m = !alt_paused[idx] && group_standard(a, f);
            if m {
                any_alt = true;
            }
        }

        if has_alt {
            core_met || any_alt
        } else {
            core_met
        }
    }
}

/// Lecteur memoire d'une frame : enregistre les octets lus (pour construire le snapshot delta
/// de la frame suivante) et lit les valeurs delta dans le snapshot precedent.
struct Frame<'a, M: Memory> {
    mem: &'a M,
    prev: &'a HashMap<u32, u8>,
    cur: HashMap<u32, u8>,
}

impl<'a, M: Memory> Frame<'a, M> {
    fn byte(&mut self, addr: u32, delta: bool) -> u8 {
        let cur = self.mem.read(addr);
        self.cur.insert(addr, cur);
        if delta {
            *self.prev.get(&addr).unwrap_or(&cur)
        } else {
            cur
        }
    }

    fn read_op(&mut self, op: &Operand) -> i64 {
        match op {
            Operand::Const(v) => *v,
            Operand::Unsupported => 0,
            Operand::Mem {
                size,
                addr,
                delta,
                bcd,
            } => {
                let a = *addr;
                let d = *delta;
                let raw: u32 = match size {
                    Size::Byte => self.byte(a, d) as u32,
                    Size::Word => {
                        let b0 = self.byte(a, d) as u32;
                        let b1 = self.byte(a + 1, d) as u32;
                        b0 | (b1 << 8)
                    }
                    Size::TByte => {
                        let b0 = self.byte(a, d) as u32;
                        let b1 = self.byte(a + 1, d) as u32;
                        let b2 = self.byte(a + 2, d) as u32;
                        b0 | (b1 << 8) | (b2 << 16)
                    }
                    Size::DWord => {
                        let b0 = self.byte(a, d) as u32;
                        let b1 = self.byte(a + 1, d) as u32;
                        let b2 = self.byte(a + 2, d) as u32;
                        let b3 = self.byte(a + 3, d) as u32;
                        b0 | (b1 << 8) | (b2 << 16) | (b3 << 24)
                    }
                    Size::LowNibble => (self.byte(a, d) & 0x0f) as u32,
                    Size::HighNibble => ((self.byte(a, d) >> 4) & 0x0f) as u32,
                    Size::Bit(n) => ((self.byte(a, d) >> n) & 1) as u32,
                };
                let v = if *bcd { from_bcd(raw) } else { raw };
                v as i64
            }
        }
    }
}

fn from_bcd(mut v: u32) -> u32 {
    let mut r = 0u32;
    let mut mult = 1u32;
    while v > 0 {
        r = r.saturating_add((v & 0xf) * mult);
        mult = mult.saturating_mul(10);
        v >>= 4;
    }
    r
}

fn cmp_opt(l: i64, c: Option<Cmp>, r: i64) -> bool {
    match c {
        Some(Cmp::Eq) => l == r,
        Some(Cmp::Ne) => l != r,
        Some(Cmp::Lt) => l < r,
        Some(Cmp::Le) => l <= r,
        Some(Cmp::Gt) => l > r,
        Some(Cmp::Ge) => l >= r,
        None => false,
    }
}

/// Detecte si au moins une PauseIf du groupe est vraie (gel du groupe cette frame).
fn group_pause<M: Memory>(conds: &mut [Cond], f: &mut Frame<M>) -> bool {
    let mut add_val: i64 = 0;
    let mut paused = false;
    for c in conds.iter_mut() {
        match c.flag {
            Flag::AddSource => {
                add_val += f.read_op(&c.lhs);
            }
            Flag::SubSource => {
                add_val -= f.read_op(&c.lhs);
            }
            Flag::PauseIf => {
                let l = f.read_op(&c.lhs) + add_val;
                let r = f.read_op(&c.rhs);
                let now = !c.bad && cmp_opt(l, c.cmp, r);
                if now {
                    if c.target > 0 {
                        if c.hits < c.target {
                            c.hits += 1;
                        }
                        if c.hits >= c.target {
                            paused = true;
                        }
                    } else {
                        paused = true;
                    }
                }
                add_val = 0;
            }
            _ => {
                add_val = 0;
            }
        }
    }
    paused
}

/// Detecte si au moins une ResetIf du groupe est vraie.
fn group_reset<M: Memory>(conds: &mut [Cond], f: &mut Frame<M>) -> bool {
    let mut add_val: i64 = 0;
    let mut reset = false;
    for c in conds.iter_mut() {
        match c.flag {
            Flag::AddSource => {
                add_val += f.read_op(&c.lhs);
            }
            Flag::SubSource => {
                add_val -= f.read_op(&c.lhs);
            }
            Flag::ResetIf => {
                let l = f.read_op(&c.lhs) + add_val;
                let r = f.read_op(&c.rhs);
                let now = !c.bad && cmp_opt(l, c.cmp, r);
                if now {
                    if c.target > 0 {
                        if c.hits < c.target {
                            c.hits += 1;
                        }
                        if c.hits >= c.target {
                            reset = true;
                        }
                    } else {
                        reset = true;
                    }
                }
                add_val = 0;
            }
            _ => {
                add_val = 0;
            }
        }
    }
    reset
}

/// Evalue les conditions standard du groupe (incremente les hits) et renvoie si le groupe est
/// entierement satisfait.
fn group_standard<M: Memory>(conds: &mut [Cond], f: &mut Frame<M>) -> bool {
    let mut add_val: i64 = 0;
    let mut add_hits: u32 = 0;
    let mut all_met = true;
    for c in conds.iter_mut() {
        match c.flag {
            Flag::AddSource => {
                add_val += f.read_op(&c.lhs);
            }
            Flag::SubSource => {
                add_val -= f.read_op(&c.lhs);
            }
            Flag::AddHits => {
                let l = f.read_op(&c.lhs) + add_val;
                let r = f.read_op(&c.rhs);
                let now = !c.bad && cmp_opt(l, c.cmp, r);
                if now {
                    c.hits = c.hits.saturating_add(1);
                }
                add_hits = add_hits.saturating_add(c.hits);
                add_val = 0;
            }
            Flag::Standard => {
                let l = f.read_op(&c.lhs) + add_val;
                let r = f.read_op(&c.rhs);
                let now = !c.bad && cmp_opt(l, c.cmp, r);
                if now && (c.target == 0 || c.hits < c.target) {
                    c.hits = c.hits.saturating_add(1);
                }
                let eff = c.hits.saturating_add(add_hits);
                let met = if c.target == 0 { now } else { eff >= c.target };
                if !met {
                    all_met = false;
                }
                add_val = 0;
                add_hits = 0;
            }
            // ResetIf / PauseIf deja traitees ailleurs ; flag non gere : ignore.
            Flag::ResetIf | Flag::PauseIf | Flag::Unsupported => {
                add_val = 0;
                add_hits = 0;
            }
        }
    }
    all_met
}

// ---------------------------------------------------------------------------
// Parsing
// ---------------------------------------------------------------------------

/// Decoupe la chaine en groupes sur 'S', sans casser une taille `0xS` (bit 6).
fn split_groups(s: &str) -> Vec<String> {
    let b = s.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'S' {
            let is_size = i >= 2 && b[i - 1] == b'x' && b[i - 2] == b'0';
            if !is_size {
                parts.push(s[start..i].to_string());
                start = i + 1;
            }
        }
        i += 1;
    }
    parts.push(s[start..].to_string());
    parts
}

fn parse_group(s: &str) -> Vec<Cond> {
    s.split('_')
        .filter(|c| !c.trim().is_empty())
        .map(parse_cond)
        .collect()
}

fn flag_from(b: u8) -> Flag {
    match b {
        b'R' => Flag::ResetIf,
        b'P' => Flag::PauseIf,
        b'A' => Flag::AddSource,
        b'B' => Flag::SubSource,
        b'C' => Flag::AddHits,
        _ => Flag::Unsupported,
    }
}

fn parse_cond(raw: &str) -> Cond {
    let s = raw.trim();
    let b = s.as_bytes();

    // Flag : une lettre suivie de ':'.
    let (flag, rest) = if b.len() >= 2 && b[1] == b':' {
        (flag_from(b[0]), &s[2..])
    } else {
        (Flag::Standard, s)
    };

    // Compteur de coups : (N) ou .N. en fin.
    let mut rest = rest.to_string();
    let mut target = 0u32;
    if rest.ends_with(')') {
        if let Some(p) = rest.rfind('(') {
            if let Ok(n) = rest[p + 1..rest.len() - 1].trim().parse::<u32>() {
                target = n;
                rest.truncate(p);
            }
        }
    } else if rest.ends_with('.') && rest.len() >= 3 {
        let inner = &rest[..rest.len() - 1];
        if let Some(p) = inner.rfind('.') {
            if let Ok(n) = inner[p + 1..].trim().parse::<u32>() {
                target = n;
                rest = inner[..p].to_string();
            }
        }
    }
    let rest = rest.trim();

    // Comparaison.
    let (lhs_s, cmp, rhs_s) = split_op(rest);
    let lhs = parse_operand(lhs_s);
    let rhs = if cmp.is_some() {
        parse_operand(rhs_s)
    } else {
        Operand::Const(0)
    };
    let bad = matches!(lhs, Operand::Unsupported)
        || (cmp.is_some() && matches!(rhs, Operand::Unsupported));

    Cond {
        flag,
        lhs,
        cmp,
        rhs,
        target,
        hits: 0,
        bad,
    }
}

fn split_op(s: &str) -> (&str, Option<Cmp>, &str) {
    let b = s.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        match b[i] {
            b'!' => {
                // '!=' uniquement
                if i + 1 < b.len() && b[i + 1] == b'=' {
                    return (&s[..i], Some(Cmp::Ne), &s[i + 2..]);
                }
                i += 1;
            }
            b'=' => {
                let two = i + 1 < b.len() && b[i + 1] == b'=';
                let off = if two { 2 } else { 1 };
                return (&s[..i], Some(Cmp::Eq), &s[i + off..]);
            }
            b'<' => {
                if i + 1 < b.len() && b[i + 1] == b'=' {
                    return (&s[..i], Some(Cmp::Le), &s[i + 2..]);
                }
                return (&s[..i], Some(Cmp::Lt), &s[i + 1..]);
            }
            b'>' => {
                if i + 1 < b.len() && b[i + 1] == b'=' {
                    return (&s[..i], Some(Cmp::Ge), &s[i + 2..]);
                }
                return (&s[..i], Some(Cmp::Gt), &s[i + 1..]);
            }
            _ => {
                i += 1;
            }
        }
    }
    (s, None, "")
}

fn size_letter(c: u8) -> Option<Size> {
    Some(match c {
        b'H' => Size::Byte,
        b'X' => Size::DWord,
        b'W' => Size::TByte,
        b'L' => Size::LowNibble,
        b'U' => Size::HighNibble,
        b'M' => Size::Bit(0),
        b'N' => Size::Bit(1),
        b'O' => Size::Bit(2),
        b'P' => Size::Bit(3),
        b'Q' => Size::Bit(4),
        b'R' => Size::Bit(5),
        b'S' => Size::Bit(6),
        b'T' => Size::Bit(7),
        _ => return None,
    })
}

fn parse_operand(s: &str) -> Operand {
    let s = s.trim();
    if s.is_empty() {
        return Operand::Const(0);
    }
    let b = s.as_bytes();

    // Prefixes de modificateur : d (delta), p (prior ~ delta), b (BCD), ~ (invert, ignore).
    let mut i = 0usize;
    let mut delta = false;
    let mut bcd = false;
    while i < b.len() {
        match b[i] {
            b'd' => {
                delta = true;
                i += 1;
            }
            b'p' => {
                delta = true; // prior traite comme delta (1 frame d'historique)
                i += 1;
            }
            b'b' => {
                bcd = true;
                i += 1;
            }
            b'~' => {
                i += 1; // invert : non gere, ignore
            }
            _ => break,
        }
    }
    let body = &s[i..];

    // Operande memoire.
    if let Some(hex) = body.strip_prefix("0x") {
        let hb = hex.as_bytes();
        let (size, addr_str) = if !hb.is_empty() {
            if let Some(sz) = size_letter(hb[0]) {
                (sz, &hex[1..])
            } else if hb[0].is_ascii_hexdigit() {
                (Size::Word, hex) // 16 bits par defaut
            } else {
                return Operand::Unsupported; // taille non geree (G/I/J/K...)
            }
        } else {
            (Size::Word, hex)
        };
        let addr = u32::from_str_radix(addr_str.trim(), 16).unwrap_or(0);
        return Operand::Mem {
            size,
            addr,
            delta,
            bcd,
        };
    }

    // Constantes.
    if let Some(h) = body.strip_prefix('h') {
        return Operand::Const(i64::from_str_radix(h.trim(), 16).unwrap_or(0));
    }
    if let Some(v) = body.strip_prefix('v') {
        return Operand::Const(v.trim().parse::<i64>().unwrap_or(0));
    }
    if body.starts_with('@') || body.starts_with('f') {
        return Operand::Unsupported; // Lua / flottant : non gere
    }
    if let Ok(n) = body.parse::<i64>() {
        return Operand::Const(n);
    }
    Operand::Unsupported
}

// ---------------------------------------------------------------------------
// API « Set » de haut niveau
// ---------------------------------------------------------------------------

/// Description d'un succes a compiler.
pub struct Achievement {
    pub id: u32,
    pub title: String,
    pub points: u32,
    /// Chaine MemAddr.
    pub mem: String,
}

struct Item {
    id: u32,
    #[allow(dead_code)]
    title: String,
    #[allow(dead_code)]
    points: u32,
    trig: Trigger,
    unlocked: bool,
}

/// Un jeu de succes compiles.
pub struct Set {
    items: Vec<Item>,
}

impl Set {
    /// Compile les chaines MemAddr une fois.
    pub fn parse(achievements: Vec<Achievement>) -> Self {
        let items = achievements
            .into_iter()
            .map(|a| Item {
                id: a.id,
                title: a.title,
                points: a.points,
                trig: Trigger::parse(&a.mem),
                unlocked: false,
            })
            .collect();
        Set { items }
    }

    /// Evalue une frame et renvoie les IDs des succes debloques cette frame.
    pub fn eval_frame<M: Memory>(&mut self, mem: &M) -> Vec<u32> {
        let mut out = Vec::new();
        for it in &mut self.items {
            if it.unlocked {
                continue;
            }
            if it.trig.evaluate(mem) {
                it.unlocked = true;
                out.push(it.id);
            }
        }
        out
    }

    pub fn is_unlocked(&self, id: u32) -> bool {
        self.items.iter().any(|i| i.id == id && i.unlocked)
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    struct Ram {
        m: Vec<u8>,
    }
    impl Ram {
        fn new() -> Self {
            Ram { m: vec![0; 0x1000] }
        }
        fn set(&mut self, addr: u32, v: u8) {
            self.m[addr as usize] = v;
        }
    }
    impl Memory for Ram {
        fn read(&self, addr: u32) -> u8 {
            self.m.get(addr as usize).copied().unwrap_or(0)
        }
    }

    #[test]
    fn operandes_tailles() {
        let mut r = Ram::new();
        r.set(0x10, 0x12);
        r.set(0x11, 0x34);
        r.set(0x12, 0x56);
        r.set(0x13, 0x78);

        // 8 bits
        assert!(parse_memaddr("0xH0010=h12").evaluate(&r));
        // 16 bits LE -> 0x3412
        assert!(parse_memaddr("0x0010=h3412").evaluate(&r));
        // 32 bits LE -> 0x78563412
        assert!(parse_memaddr("0xX0010=h78563412").evaluate(&r));
        // 24 bits LE -> 0x563412
        assert!(parse_memaddr("0xW0010=h563412").evaluate(&r));
        // nibble bas / haut de 0x12
        assert!(parse_memaddr("0xL0010=2").evaluate(&r));
        assert!(parse_memaddr("0xU0010=1").evaluate(&r));
        // bits de 0x12 = 0b0001_0010 : bit1 et bit4 a 1, bit0 a 0
        assert!(parse_memaddr("0xM0010=0").evaluate(&r)); // bit0
        assert!(parse_memaddr("0xN0010=1").evaluate(&r)); // bit1
        assert!(parse_memaddr("0xQ0010=1").evaluate(&r)); // bit4
    }

    #[test]
    fn comparaison_simple() {
        let mut r = Ram::new();
        r.set(0x10, 5);
        assert!(parse_memaddr("0xH0010=5").evaluate(&r));
        assert!(parse_memaddr("0xH0010>=5").evaluate(&r));
        assert!(parse_memaddr("0xH0010!=6").evaluate(&r));
        assert!(!parse_memaddr("0xH0010=6").evaluate(&r));
        assert!(!parse_memaddr("0xH0010<5").evaluate(&r));
    }

    #[test]
    fn delta() {
        let mut r = Ram::new();
        let mut t = parse_memaddr("d0xH0010=6_0xH0010=5");
        // Frame 1 : valeur 6. delta==6 (pas d'historique) mais courant==6 != 5 -> pas declenche.
        r.set(0x10, 6);
        assert!(!t.evaluate(&r));
        // Frame 2 : valeur passe a 5. delta==6, courant==5 -> declenche.
        r.set(0x10, 5);
        assert!(t.evaluate(&r));
    }

    #[test]
    fn hit_count() {
        let mut r = Ram::new();
        r.set(0x10, 5);
        let mut t = parse_memaddr("0xH0010=5(3)");
        assert!(!t.evaluate(&r)); // 1
        assert!(!t.evaluate(&r)); // 2
        assert!(t.evaluate(&r)); // 3 -> declenche
                                 // reste declenche meme si la valeur change (hits conserves)
        r.set(0x10, 0);
        assert!(t.evaluate(&r));
    }

    #[test]
    fn reset_if() {
        let mut r = Ram::new();
        r.set(0x10, 5);
        r.set(0x20, 0);
        let mut t = parse_memaddr("R:0xH0020=1_0xH0010=5(3)");
        assert!(!t.evaluate(&r));
        assert_eq!(t.core[1].hits, 1);
        assert!(!t.evaluate(&r));
        assert_eq!(t.core[1].hits, 2);
        // ResetIf vrai : hits remis a zero, pas de declenchement.
        r.set(0x20, 1);
        assert!(!t.evaluate(&r));
        assert_eq!(t.core[1].hits, 0);
        // Il faut de nouveau 3 frames vraies.
        r.set(0x20, 0);
        assert!(!t.evaluate(&r));
        assert!(!t.evaluate(&r));
        assert!(t.evaluate(&r));
    }

    #[test]
    fn alt_groups() {
        // (0x10=5 ET 0x11=1) OU (0x10=9 ET 0x11=2)
        let mem = "0xH0010=5_0xH0011=1S0xH0010=9_0xH0011=2";
        let mut r = Ram::new();

        // Chemin core.
        let mut t = parse_memaddr(mem);
        r.set(0x10, 5);
        r.set(0x11, 1);
        assert!(t.evaluate(&r));

        // Chemin alt.
        let mut t = parse_memaddr(mem);
        r.set(0x10, 9);
        r.set(0x11, 2);
        assert!(t.evaluate(&r));

        // Aucun groupe complet.
        let mut t = parse_memaddr(mem);
        r.set(0x10, 9);
        r.set(0x11, 1);
        assert!(!t.evaluate(&r));
    }

    #[test]
    fn add_source() {
        let mut r = Ram::new();
        r.set(0x10, 4);
        r.set(0x11, 6);
        // somme 0x10 + 0x11 == 10
        assert!(parse_memaddr("A:0xH0010_0xH0011=10").evaluate(&r));
        r.set(0x11, 5);
        let mut t = parse_memaddr("A:0xH0010_0xH0011=10");
        assert!(!t.evaluate(&r)); // 4 + 5 = 9
    }

    #[test]
    fn add_hits() {
        let mut r = Ram::new();
        // C: ajoute ses coups au compteur de la condition suivante.
        let mut t = parse_memaddr("C:0xH0010=1_0xH0011=1(3)");
        r.set(0x10, 1);
        r.set(0x11, 1);
        // Chaque frame : add_hits(cond0)=n, cond1 hits=n -> effectif 2n.
        assert!(!t.evaluate(&r)); // cond0 hits1, cond1 hits1 -> eff 2
        assert!(t.evaluate(&r)); // cond0 hits2, cond1 hits2 -> eff 4 >= 3
    }

    #[test]
    fn set_unlock_latch() {
        let mut r = Ram::new();
        r.set(0x10, 5);
        let mut set = Set::parse(vec![Achievement {
            id: 42,
            title: "Test".into(),
            points: 5,
            mem: "0xH0010=5".into(),
        }]);
        let unlocked = set.eval_frame(&r);
        assert_eq!(unlocked, vec![42]);
        assert!(set.is_unlocked(42));
        // Deja debloque : ne re-declenche pas.
        let again = set.eval_frame(&r);
        assert!(again.is_empty());
    }

    #[test]
    fn bcd_et_lua() {
        let mut r = Ram::new();
        r.set(0x10, 0x42); // BCD 0x42 -> 42 decimal
        assert!(parse_memaddr("b0xH0010=42").evaluate(&r));
        // Lua : toujours faux, ne plante pas.
        assert!(!parse_memaddr("@Foo()=1").evaluate(&r));
    }
}

//! Jeux fabriqués de toutes pièces et chiffrés avec des clés inventées.

use super::*;
use aes::cipher::BlockEncryptMut;

const TEXT: &str = "# clés inventées pour l'essai
generator=00112233445566778899AABBCCDDEEFF
slot0x2CKeyX=0102030405060708090A0B0C0D0E0F10
slot0x25KeyX=1112131415161718191A1B1C1D1E1F20
slot0x1BKeyX=3132333435363738393A3B3C3D3E3F40
slot0x3DKeyX=2122232425262728292A2B2C2D2E2F30
common0=A0A1A2A3A4A5A6A7A8A9AAABACADAEAF
";
const PROGRAM: u64 = 0x0004_0000_0012_3400;
const SEED: Key = [7; 16];

fn keys() -> Keys {
    let mut k = Keys::default();
    k.read_text(TEXT);
    k.seeds.insert(PROGRAM, SEED);
    k
}

fn put32(d: &mut [u8], at: usize, v: u32) {
    d[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// Partie de jeu en clair, avec ses sommes de contrôle.
fn plain_ncch(version: u8) -> Vec<u8> {
    let mut x = 5u32;
    let mut d: Vec<u8> = (0..0x6000)
        .map(|_| {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            (x >> 24) as u8
        })
        .collect();
    d[0x100..0x200].fill(0);
    d[0x100..0x104].copy_from_slice(b"NCCH");
    d[0x108..0x110].copy_from_slice(&PROGRAM.to_le_bytes());
    d[0x112] = version;
    d[0x118..0x120].copy_from_slice(&PROGRAM.to_le_bytes());
    for (at, v) in [(0x180, 0x400), (0x1A0, 5), (0x1A4, 11), (0x1A8, 1), (0x1B0, 16), (0x1B4, 32), (0x1B8, 2)] {
        put32(&mut d, at, v);
    }
    d[0xA00..0xC00].fill(0);
    for (i, (name, at, len)) in [(".code", 0, 0x700), ("banner", 0x800, 0x300), ("icon", 0xC00, 0x600)].into_iter().enumerate() {
        let e = 0xA00 + i * 16;
        d[e..e + name.len()].copy_from_slice(name.as_bytes());
        put32(&mut d, e + 8, at);
        put32(&mut d, e + 12, len);
    }
    for (at, a, b) in [(0x160, 0x200, 0x600), (0x1C0, 0xA00, 0xC00), (0x1E0, 0x2000, 0x2400)] {
        let h = Sha256::digest(&d[a..b]);
        d[at..at + 32].copy_from_slice(&h);
    }
    d[0x18F] = 4;
    d
}

/// Chiffre comme la console, sans passer par `Ncch` : les zones sont écrites à la main.
fn encrypt(plain: &[u8], method: u8, seed: bool) -> Vec<u8> {
    let k = keys();
    let mut d = plain.to_vec();
    d[0x18B] = method;
    d[0x18F] = if seed { 0x20 } else { 0 };
    let y: Key = d[..16].try_into().unwrap();
    let y2: Key = if seed { Sha256::digest([y, SEED].concat())[..16].try_into().unwrap() } else { y };
    let first = k.normal("2C", y).unwrap();
    let second = k.normal(["2C", "25", "1B"][method.min(2) as usize], y2).unwrap();
    let version = d[0x112];
    for (zone, base, ranges) in [
        (1u8, 0x200usize, vec![(0x200usize, 0xA00usize, first)]),
        (2, 0xA00, vec![(0xA00, 0xC00, first), (0xC00, 0x1400, second), (0x1400, 0x2000, first)]),
        (3, 0x2000, vec![(0x2000, 0x6000, second)]),
    ] {
        let mut iv = [0u8; 16];
        if version == 1 {
            iv[..8].copy_from_slice(&PROGRAM.to_le_bytes());
            iv[12..].copy_from_slice(&(base as u32).to_be_bytes());
        } else {
            iv[..8].copy_from_slice(&PROGRAM.to_be_bytes());
            iv[8] = zone;
        }
        for (a, b, key) in ranges {
            let mut c = Ctr::new(&key.into(), &iv.into());
            c.seek((a - base) as u64);
            c.apply_keystream(&mut d[a..b]);
        }
    }
    d
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("revo_3ds_{name}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn game_of(i: Installed) -> PathBuf {
    match i {
        Installed::Game(p) => p,
        other => panic!("{other:?}"),
    }
}

/// La formule de la puce, réécrite avec de simples décalages.
#[test]
fn keys_are_scrambled_like_the_console() {
    let n = keys().normal("2C", [0x55; 16]).unwrap();
    let x = 0x0102030405060708090A0B0C0D0E0F10u128;
    let c = 0x00112233445566778899AABBCCDDEEFFu128;
    let y = u128::from_be_bytes([0x55; 16]);
    let sum = ((x << 2 | x >> 126) ^ y).wrapping_add(c);
    assert_eq!(u128::from_be_bytes(n), sum << 87 | sum >> 41);
}

#[test]
fn cartridges_are_decrypted_exactly() {
    let dir = temp("cci");
    let cart = |part: &[u8]| {
        let mut c = vec![0u8; 0x4000];
        c[0x100..0x104].copy_from_slice(b"NCSD");
        put32(&mut c, 0x120, 0x20);
        put32(&mut c, 0x124, 0x30);
        c.extend_from_slice(part);
        c.extend_from_slice(&[0xFF; 0x300]);
        c
    };
    for (i, (version, method, seed)) in [(0, 0, false), (2, 1, false), (2, 0x0B, true), (1, 0, false)].into_iter().enumerate() {
        let plain = plain_ncch(version);
        let src = dir.join(format!("jeu{i}.3ds"));
        fs::write(&src, cart(&encrypt(&plain, method, seed))).unwrap();
        assert_eq!(kind(&src), Kind::Encrypted);
        let out = game_of(install(&src, &dir, &dir, &keys(), &Progress::default()).unwrap());
        assert_eq!(kind(&out), Kind::Ready);
        assert!(fs::read(&out).unwrap() == cart(&plain), "cas {i}");
        let all = [(src.clone(), Kind::Encrypted), (out, Kind::Ready)];
        assert!(has_ready_copy(&src, &all) && !has_ready_copy(&dir.join("autre.3ds"), &all));
    }
    let src = dir.join("jeu1.3ds");
    let mut wrong = keys();
    wrong.named.insert("slot0x25keyx".into(), [9; 16]);
    assert!(install(&src, &dir, &dir, &wrong, &Progress::default()).unwrap_err().contains("clés"));
    assert!(install(&src, &dir, &dir, &Keys::default(), &Progress::default()).unwrap_err().contains("absentes"));
    let stopped = Progress::default();
    stopped.cancel.store(true, Ordering::Relaxed);
    assert_eq!(install(&src, &dir, &dir, &keys(), &stopped).unwrap_err(), CANCELLED);
    assert!(!fs::read_dir(&dir).unwrap().flatten().any(|e| e.path().extension().is_some_and(|x| x == "part")));
    fs::remove_dir_all(&dir).unwrap();
}

fn cia(title: u64, contents: &[(u32, &[u8])]) -> Vec<u8> {
    let k = keys();
    let enc = |key: Key, iv: Key, data: &mut [u8]| {
        let mut c = cbc::Encryptor::<aes::Aes128>::new(&key.into(), &iv.into());
        data.chunks_exact_mut(16).for_each(|b| c.encrypt_block_mut(aes::Block::from_mut_slice(b)));
    };
    let title_key = [0x5A; 16];
    let mut locked = title_key;
    let mut iv = [0u8; 16];
    iv[..8].copy_from_slice(&title.to_be_bytes());
    enc(k.normal("3D", k.named["common0"]).unwrap(), iv, &mut locked);

    let mut ticket = vec![0u8; 0x350];
    ticket[..4].copy_from_slice(&0x10004u32.to_be_bytes());
    ticket[0x1BF..0x1CF].copy_from_slice(&locked);
    ticket[0x1DC..0x1E4].copy_from_slice(&title.to_be_bytes());
    let mut tmd = vec![0u8; 0xB04 + contents.len() * 0x30];
    tmd[..4].copy_from_slice(&0x10004u32.to_be_bytes());
    tmd[0x18C..0x194].copy_from_slice(&title.to_be_bytes());
    tmd[0x1DE..0x1E0].copy_from_slice(&(contents.len() as u16).to_be_bytes());
    let mut head = vec![0u8; 0x2020];
    for (at, v) in [(0, 0x2020), (8, 0xA0), (12, ticket.len() as u32), (16, tmd.len() as u32)] {
        put32(&mut head, at, v);
    }
    let mut body = Vec::new();
    for (i, (id, data)) in contents.iter().enumerate() {
        let r = 0xB04 + i * 0x30;
        tmd[r..r + 4].copy_from_slice(&id.to_be_bytes());
        tmd[r + 5] = i as u8;
        tmd[r + 7] = 1;
        tmd[r + 8..r + 16].copy_from_slice(&(data.len() as u64).to_be_bytes());
        tmd[r + 16..r + 48].copy_from_slice(&Sha256::digest(data));
        head[0x20] |= 0x80 >> i;
        let mut iv = [0u8; 16];
        iv[1] = i as u8;
        let mut d = data.to_vec();
        enc(title_key, iv, &mut d);
        d.resize(d.len().next_multiple_of(64), 0);
        body.extend(d);
    }
    let mut out = Vec::new();
    for part in [head, vec![0; 0xA0], ticket, tmd, body] {
        out.extend(part);
        out.resize(out.len().next_multiple_of(64), 0);
    }
    out
}

#[test]
fn names_from_other_tools_are_cleaned() {
    let name = |s: &str| clean_name(Path::new(s));
    assert_eq!(name("Mon jeu Game-decrypted.cia"), "Mon jeu");
    assert_eq!(name("Mon jeu Patch-decrypted.cia"), "Mon jeu");
    assert_eq!(name("Mon jeu-decrypted.cci"), "Mon jeu");
    assert_eq!(name("Mon jeu (déchiffré).cxi"), "Mon jeu");
    assert_eq!(name("Video Game.cci"), "Video Game");
    assert_eq!(name("-decrypted.cci"), "-decrypted");
}

/// Paquets faits par makerom (dossier `CIA_DIR`), installés sans aucune clé.
#[test]
#[ignore]
fn makerom_packages_need_no_key() {
    let Some(dir) = std::env::var_os("CIA_DIR").map(PathBuf::from) else { return };
    let out = dir.join("sortie");
    let (games, titles) = (out.join("jeux"), out.join("titres"));
    let run = |f: &str| install(&dir.join(f), &games, &titles, &Keys::default(), &Progress::default());
    let game = fs::read(dir.join("game.ncch")).unwrap();
    assert_eq!(run("Jeu Game-decrypted.cia"), Ok(Installed::Game(games.join("Jeu.cxi"))));
    assert!(fs::read(games.join("Jeu.cxi")).unwrap() == game);
    assert_eq!(run("Jeu Patch-decrypted.cia"), Ok(Installed::Update));
    assert_eq!(run("Jeu DLC-decrypted.cia"), Ok(Installed::Extra));
    assert_eq!(run("Jeu Game-decrypted.cci"), Ok(Installed::Game(games.join("Jeu.cci"))));
    assert_eq!(run("Jeu-decrypted.cci"), Ok(Installed::Game(games.join("Jeu.cci"))));
}

#[test]
fn packages_are_installed_where_the_engine_looks() {
    let dir = temp("cia");
    let (games, titles) = (dir.join("jeux"), dir.join("title"));
    let plain = plain_ncch(2);
    let locked = encrypt(&plain, 1, false);
    let run = |name: &str, title: u64, contents: &[(u32, &[u8])]| {
        let src = dir.join(name);
        fs::write(&src, cia(title, contents)).unwrap();
        assert_eq!(kind(&src), Kind::Package);
        install(&src, &games, &titles, &keys(), &Progress::default()).unwrap()
    };
    let game = game_of(run("jeu.cia", PROGRAM, &[(0, &locked), (1, &locked)]));
    assert!(game.ends_with("jeu.cxi") && fs::read(&game).unwrap() == plain);
    assert_eq!(run("maj.cia", PROGRAM | 0xE << 32, &[(3, &locked)]), Installed::Update);
    assert!(fs::read(titles.join("0004000e/00123400/content/00000003.app")).unwrap() == plain);
    assert!(titles.join("0004000e/00123400/content/00000000.tmd").is_file());
    assert_eq!(run("dlc.cia", PROGRAM | 0x8C << 32, &[(0, &plain), (5, &locked)]), Installed::Extra);
    assert!(fs::read(titles.join("0004008c/00123400/content/00000000/00000005.app")).unwrap() == plain);

    // Un fichier abîmé ou coupé ne doit rien installer.
    let mut broken = cia(PROGRAM, &[(0, &plain)]);
    let n = broken.len();
    broken[n - 0x100] ^= 1;
    for (name, data) in [("abime", &broken[..]), ("coupe", &broken[..n / 2])] {
        let src = dir.join(format!("{name}.cia"));
        fs::write(&src, data).unwrap();
        assert!(install(&src, &games, &titles, &keys(), &Progress::default()).is_err());
        assert!(!games.join(format!("{name}.cxi")).exists());
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn azahar_keys_normalization_and_system_file_routing() {
    let raw = "\u{feff}# Commentaire\ngenerator = 00112233445566778899AABBCCDDEEFF # const\nslot0x2CKeyX=0102030405060708090A0B0C0D0E0F10\n";
    let mut parsed = Keys::default();
    parsed.read_text(raw);
    assert!(parsed.has_any(&["generator"]));
    let normalized = normalize_keys_for_azahar(raw);
    assert!(normalized.contains("generatorConstant=00112233445566778899AABBCCDDEEFF # const\n"));
    assert!(normalized.contains("slot0x2CKeyX=0102030405060708090A0B0C0D0E0F10\n"));

    assert_eq!(classify_system_rel("ctr-common-1-cert.bin").as_deref(), Some("sysdata/ctr-common-1-cert.bin"));
    assert_eq!(classify_system_rel("ctrcert.bin").as_deref(), Some("sysdata/ctrcert.bin"));
    assert_eq!(classify_system_rel("LocalFriendCodeSeed_A").as_deref(), Some("nand/rw/sys/LocalFriendCodeSeed_B"));
    assert_eq!(classify_system_rel("localseed").as_deref(), Some("nand/rw/sys/LocalFriendCodeSeed_B"));
    assert_eq!(classify_system_rel("movable.sed").as_deref(), Some("nand/private/movable.sed"));
    assert_eq!(classify_system_rel("SecureInfo_B").as_deref(), Some("nand/rw/sys/SecureInfo_A"));
    assert_eq!(
        classify_system_rel("localfriends").as_deref(),
        Some("nand/data/00000000000000000000000000000000/sysdata/00010032/00000000")
    );
    assert_eq!(classify_system_rel("0004013000003802.ips").as_deref(), Some("luma/sysmodules/0004013000003802.ips"));
    assert!(!keys_ready_in_text(TEXT));
    assert!(keys_ready_in_text(&format!("{TEXT}slot0x18KeyX=04040404040404040404040404040404\n")));
}

#[test]
fn acnl_title_id_detection_covers_new_leaf_and_welcome_amiibo() {
    let dir = temp("acnl_id");
    // 1) .cxi (NCCH) Animal Crossing: New Leaf EUR
    let mut cxi = plain_ncch(2);
    let ac_eur: u64 = 0x0004_0000_0008_6400;
    cxi[0x118..0x120].copy_from_slice(&ac_eur.to_le_bytes());
    let cxi_path = dir.join("Village.cxi");
    fs::write(&cxi_path, &cxi).unwrap();
    assert_eq!(title_id(&cxi_path), Some(ac_eur));
    assert!(is_acnl_title_id(ac_eur));

    // 2) .cci (NCSD) Welcome amiibo EUR dans la partition 0
    let mut ncsd_part = plain_ncch(2);
    let wa_eur: u64 = 0x0004_0000_0019_8F00;
    ncsd_part[0x118..0x120].copy_from_slice(&wa_eur.to_le_bytes());
    let mut cci = vec![0u8; 0x4000];
    cci[0x100..0x104].copy_from_slice(b"NCSD");
    put32(&mut cci, 0x120, 0x20);
    put32(&mut cci, 0x124, 0x30);
    cci.extend_from_slice(&ncsd_part);
    let cci_path = dir.join("Game.cci");
    fs::write(&cci_path, cci).unwrap();
    assert_eq!(title_id(&cci_path), Some(wa_eur));
    assert!(is_acnl_title_id(wa_eur));

    // 3) .cia Welcome amiibo USA
    let wa_usa: u64 = 0x0004_0000_0019_8E00;
    let cia_path = dir.join("WA.cia");
    fs::write(&cia_path, cia(wa_usa, &[(0, &cxi)])).unwrap();
    assert_eq!(title_id(&cia_path), Some(wa_usa));
    assert!(is_acnl_title_id(wa_usa));

    // 4) Un autre jeu ne déclenche pas l'Easter Egg
    let other_path = dir.join("Other.cxi");
    fs::write(&other_path, plain_ncch(2)).unwrap();
    let other_id = title_id(&other_path).unwrap();
    assert_eq!(other_id, PROGRAM);
    assert!(!is_acnl_title_id(other_id));

    fs::remove_dir_all(&dir).unwrap();
}

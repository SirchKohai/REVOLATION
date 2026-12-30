"""Câble link : deux consoles (deux processus) échangent 128 octets, en local puis par Internet.
Usage : python tools/test_link.py [local|online|tard|seul|coupe]"""
import os, pathlib, re, subprocess, sys, tempfile, time

def rom(master):
    r=bytearray(0x8000)
    r[0x100:0x104]=b'\x00\xC3\x50\x01'
    r[0x134:0x13C]=b'LINKTST'+(b'M' if master else b'S')
    c=bytearray()
    L={};fix=[]
    def b(*x): c.extend(x)
    def lab(n): L[n]=len(c)
    def jr(op,n): c.extend([op,0]); fix.append((len(c)-1,n))
    b(0xF3)                    # di
    b(0x0E,0x00)               # ld c,0   compteur n
    b(0x21,0x00,0xC0)          # ld hl,C000
    b(0xAF,0xEA,0x00,0xD0)     # D000 = 0 (la RAM démarre avec n'importe quoi)
    lab('loop')
    if master:
        # delai ~ 2 ms
        b(0x11,0x00,0x02); lab('d'); b(0x1B,0x7A,0xB3); jr(0x20,'d')
        b(0x79,0xE0,0x01)      # ld a,c ; ldh (01),a
        b(0x3E,0x81,0xE0,0x02)
    else:
        b(0x79,0xEE,0x5A,0xE0,0x01) # a=c^5A
        b(0x3E,0x80,0xE0,0x02)
    lab('w'); b(0xF0,0x02,0xCB,0x7F); jr(0x20,'w')
    b(0xF0,0x01)               # a=SB
    if master:
        b(0xFE,0xFF); jr(0x28,'loop') # FF => cable absent, recommencer
    b(0x22)                    # ld (hl+),a
    b(0x0C)                    # inc c
    b(0x79,0xEA,0x00,0xD0)     # D000 = n
    b(0xFE,0x80); jr(0x20,'loop')
    lab('end'); jr(0x18,'end')
    for p,n in fix: c[p]=(L[n]-(p+1))&0xFF
    r[0x150:0x150+len(c)]=c
    x=0
    for i in range(0x134,0x14D): x=(x-r[i]-1)&0xFF
    r[0x14D]=x
    return bytes(r)


R = pathlib.Path(__file__).resolve().parent.parent
if subprocess.call([sys.executable, str(R / "tools/build.py"), "test", "--no-run"], stderr=subprocess.DEVNULL):
    sys.exit("compilation impossible")
exe = max((R / "native/target/release").rglob("revolation-*.exe"), key=lambda p: p.stat().st_mtime)


def start(d, role, name, secs, **env):
    e = dict(os.environ, LINK_DLL=str(R / "cores/gambatte_libretro.dll"), LINK_ROM=str(d / name), LINK_ROLE=role,
             LINK_SECS=str(secs), **env)
    return subprocess.Popen([str(exe), "link_process", "--ignored", "--nocapture"], env=e, text=True,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf8")


def code_of(p):
    for line in p.stdout:
        if m := re.search(r"CODE (\d{4})", line):
            return m[1]


def lines(out):
    return [l for l in out.splitlines() if re.match(r"CONNECTE|FIN|FERMETURE|thread|test result", l)]


ok = True
with tempfile.TemporaryDirectory() as t:
    d = pathlib.Path(t)
    (d / "m.gb").write_bytes(rom(True)), (d / "s.gb").write_bytes(rom(False))
    for mode in sys.argv[1:] or ["local", "online", "tard", "seul", "coupe"]:
        extra = {"LINK_ONLINE_ONLY": "1"} if mode == "online" else {}
        print("==", mode, flush=True)
        # « seul » : l'hôte joue sans que personne ne vienne ; « tard » : l'invité arrive après 6 s.
        host = start(d, "host", "m.gb", {"seul": 8, "coupe": 16}.get(mode, 60))
        code = code_of(host)
        if mode == "seul":
            out = host.communicate()[0]
            print("\n".join(lines(out)))
            ok &= "etat=Hosting" in out
            continue
        if mode == "tard":
            time.sleep(6)
        guest = start(d, "guest", "s.gb", 60, LINK_CODE=code, **extra)
        if mode == "coupe":  # l'ami disparaît brutalement en plein échange
            for line in guest.stdout:
                if line.startswith("CONNECTE"):
                    break
            time.sleep(0.3), guest.kill()
            out = host.communicate()[0]
            print("\n".join(lines(out)))
            ok &= "etat=Connected" not in out and "FERMETURE" in out
            continue
        g, h = guest.communicate()[0], host.communicate()[0]
        print("maître :", *lines(h), sep="\n  "), print("esclave :", *lines(g), sep="\n  ")
        want = {"m": [i ^ 0x5A for i in range(128)], "s": list(range(128))}
        got = {k: re.search(r"RECU (\[.*?\])", o) for k, o in (("m", h), ("s", g))}
        same = all(got[k] and eval(got[k][1]) == want[k] for k in want)
        print("données exactes" if same else "DONNÉES FAUSSES")
        ok &= same
sys.exit(not ok)

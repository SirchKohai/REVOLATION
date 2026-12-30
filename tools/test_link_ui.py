"""Câble link dans la vraie interface : un ami simulé crée le lobby, l'application tape le code et joue.
Usage : python tools/test_link_ui.py <dossier> (après `build.py build --features uitest` et `build.py test --no-run`)"""
import os, pathlib, re, subprocess, sys
src = (pathlib.Path(__file__).parent / "test_link.py").read_text(encoding="utf8").split("\nif subprocess.call")[0]
ns = {"__file__": __file__}
exec(src, ns)
R, box = pathlib.Path(__file__).resolve().parent.parent, pathlib.Path(sys.argv[1]).resolve()
work = box.parent / "link_ui"
work.mkdir(exist_ok=True)
(work / "m.gb").write_bytes(ns["rom"](True))
exe = max((R / "native/target/release").rglob("revolation-*.exe"), key=lambda p: p.stat().st_mtime)
env = dict(os.environ, LINK_DLL=str(R / "cores/gambatte_libretro.dll"), LINK_ROM=str(work / "m.gb"), LINK_ROLE="host", LINK_SECS="35", LINK_STAY="1")
friend = subprocess.Popen([str(exe), "link_process", "--ignored", "--nocapture"], env=env, text=True, encoding="utf8",
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
code = next(m[1] for l in friend.stdout if (m := re.search(r"CODE (\d{4})", l)))
rom = R / "ROMS/Nintendo/Game Boy/ZZ Test Link.gb"
rom.write_bytes(ns["rom"](False))  # copié dans le bac à sable par ui_test.py
try:
    script = work / "s.txt"
    script.write_text("\n".join(f"""wait 5
click 640 480
wait 2
click 345 220
wait 5
state jeu
key Escape
wait 0.5
click 823 164
wait 0.4
shot 1_link.png
click 777 247
wait 0.4
shot 2_code.png
text {code}
wait 3
shot 3_connecte.png
state connecte
key Escape
wait 6
state en_jeu
key Escape
wait 1
state pause_active
wait 1
state pause_active2
key Escape
wait 0.3
shot 4_jeu.png
wait 18
state ami_parti
shot 5_parti.png""".splitlines()), encoding="utf8")
    subprocess.run([sys.executable, "-X", "utf8", str(R / "tools/ui_test.py"), str(box), str(script)])
finally:
    rom.unlink()
print("ami :", *[l for l in friend.communicate(timeout=60)[0].splitlines() if re.match("CONN|FIN|FERM", l)], sep="\n  ")

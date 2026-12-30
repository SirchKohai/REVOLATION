"""Pilote l'interface dans un bac à sable (aucun identifiant, aucun réglage réel touché) et prend des captures.
Usage : python tools/ui_test.py <dossier> <script.txt> [cle=valeur ...] [--pad] [--keep]
Script, une action par ligne : wait s | click x y | move x y | key Escape | text abc | pad South | drop fichier
                               shot nom.png | state étiquette"""
import json, os, pathlib, shutil, subprocess, sys
R = pathlib.Path(__file__).resolve().parent.parent
box, script = pathlib.Path(sys.argv[1]).resolve(), pathlib.Path(sys.argv[2]).resolve()
opts = [a for a in sys.argv[3:] if not a.startswith("--")]
if "--keep" not in sys.argv:
    if (box / "cores").exists():
        os.rmdir(box / "cores")  # jonction : ne supprime que le lien
    shutil.rmtree(box, ignore_errors=True)
    (box / "Parametres").mkdir(parents=True)
    subprocess.run(["cmd", "/c", "mklink", "/J", str(box / "cores"), str(R / "cores")], check=True, stdout=subprocess.DEVNULL)
    for d in ("ROMS", "Themes", "covers"):
        if (R / d).exists():
            shutil.copytree(R / d, box / d)
    cfg = {"format": 6, "screen": "window", "volume": 0.0, "bgm_volume": 0.0, "ui_sfx_volume": 0.0, "theme": "classic", "player_name": "Joueur"}
    cfg.update((k, json.loads(v)) for k, v in (o.split("=", 1) for o in opts))
    (box / "Parametres/settings_native.json").write_text(json.dumps(cfg), encoding="utf8")
(box / "etat.txt").unlink(missing_ok=True)
out = []
for l in script.read_text(encoding="utf8").splitlines():
    out.append(f"shot {box / l[5:]}" if l.startswith("shot ") else l)
(box / "script.txt").write_text("\n".join(out), encoding="utf8")
env = dict(os.environ, REVO_ROOT=str(box), REVO_SCRIPT=str(box / "script.txt"))
if "--pad" in sys.argv:
    env["REVO_PAD"] = "1"
exe = R / "native/target/release/revolation.exe"  # compilé avec `--features uitest`
rc = subprocess.run([str(exe)], env=env, timeout=600).returncode
print("code", rc)
if (box / "etat.txt").exists():
    print((box / "etat.txt").read_text(encoding="utf8"))

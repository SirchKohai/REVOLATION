"""Fait tourner un programme dans un moteur, sans interface.
Usage : python tools/test_core.py <console> <moteur> <fichier> <préfixe image> [option=valeur ...] [hold=bits]"""
import os, pathlib, subprocess, sys
R = pathlib.Path(__file__).resolve().parent.parent
con, dll, rom, out = sys.argv[1:5]
opts = [a for a in sys.argv[5:] if not a.startswith("hold=")]
env = dict(os.environ, CORE_ROM=str(pathlib.Path(rom).resolve()), CORE_CONSOLE=con, CORE_DLL=dll,
           CORE_OUT=str(pathlib.Path(out).resolve()), CORE_OPTS=";".join(opts),
           CORE_HOLD=next((a[5:] for a in sys.argv[5:] if a.startswith("hold=")), "0"))
sys.exit(subprocess.call([sys.executable, str(R / "tools/build.py"), "test", "runs_rom", "--", "--ignored", "--nocapture"], env=env))

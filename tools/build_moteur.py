"""Compile le moteur maison (Windows) et le dépose dans cores/. Usage : build_moteur.py [test|run ...]"""
import os, subprocess, sys, shutil, pathlib
R = pathlib.Path(__file__).resolve().parent.parent
home = pathlib.Path.home()
tc = home / ".rustup/toolchains/stable-x86_64-pc-windows-gnu/lib/rustlib/x86_64-pc-windows-gnu/bin"
target = R / "native/target-moteur"
env = dict(os.environ, CARGO_TARGET_DIR=str(target))
env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join([
    f"-Clinker={tc / 'rust-lld.exe'}", "-Clinker-flavor=ld.lld",
    "-Clink-arg=--allow-multiple-definition", f"-Cdlltool={R / 'tools/dlltool.cmd'}"])
args = sys.argv[1:] or ["build"]
cmd = [str(home / ".cargo/bin/cargo.exe"), "+stable-x86_64-pc-windows-gnu", args[0], "--release", *args[1:]]
rc = subprocess.call(cmd, cwd=R / "native/moteur", env=env)
if rc == 0 and args == ["build"]:
    out = R / "cores/revolation_libretro.dll"
    shutil.copy2(target / "release/revolation_libretro.dll", out)
    print("OK ->", out)
sys.exit(rc)

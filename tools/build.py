"""Compile REVOLATION sous Windows sans MSVC ni MinGW (rust-lld + dlltool Python)."""
import os, subprocess, sys, shutil, pathlib
R = pathlib.Path(__file__).resolve().parent.parent
home = pathlib.Path.home()
tc = home / ".rustup/toolchains/stable-x86_64-pc-windows-gnu/lib/rustlib/x86_64-pc-windows-gnu/bin"
target = R / "native/target"
env = dict(os.environ, CARGO_TARGET_DIR=str(target))
env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join([
    f"-Clinker={tc / 'rust-lld.exe'}", "-Clinker-flavor=ld.lld",
    "-Clink-arg=--allow-multiple-definition", f"-Cdlltool={R / 'tools/dlltool.cmd'}"])
args = sys.argv[1:] or ["build"]
cut = args.index("--") if "--" in args else len(args)
cmd = [str(home / ".cargo/bin/cargo.exe"), "+stable-x86_64-pc-windows-gnu", *args[:cut],
       *(["--bin", "revolation"] if args[0] in ("build", "test") else []), "--release", *args[cut:]]
rc = subprocess.call(cmd, cwd=R / "native", env=env)
if rc == 0 and args[0] == "build" and "uitest" not in args:
    out = R / "REVOLATION.exe"
    shutil.copy2(target / "release/revolation.exe", out)
    print("OK ->", out)
sys.exit(rc)

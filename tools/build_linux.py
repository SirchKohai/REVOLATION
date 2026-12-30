"""Compile la version Linux (x86_64) depuis Windows avec zig comme compilateur, puis crée REVOLATION-linux.tar.gz.
glibc 2.28 visée : marche sur toutes les distributions récentes. Usage : python tools/build_linux.py [--uitest] [--no-pack]
Prérequis : pip install ziglang ; rustup target add x86_64-unknown-linux-gnu"""
import io, lzma, os, pathlib, shutil, subprocess, sys, tarfile, time, urllib.request
R = pathlib.Path(__file__).resolve().parent.parent
T = "x86_64-unknown-linux-gnu"
SYS = R / "packaging/linux-sysroot"
MIRROR = "https://snapshot.debian.org/archive/debian/20220801T000000Z/pool/main/"
DEBS = ["a/alsa-lib/libasound2_1.2.4-1.1_amd64.deb", "a/alsa-lib/libasound2-dev_1.2.4-1.1_amd64.deb",
        "s/systemd/libudev1_247.3-7_amd64.deb", "s/systemd/libudev-dev_247.3-7_amd64.deb"]

def sysroot():
    """Seules libasound et libudev sont nécessaires à l'édition de liens."""
    if (SYS / "libudev.so").exists():
        return
    SYS.mkdir(parents=True, exist_ok=True)
    for deb in DEBS:
        raw, pos = urllib.request.urlopen(MIRROR + deb, timeout=120).read(), 8
        while pos < len(raw):
            name, size = raw[pos:pos + 16].decode().strip(), int(raw[pos + 48:pos + 58])
            if name.startswith("data.tar"):
                with tarfile.open(fileobj=io.BytesIO(lzma.decompress(raw[pos + 60:pos + 60 + size]))) as t:
                    for m in t:
                        base = m.name.rsplit("/", 1)[-1]
                        for lib in ("libasound", "libudev"):
                            if m.isfile() and base.startswith(lib + ".so."):
                                (SYS / (lib + ".so")).write_bytes(t.extractfile(m).read())
            pos += 60 + size + size % 2

def build(uitest):
    wrap = R / "packaging/linux-tools"
    wrap.mkdir(parents=True, exist_ok=True)
    for name, mode in (("cc", "cc"), ("cxx", "c++"), ("ar", "ar"), ("pkg", "pkg")):
        (wrap / f"{name}.cmd").write_text(f'@"{sys.executable}" "{R / 'tools/zigwrap.py'}" {mode} %*\n')
    env = dict(os.environ, CARGO_TARGET_DIR=str(R / "native/target-linux"), PKG_CONFIG=str(wrap / "pkg.cmd"),
               PKG_CONFIG_ALLOW_CROSS="1", CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=str(wrap / "cc.cmd"),
               CC_x86_64_unknown_linux_gnu=str(wrap / "cc.cmd"), CXX_x86_64_unknown_linux_gnu=str(wrap / "cxx.cmd"),
               AR_x86_64_unknown_linux_gnu=str(wrap / "ar.cmd"))
    cargo = [str(pathlib.Path.home() / ".cargo/bin/cargo.exe"), "+stable-x86_64-pc-windows-msvc", "build", "--release"]
    subprocess.run([*cargo, "--lib", "--target", T], cwd=R / "native/moteur", env=env, check=True)
    shutil.copy2(R / f"native/target-linux/{T}/release/librevolation_libretro.so", R / "packaging/cores/linux/revolation_libretro.so")
    subprocess.run([*cargo, "--bin", "revolation", "--target", T, *(["--features", "uitest"] if uitest else [])],
                   cwd=R / "native", env=env, check=True)
    return R / f"native/target-linux/{T}/release/revolation"

def pack(exe):
    sys.path.insert(0, str(R / "tools"))
    from pack_data import OUT, files
    dest = OUT / "REVOLATION-linux.tar.gz"
    desktop = ("[Desktop Entry]\nType=Application\nName=REVOLATION\nComment=Émulateur multi-consoles\nExec=sh -c 'cd \"$(dirname \"%k\")\" && "
               "./REVOLATION'\nIcon=applications-games\nTerminal=false\nCategories=Game;Emulator;\n")
    with tarfile.open(dest, "w:gz", compresslevel=6) as t:
        def add(name, data, mode=0o644):
            i = tarfile.TarInfo("REVOLATION/" + name)
            i.size, i.mode, i.mtime = len(data), mode, int(time.time())
            t.addfile(i, io.BytesIO(data))
        add("REVOLATION", exe.read_bytes(), 0o755)
        add("REVOLATION.desktop", desktop.encode(), 0o755)
        for f in sorted((R / "packaging/cores/linux").glob("*.so")):
            add("cores/" + f.name, f.read_bytes(), 0o755)
        for name, data in files():
            add(name, data)
    print("OK ->", dest, dest.stat().st_size >> 20, "Mo")

if __name__ == "__main__":
    sysroot()
    exe = build("--uitest" in sys.argv)
    if "--no-pack" not in sys.argv:
        pack(exe)

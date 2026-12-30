"""Fait passer zig pour cc / c++ / ar, et répond à la place de pkg-config (voir build_linux.py)."""
import os, pathlib, re, subprocess, sys, tempfile
mode, args = sys.argv[1], sys.argv[2:]
if mode == "pkg":
    libs = {"alsa": "asound", "libudev": "udev"}
    want = [libs[a] for a in args if a in libs]
    if "--version" in args:
        print("0.29")
    elif not want:
        sys.exit(1)
    elif "--modversion" in args:
        print("247")
    else:
        root = (pathlib.Path(__file__).resolve().parent.parent / "packaging/linux-sysroot").as_posix()
        print("-L" + root.replace(" ", "\\ "), *("-l" + w for w in want))
    sys.exit()
# Rust écrit ses fichiers de réponse à la façon Unix ; zig les lit à la façon Windows (guillemets).
full = []
for a in args:
    if a.startswith("@"):
        text = pathlib.Path(a[1:]).read_text("utf8")
        full += [re.sub(r"\\(.)", r"\1", l) for l in text.splitlines() if l]
    else:
        full.append(a)
args = full
if mode != "ar":
    args = ["-target", "x86_64-linux-gnu.2.28"] + ([] if "-c" in args else ["-Wl,--allow-shlib-undefined"]) + ["-lunwind" if a == "-lgcc_s" else a for a in args if not a.startswith("--target=")]
if sum(map(len, args)) > 20000:
    fd, rsp = tempfile.mkstemp(suffix=".rsp")
    with os.fdopen(fd, "w", encoding="utf8") as f:
        f.write("\n".join('"' + a.replace("\\", "/") + '"' for a in args))
    args = ["@" + rsp]
sys.exit(subprocess.call([sys.executable, "-m", "ziglang", mode, *args]))

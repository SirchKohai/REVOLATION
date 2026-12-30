"""Construit REVOLATION.apk sans Gradle : Rust (NDK) + javac + d8 + aapt2 + zipalign + apksigner.
Usage : python tools/build_android.py [--rust-only]"""
import os, pathlib, secrets, shutil, subprocess, sys, zipfile
R = pathlib.Path(__file__).resolve().parent.parent
SDK = pathlib.Path(os.environ.get("ANDROID_HOME") or pathlib.Path(os.environ["LOCALAPPDATA"]) / "Android/Sdk")
latest = lambda d: max(d.iterdir(), key=lambda p: [int(x) for x in p.name.split(".") if x.isdigit()])
BT = SDK / "build-tools/35.0.0"
BT = BT if BT.exists() else latest(SDK / "build-tools")
JAR = SDK / "platforms/android-34/android.jar"
LLVM = latest(SDK / "ndk") / "toolchains/llvm/prebuilt/windows-x86_64"
ABIS = {"arm64-v8a": "aarch64-linux-android", "x86_64": "x86_64-linux-android"}
MIN = 26
OUT, SRC = R / "packaging/build-android", R / "android"

def run(*cmd, **kw):
    subprocess.run([str(c) for c in cmd], check=True, **kw)

def build_rust():
    cargo = pathlib.Path.home() / ".cargo/bin/cargo.exe"
    for abi, triple in ABIS.items():
        clang = LLVM / f"bin/{triple}{MIN}-clang"
        up, low = triple.upper().replace("-", "_"), triple.replace("-", "_")
        env = dict(os.environ, CARGO_TARGET_DIR=str(R / "native/target-android"))
        env[f"CARGO_TARGET_{up}_LINKER"] = f"{clang}.cmd"
        # Pages de 16 Ko : exigé par les téléphones récents.
        env[f"CARGO_TARGET_{up}_RUSTFLAGS"] = " ".join(
            f"-Clink-arg={a}" for a in ("-Wl,-z,max-page-size=16384", "-lc++_static", "-lc++abi", "-Wl,-z,defs"))
        env[f"CC_{low}"], env[f"CXX_{low}"] = f"{clang}.cmd", f"{clang}++.cmd"
        env[f"AR_{low}"] = str(LLVM / "bin/llvm-ar.exe")
        run(cargo, "+stable-x86_64-pc-windows-msvc", "build", "--release", "--lib", "--target", triple, cwd=R / "native", env=env)
        run(cargo, "+stable-x86_64-pc-windows-msvc", "build", "--release", "--lib", "--target", triple, cwd=R / "native/moteur", env=env)
        so = "librevolation_libretro.so"
        shutil.copy2(R / f"native/target-android/{triple}/release/{so}", R / "packaging/cores" / abi / so)

def data_zip(dest):
    """Jeux, musiques, thèmes, jaquettes et réglages tels qu'ils sont dans le dossier."""
    sys.path.insert(0, str(R / "tools"))
    from pack_data import files
    with zipfile.ZipFile(dest, "w", zipfile.ZIP_DEFLATED) as z:
        for name, data in files():
            z.writestr(name, data)

def keystore():
    ks, pw = SRC / "revolation.keystore", SRC / "revolation.keystore.pass"
    if not ks.exists():
        pw.write_text(secrets.token_hex(24))
        run("keytool", "-genkeypair", "-keystore", ks, "-alias", "revolation", "-keyalg", "RSA", "-keysize", "3072",
            "-validity", "10000", "-storetype", "PKCS12", "-storepass:file", pw, "-dname", "CN=REVOLATION")
    return ks, pw

def main():
    build_rust()
    if "--rust-only" in sys.argv:
        return
    shutil.rmtree(OUT, ignore_errors=True)
    for d in ("classes", "dex", "assets", "res/mipmap-xxxhdpi", "res/drawable-xhdpi"):
        (OUT / d).mkdir(parents=True)
    from PIL import Image
    logo = Image.open(R / "native/assets/logo.png").convert("RGBA")
    logo.thumbnail((192, 192), Image.LANCZOS)
    icon = Image.new("RGBA", (192, 192)); icon.paste(logo, ((192 - logo.width) // 2, (192 - logo.height) // 2))
    icon.save(OUT / "res/mipmap-xxxhdpi/icon.png")
    banner = Image.new("RGBA", (320, 180), (10, 12, 18, 255))
    logo.thumbnail((150, 150), Image.LANCZOS)
    banner.alpha_composite(logo, ((320 - logo.width) // 2, (180 - logo.height) // 2))
    banner.save(OUT / "res/drawable-xhdpi/banner.png")
    data_zip(OUT / "assets/data.zip")
    run("javac", "--release", "11", "-encoding", "UTF-8", "-cp", JAR, "-d", OUT / "classes", *SRC.rglob("*.java"))
    java = shutil.which("java")
    run(java, "-cp", BT / "lib/d8.jar", "com.android.tools.r8.D8", "--release", "--lib", JAR, "--min-api", MIN,
        "--output", OUT / "dex", *(OUT / "classes").rglob("*.class"))
    run(BT / "aapt2.exe", "compile", "--dir", OUT / "res", "-o", OUT / "res.zip")
    apk = OUT / "base.apk"
    run(BT / "aapt2.exe", "link", "-I", JAR, "--manifest", SRC / "AndroidManifest.xml", "-A", OUT / "assets",
        "-0", "zip", "-o", apk, OUT / "res.zip")
    with zipfile.ZipFile(apk, "a", zipfile.ZIP_DEFLATED) as z:
        z.write(OUT / "dex/classes.dex", "classes.dex")
        for abi, triple in ABIS.items():
            z.write(R / f"native/target-android/{triple}/release/librevolation_app.so", f"lib/{abi}/librevolation_app.so")
            for core in sorted((R / "packaging/cores" / abi).glob("lib*_libretro.so")):
                z.write(core, f"lib/{abi}/{core.name}")
    run(BT / "zipalign.exe", "-f", "-p", "4", apk, OUT / "aligned.apk")
    ks, pw = keystore()
    from pack_data import OUT as final
    dest = final / "REVOLATION.apk"
    run(java, "-jar", BT / "lib/apksigner.jar", "sign", "--ks", ks, "--ks-pass", f"file:{pw}", "--min-sdk-version", MIN,
        "--v4-signing-enabled", "false", "--out", dest, OUT / "aligned.apk")
    run(java, "-jar", BT / "lib/apksigner.jar", "verify", dest)
    print("OK ->", dest, dest.stat().st_size >> 20, "Mo")

main()

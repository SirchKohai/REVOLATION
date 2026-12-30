"""Passerelle dlltool (GNU) -> llvm-dlltool de zig, pour compiler les crates `windows` (raw-dylib)
avec la chaine Rust x86_64-pc-windows-gnu sans MinGW complet (le dlltool fourni exige `as`)."""
import subprocess, sys
a, out, i = sys.argv[1:], [], 0
while i < len(a):
    x = a[i]
    if x in ("-d", "-D", "-l", "-m"):
        out += [x, a[i + 1]]; i += 2; continue
    if x == "--temp-prefix":
        i += 2; continue
    if x in ("-f", "--64", "--no-leading-underscore", "-k"):
        i += 1; continue
    out.append(x); i += 1
sys.exit(subprocess.call([sys.executable, "-m", "ziglang", "dlltool"] + out))

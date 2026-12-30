"""Fabrique le thème « Chaînes » (Themes/chaines + Themes/Chaines.revotheme).
Tout est original : la musique et les sons sont synthétisés ici, le fond est dessiné ici.
Usage : python tools/make_theme_chaines.py [capture.png]   (capture = image d'aperçu)"""
import json, pathlib, subprocess, sys, zipfile
import numpy as np
from PIL import Image

R = pathlib.Path(__file__).resolve().parent.parent
D = R / "Themes/chaines"
D.mkdir(parents=True, exist_ok=True)
SR = 44100


def ogg(name, x, q):
    pcm = (np.clip(x, -1, 1) * 32767).astype("<i2").tobytes()
    subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "s16le", "-ar", str(SR), "-ac", "2", "-i", "-",
                    "-c:a", "libvorbis", "-q:a", str(q), str(D / name)], input=pcm, check=True)


def hz(midi):
    return 440 * 2 ** ((midi - 69) / 12)


def pluck(midi, dur, amp):
    """Lame de vibraphone douce : fondamentale et deux partiels qui s'éteignent."""
    t = np.arange(int(dur * SR)) / SR
    f = hz(midi)
    y = np.sin(2 * np.pi * f * t) * np.exp(-t * 2.6)
    y += 0.28 * np.sin(2 * np.pi * 4 * f * t) * np.exp(-t * 9) + 0.12 * np.sin(2 * np.pi * 2 * f * t) * np.exp(-t * 5)
    return amp * y * np.minimum(1, t / 0.004) * np.minimum(1, (dur - t) / 0.05)


def pad(notes, dur, amp):
    t = np.arange(int(dur * SR)) / SR
    y = sum(np.sin(2 * np.pi * hz(n) * d * t + p) for n in notes for d, p in ((0.998, 0.0), (1.002, 1.3)))
    return amp * y / len(notes) * np.sin(np.pi * np.minimum(t / dur, 1)) ** 0.7


def music():
    beat = 60 / 84
    # Huit mesures d'accords, jouées trois fois avec une mélodie qui s'étoffe.
    chords = [(53, 57, 60, 64), (52, 55, 59, 62), (50, 53, 57, 60), (55, 59, 62, 65),
              (57, 60, 64, 67), (53, 57, 60, 67), (50, 57, 60, 65), (55, 60, 62, 65)]
    tune = [(0, 76), (1.5, 79), (3, 72), (4.5, 74), (6, 71), (8, 77), (9.5, 74), (11, 69), (12.5, 71), (14, 74),
            (16, 72), (17.5, 76), (19, 79), (20.5, 77), (22, 72), (24, 74), (25.5, 72), (27, 69), (28.5, 71), (30, 67)]
    total = int(96 * beat * SR)
    out = np.zeros((total, 2))

    def put(at, y, pan):
        i = (int(at * beat * SR) + np.arange(len(y))) % total  # la fin déborde sur le début : boucle sans couture
        out[i, 0] += y * np.cos(pan * np.pi / 2)
        out[i, 1] += y * np.sin(pan * np.pi / 2)

    rng = np.random.default_rng(7)
    for rep in range(3):
        for bar, ch in enumerate(chords):
            at = rep * 32 + bar * 4
            put(at, pad([n + 12 for n in ch], 4.6 * beat, 0.10), 0.5)
            put(at, pluck(ch[0] - 12, 2.6, 0.26), 0.5)
            put(at + 2.5, pluck(ch[0] - 12, 1.6, 0.16), 0.5)
            for k, off in enumerate((0.5, 1, 1.5, 2.5, 3, 3.5)):
                put(at + off, pluck(ch[(k * 2 + bar) % 4] + 12, 1.6, 0.075), 0.25 + 0.5 * (k % 2))
            if rep:
                for b in range(4):  # balai très léger
                    t = np.arange(int(0.07 * SR)) / SR
                    put(at + b + 0.5, 0.018 * rng.normal(size=len(t)) * np.exp(-t * 60), 0.6)
        for off, n in tune if rep != 1 else [(o + 0.5, n - 5 if i % 3 == 0 else n) for i, (o, n) in enumerate(tune[::2] + tune[1::2]) if i % 2 == 0]:
            put(rep * 32 + off, pluck(n, 2.4, 0.17), 0.42)
    # Écho et petite salle, eux aussi circulaires.
    wet = sum(np.roll(out[:, ::-1] if k % 2 else out, int(beat * 0.75 * SR * k), axis=0) * 0.3 ** k for k in (1, 2, 3))
    out = out + 0.7 * wet
    return out / np.abs(out).max() * 0.7


def blip(notes, step, amp):
    y = np.zeros(int((step * len(notes) + 0.3) * SR))
    for k, n in enumerate(notes):
        p = pluck(n, 0.28, amp)
        i = int(k * step * SR)
        y[i:i + len(p)] += p
    return np.stack([y, y], 1)


def background():
    w, h = 1920, 1080
    y, x = np.mgrid[0:h, 0:w] / np.array([h, w]).reshape(2, 1, 1)
    top, bottom = np.array([246, 249, 252]), np.array([221, 229, 238])
    img = top + (bottom - top) * y[..., None]
    for k, amp in ((0.0, 5.0), (0.21, 4.0), (0.47, 3.0)):  # grandes courbes à peine visibles
        edge = 0.32 + k + 0.09 * np.sin(2 * np.pi * (x * 0.8 + k * 1.7))
        img -= (amp / (1 + np.exp(-(y - edge) * 260)))[..., None] * np.array([1.2, 0.7, 0.3])
    img -= ((np.arange(h) // 3) % 2)[:, None, None] * 1.4
    Image.fromarray(np.clip(img, 0, 255).astype("uint8")).save(D / "fond.jpg", quality=92)


background()
ogg("musique.ogg", music(), 4)
ogg("survol.ogg", blip([88], 0.05, 0.35), 4)
ogg("valider.ogg", blip([79, 86], 0.07, 0.45), 4)
if len(sys.argv) > 1:
    Image.open(sys.argv[1]).convert("RGB").resize((960, 540), Image.LANCZOS).save(D / "apercu.jpg", quality=88)
(D / "theme.json").write_text(json.dumps({
    "name": "Chaînes", "author": "REVOLATION", "description": "Les consoles en grille de chaînes, sur fond clair.",
    "layout": "channels", "accent": "#22a7dc", "accent2": "#7cc4e4", "background": "fond.jpg", "music": ["musique.ogg"],
    "sfx_hover": "survol.ogg", "sfx_press": "valider.ogg", "preview": "apercu.jpg"}, ensure_ascii=False, indent=2),
    encoding="utf8")
with zipfile.ZipFile(R / "Themes/Chaines.revotheme", "w", zipfile.ZIP_DEFLATED) as z:
    for f in sorted(D.iterdir()):
        z.write(f, f.name)
print(*[f"{f.name} {f.stat().st_size // 1024} Ko" for f in D.iterdir()], sep="\n")

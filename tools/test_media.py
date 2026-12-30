"""Génère des images/vidéos de 2 s (haut rouge, bas bleu) et vérifie que le fond d'écran sait les lire."""
import os, pathlib, subprocess, sys, tempfile
R = pathlib.Path(__file__).resolve().parent.parent
with tempfile.TemporaryDirectory() as d:
    src = ["-f", "lavfi", "-i", "color=red:s=640x180:r=30:d=2", "-f", "lavfi", "-i", "color=blue:s=640x180:r=30:d=2",
           "-filter_complex", "vstack"]
    for name, opts in {
        "a.mp4": ["-c:v", "libx264", "-pix_fmt", "yuv420p"], "a.mkv": ["-c:v", "libx264", "-pix_fmt", "yuv420p"],
        "a.avi": ["-c:v", "mpeg4", "-vtag", "XVID"], "a.gif": ["-r", "20"], "a.webp": ["-frames:v", "1"],
        "a.png": ["-frames:v", "1"], "a.jpg": ["-frames:v", "1"]}.items():
        subprocess.run(["ffmpeg", "-loglevel", "error", "-y", *src, *opts, os.path.join(d, name)], check=True)
    sys.exit(subprocess.call([sys.executable, str(R / "tools/build.py"), "test", "plays_real_files", "--",
                              "--ignored", "--nocapture"], env=dict(os.environ, MEDIA_DIR=d)))

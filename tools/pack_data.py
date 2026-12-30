"""Données livrées avec les versions Linux et Android : le contenu du dossier, laissé tel quel."""
import json, os, pathlib, re
R = pathlib.Path(__file__).resolve().parent.parent
# REVO_PARTAGE=1 : version à donner, sans les identifiants RetroAchievements, rangée dans `packaging/partage`.
SHARE = os.environ.get("REVO_PARTAGE") == "1"
OUT = R / "packaging/partage" if SHARE else R
OUT.mkdir(parents=True, exist_ok=True)
DIRS = ("ROMS", "Musique", "Themes", "covers", "Parametres", "SAVES", "achievements", "bios")

def files():
    for d in DIRS:
        for f in sorted((R / d).rglob("*")):
            # Les disques entiers ne tiennent pas dans un paquet : à copier à part.
            if not f.is_file() or "/Cache/" in f.as_posix() or (d == "ROMS" and f.stat().st_size > 200 << 20):
                continue
            name, data = f.relative_to(R).as_posix(), f.read_bytes()
            if name == "Parametres/settings_native.json":
                data = portable(data)
            yield name, data

def portable(data):
    """Retire seulement les chemins propres à ce PC (C:\\...), sans effet ailleurs."""
    def clean(v):
        if isinstance(v, list):
            return [clean(x) for x in v if not is_path(x)]
        if isinstance(v, dict):
            return {k: clean(x) for k, x in v.items()}
        return "" if is_path(v) else v
    is_path = lambda v: isinstance(v, str) and re.match(r"[A-Za-z]:[\\/]", v)
    data = clean(json.loads(data))
    if SHARE:
        data = {k: "" if k.startswith("ra_") and isinstance(v, str) else v for k, v in data.items()}
    return json.dumps(data, ensure_ascii=False, indent=2).encode("utf8")

# Contribuer & Retours Bêta-Test

Merci d'aider **KSSOSCorp** à améliorer **REVOLATION** !

## Signaler un bug (Bêta-Test)

1. Ouvre un ticket via le modèle **Rapport de bug (Bêta-Test)** dans l'onglet **Issues**.
2. Précise la **console**, le **nom exact du jeu**, ta **carte graphique / Windows** et si **Lossless Scaling** était activé.
3. En cas de plantage brutal, joins le contenu de `Parametres/plantage.txt` s'il a été généré.
4. **Ne partage jamais** de ROM, de BIOS, de clé (`prod.keys`, `aes_keys.txt`) ni de token RetroAchievements dans un ticket public.

## Compiler et tester localement

Prérequis : Rust (`stable-x86_64-pc-windows-gnu` sous Windows ou toolchain Linux/NDK) et Python 3.

```bash
# Compiler REVOLATION.exe (sans MSVC ni MinGW)
python tools/build.py build

# Compiler le moteur maison Rust (Game Boy, GBC, NES, SMS, GG)
python tools/build_moteur.py

# Lancer les tests unitaires (definir REVO_ROOT si les moteurs sont presents)
python tools/build.py test
```

## Soumettre une Pull Request

- Vérifie que `python tools/build.py build` et `cargo test` compilent proprement sans avertissement bloquant.
- Garde les fonctions modulaires, respecte la confidentialité des données utilisateur (zéro chemin personnel codé en dur) et documente tout changement majeur dans `CHANGELOG.md`.

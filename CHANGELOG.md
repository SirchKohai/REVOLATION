# Changelog — REVOLATION

## Ver 2.0.0.2 (2026) — Bêta 2 · Édition KSSOSCorp

- **Mises à jour GitHub automatiques** : vérification asynchrone des nouvelles versions (`SirchKohai/REVOLATION`) au démarrage et depuis **À propos** / **Paramètres › Affichage**, avec fenêtre de notes, lien de téléchargement ou installation automatique pour les paquets `.zip`/`.exe`.
- **Nintendo Switch & Switch 2 (BIOS & stabilité)** : onglet **BIOS** désormais affiché dans les paramètres Switch/Switch 2 (`prod.keys`, `title.keys`, `.zip`, `.nca`), création et synchronisation automatique de l'arborescence `bios/`, chargement sécurisé des DLLs runtime dans `cores/` et diagnostics de fermeture Eglantine détaillés.
- **Audio interface adouci** : baisse du volume par défaut des bruitages UI (`12 %`), courbe d'atténuation douce et anti-spam renforcé tout en conservant la musique des menus.

## Ver 2.0.0.1 (2026) — Première Bêta Publique · Édition KSSOSCorp

> **Format de version** : `2` (projets) · `0` (mise à jour publique) · `0` (petit correctif) · `1` (version bêta).

### Nouveautés majeures
- **28 consoles supportées** : Nintendo (13), SEGA (7), Sony (6) et Microsoft (2), dont **Switch**, **Switch 2**, **PlayStation 4** et **Xbox 360**.
- **Intégration Eglantine (Switch / Switch 2)** : rendu hébergé directement dans la fenêtre REVOLATION, menu de pause unifié, installation de jeux (`.nsp`, `.xci`, `.nup`, `.nro`), mises à jour, DLC et firmwares, ainsi que synchronisation des contrôles par UDP et sticks analogiques.
- **Intégration Lossless Scaling (Windows)** : détection automatique sur le PC (Steam ou dossier personnalisé), réglage rapide par console (`Désactivé` / `x2` / `x3`), lancement discret en arrière-plan et synchronisation d'images `1:1` sans doublons.
- **Accélération rapide adaptative (Turbo)** : plafonnement configurable (`Auto selon fréquence écran`, `60`, `120`, `180`, `240`, `360 FPS`, ou `Infini`).
- **Améliorations 3DS, GameCube & PS2** : filtre Anime4K `1x–6x`, support Pretendo, détection régionale/langue automatique des BIOS PS2/GameCube/Dreamcast, remappage avec possibilité d'effacer une touche sur toutes les consoles.
- **Thèmes & Identité visuelle** : thème `Classique` carrousel + thème `Chaînes` (`.revotheme`), illustrations dédiées Game Boy / GBC / GBA / NES, et page À propos **KSSOSCorp** (`Sirch`, `Tanox`, `Xenon`, `Corbehm`).

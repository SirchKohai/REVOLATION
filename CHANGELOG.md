# Changelog — REVOLATION

## Ver 2.0.0.3 (2026) — Bêta 3 · Édition KSSOSCorp

- **Nintendo Switch 1 via Eden (`v0.2.1`)** : Switch 1 bascule sur **Eden** (`cores/eden/`) avec hébergement intégré dans REVOLATION (Vulkan, capture WGC, manette DSU, installation `.nsp`/`.xci`/`.nro` et MAJ/DLC, synchronisation automatique des clés/firmware/sauvegardes et mise à jour auto via `git.eden-emu.dev`), tandis que Switch 2 conserve **Eglantine**.
- **Audio GameCube & Wii corrigé** : passage forcé de Dolphin en mode Single Core (`dolphin_main_cpu_thread = disabled`) pour éliminer les coupures/chevauchements de voix DSP, et refonte du flux audio en mode accéléré (Turbo `x2`/`x4`/`x8`) sans décrochages ni clics.
- **Résolutions internes HD (`1x` à `4K`) & mode Net généralisés** : profils uniformes (`1x`, `2x`, `3x`, `1080p`, `1440p`, `4K`) + option **Net (image nette)** appliqués sur toutes les consoles 3D compatibles (GameCube, Wii, PS1 Beetle PSX, PS2, PSP, PS Vita, 3DS, N64, Dreamcast, Xbox, Xbox 360, PS3, Switch/Switch 2) et accessibles directement dans le menu rapide (`Échap`).
- **Audio & Musiques** : choix du périphérique de sortie audio dans **Paramètres › Son**, ajout de 8 nouvelles pistes dans `Musique/` et musique dédiée Wii pour le thème **Chaînes**.
- **Bibliothèque & Secrets** : format des cartes de jeux adapté aux vraies jaquettes de chaque console (rectangle portrait, paysage ou carré) et succès secret **Nintendo 3DS** (*Animal Crossing: New Leaf* / *Welcome amiibo*).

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

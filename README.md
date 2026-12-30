<div align="center">

<img src="https://github.com/SirchKohai/REVOLATION/raw/main/GitHub_REVOLATION/assets/REVOLATION_logo.png" alt="REVOLATION by KSSOSCorp" width="136">

# REVOLATION — Ver 2.0.0.3

### L'émulateur multi-consoles natif en Rust : rapide, élégant et pensé pour **28 consoles** — par **KSSOSCorp**.

[![Version](https://img.shields.io/badge/Version-Ver%202.0.0.3%20(B%C3%AAta%203)-2563eb?style=for-the-badge)](https://github.com/SirchKohai/REVOLATION/releases)
[![Langage](https://img.shields.io/badge/Rust-egui%20%2B%20OpenGL-ea580c?style=for-the-badge&logo=rust&logoColor=white)](#)
[![Consoles](https://img.shields.io/badge/Consoles-28%20Syst%C3%A8mes-16a34a?style=for-the-badge)](#28-consoles-support%C3%A9es)
[![Plateformes](https://img.shields.io/badge/Plateformes-Windows%20%C2%B7%20Linux%20%C2%B7%20Android-1e293b?style=for-the-badge)](#)
[![Licence](https://img.shields.io/badge/Licence-MIT-64748b?style=for-the-badge)](LICENSE)

<br>

> **Dépôt officiel (Code source & Bêta-Test)** — Ce dépôt contient uniquement le **code source nettoyé**, la documentation et le suivi des retours bêta. **Aucun exécutable compilé, aucun moteur binaire, aucun jeu, aucun BIOS ni aucune clé cryptographique** n'est hébergé ici.
>
> **Convention de version (`Ver 2.0.0.2`)** : `2` (nombre de projets) · `0` (mise à jour publique) · `0` (petit correctif) · `2` (version bêta 2).

</div>

---

## Soutenir le projet

**REVOLATION** est un projet indépendant, gratuit et développé sans publicité ni télémétrie par l'équipe **KSSOSCorp**. Si REVOLATION te plaît ou te fait redécouvrir tes classiques, tu peux soutenir le développement via PayPal :

<div align="center">

[![Faire un don via PayPal](https://img.shields.io/badge/Faire%20un%20don%20via-PayPal-00457C?style=for-the-badge&logo=paypal&logoColor=white)](https://paypal.me/SirchKssosCORP)

</div>

---

## Aperçu de l'interface

<table>
  <tr>
    <td align="center" width="50%">
      <img src="https://github.com/SirchKohai/REVOLATION/raw/main/GitHub_REVOLATION/assets/preview_classic.jpg" alt="REVOLATION Thème Classique" width="100%">
      <br><sub><b>Thème Classique</b> — Carrousel plein écran sans bordure (`F11`) et lecteur musical intégré</sub>
    </td>
    <td align="center" width="50%">
      <img src="https://github.com/SirchKohai/REVOLATION/raw/main/GitHub_REVOLATION/assets/preview_channels.jpg" alt="REVOLATION Thème Chaînes" width="100%">
      <br><sub><b>Thème Chaînes (`.revotheme`)</b> — Grille personnalisable complète</sub>
    </td>
  </tr>
</table>

---

## Points forts de REVOLATION (Ver 2.0.0.3)

- **Interface native ultra-réactive (`Rust` + `egui` / OpenGL)** : lancement instantané en Widescreen sans bordure (`F11` pour basculer en fenêtre), filtres vidéo (`Net`, `Grille LCD`, `Lignes CRT`, `Lissé`), palettes rétro dédiées et sons UI discrets.
- **Vérification automatique des mises à jour (GitHub)** : contrôle asynchrone au démarrage et dans **À propos** / **Paramètres › Affichage** pour avertir des nouvelles versions et ouvrir ou installer les mises à jour.
- **Moteur maison intégré (`native/moteur`)** : émulation autonome écrite en Rust (`revolation_libretro`) pour **Game Boy, Game Boy Color, NES, Master System et Game Gear**, sélectionnable face aux moteurs Libretro classiques.
- **Intégration Lossless Scaling native (Windows)** : détection automatique de Lossless Scaling (Steam ou dossier personnalisé), réglage rapide par console (**Désactivé / x2 / x3**) et boucle de synchronisation `1:1` sans images dupliquées.
- **Switch 1 (Eden v0.2.1) & Switch 2 (Eglantine)** : intégration dans la fenêtre REVOLATION, menu de pause unifié, gestionnaire d'installation (`.nsp`, `.xci`, `.nup`, `.nro`, mises à jour, DLC, firmwares), sticks analogiques et réglages synchronisés automatiquement.
- **Confort de jeu moderne** :
  - **3 emplacements** de sauvegarde instantanée (`F5` / `F8` + `1` à `3`)
  - **Rembobinage** en direct (`Retour arrière`)
  - **Accélération rapide adaptative** (`Espace`) calée sur l'écran (`Auto`, `60`, `120`, `180`, `240`, `360 FPS` ou `Infini`)
  - **Câble Link réseau** (Game Boy / GBC) en local et par Internet par code de salon à 4 chiffres
  - **RetroAchievements** intégré (suivi des succès, badges et notifications en jeu)
  - **Manettes Plug & Play (`SDL3`)** avec remappage complet (y compris effacement de touche) et gestion tactile DS / 3DS / PS Vita (souris, pavé tactile DualShock/DualSense, stick droit).

---

## 28 consoles supportées

| Constructeur | Consoles incluses | Notes & Fichiers système (à fournir par l'utilisateur) |
|---|---|---|
| **Nintendo (13)** | Game Boy, Game Boy Color, Game Boy Advance, NES, SNES, Virtual Boy, Nintendo 64, GameCube, Wii, Nintendo DS, Nintendo 3DS, Switch, Switch 2 | **3DS** : déchiffrement `.3ds`/`.cci`/`.cxi`/`.cia` avec tes propres `aes_keys.txt` / `seeddb.bin` (jeux déjà déchiffrés acceptés directement) + Anime4K `1x–6x`.<br>**Switch (Eden) & Switch 2 (Eglantine)** : clés & firmware dumpés à importer dans `Parametres › Switch › BIOS` ou à déposer dans `bios/Nintendo/Switch/`.<br>**GameCube / Wii** : pointeur souris/pavé tactile/stick droit intégré, aucun BIOS requis. |
| **SEGA (7)** | Master System, Game Gear, Mega Drive, Mega-CD, 32X, Saturn, Dreamcast | **Dreamcast** : BIOS région/langue optionnel (`Parametres › BIOS`). |
| **Sony (6)** | PlayStation, PlayStation 2, PSP, PS Vita, PlayStation 3, PlayStation 4 | **PS2** : BIOS utilisateur détecté automatiquement selon la région et la langue.<br>**PS3 & PS Vita** : téléchargement du système officiel depuis `Parametres › BIOS`, installateur `.pkg`/`.vpk`.<br>**PS1 / PSP** : aucun BIOS requis. |
| **Microsoft (2)** | Xbox, Xbox 360 | **Xbox** : fichiers système requis (`Parametres › BIOS`, expérimental).<br>**Xbox 360** : aucun BIOS requis (`.iso`, `.xex`, `.zar`, dossier `default.xex`, GPU Vulkan requis). |

---

## Guide Bêta-Test (Raccourcis & Retours)

| Action | Raccourci Clavier | Manette |
|---|---|---|
| **Menu rapide (Pause / États / Lossless)** | `Échap` | Bouton central (Home) ou `Start + Select` |
| **Widescreen / Fenêtre** | `F11` | — |
| **Sauvegarder / Charger l'état** | `F5` / `F8` (`1`–`3` pour l'emplacement) | Menu rapide |
| **Accélération rapide (Turbo)** | `Espace` | Menu rapide |
| **Rembobinage** | `Retour arrière` | Menu rapide |

### Remonter un bug pendant la bêta
Utilise l'onglet [**Issues → Rapport de bug (Bêta-Test)**](https://github.com/SirchKohai/REVOLATION/issues/new/choose) en indiquant :
1. La **console** et le **nom du jeu**.
2. Ta **configuration** (Windows 10/11, GPU, fréquence écran, manette, état de Lossless Scaling).
3. Le contenu du fichier **`Parametres/plantage.txt`** si un crash est survenu, accompagné d'une capture d'écran si possible.

---

## Thèmes personnalisés (`.revotheme`)

Dans **Menu › Thèmes**, tu peux utiliser le thème **Classique**, **Chaînes**, **Personnalisé** (image, GIF ou vidéo MP4/MKV/AVI + musique et sons), ou charger un pack `.revotheme` (archive `.zip` contenant `theme.json` et ses médias à la racine) :

```json
{
  "name": "Mon thème",
  "author": "Moi",
  "description": "Description courte",
  "layout": "carousel",
  "accent": "#5b84ff",
  "accent2": "#9db8ff",
  "background": "fond.mp4",
  "music": ["musique.ogg"],
  "sfx_hover": "survol.ogg",
  "sfx_press": "valider.ogg",
  "preview": "apercu.jpg"
}
```

Le thème **Chaînes** peut être régénéré avec `python tools/make_theme_chaines.py [capture.png]`.

---

## Structure du code source & Compilation

```text
REVOLATION/
├── native/
│   ├── src/                # Frontend Rust (UI egui/OpenGL, SDL3, Lossless Scaling, Eglantine, RetroAchievements, Updater)
│   ├── moteur/             # Moteur d'émulation maison 100 % Rust (GB, GBC, NES, SMS, GG)
│   ├── assets/             # Icônes, polices, visuels de consoles et sons UI
│   ├── build.rs
│   └── Cargo.toml
├── android/                # Activité Java & Manifest Android
├── tools/                  # Scripts de build, packaging et tests (Windows, Linux, Android)
└── GitHub_REVOLATION/      # Ressources visuelles de documentation
```

### Commandes de build et tests

```bash
# Compiler l'application Windows (rust-lld + Python, sans MSVC ni MinGW)
python tools/build.py build

# Compiler le moteur maison dans cores/
python tools/build_moteur.py

# Lancer la suite de tests unitaires
python tools/build.py test

# Builds Linux et Android
python tools/build_linux.py
python tools/build_android.py
```

Pour lancer les binaires compilés, place tes moteurs (`cores/` Libretro + `SDL3.dll`) dans le dossier d'exécution à côté de l'exécutable (conformément à la licence `SDL3`, zlib).

---

## Équipe de développement — KSSOSCorp

| Membre | Rôle |
|---|---|
| **Sirch** | Directeur, développement et design |
| **Tanox** | Développement |
| **Xenon** | Conception du trailer |
| **Corbehm** | Design graphique |

---

<div align="center">
  <sub>© 2026 <strong>KSSOSCorp</strong> — Projet <strong>REVOLATION</strong></sub>
</div>

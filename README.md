# Fatality

**Un port PC (Rust) de la version Xbox Series de GTA VI : le jeu tourne sur un PC
Windows à partir de vos propres fichiers.**

Fatality est basé sur **[VIctory-Neo](https://github.com/KyleS98/VIctory-Neo)** (KyleS98),
lui-même basé sur **[VIctory](https://github.com/Marvisak/VIctory)** (Marvisak) et ses forks.
Presque tout le code est le leur : chargeur du programme Xbox, runtime des API de la console,
rendu Direct3D 12, recompilateur de shaders, entrées, audio. Fatality change le nom, la
fenêtre et le dossier des réglages, ajoute des corrections de performance et un mode « jeu
libre ». Voir [CREDITS.md](CREDITS.md) et [docs/fatality.md](docs/fatality.md).

> **Aucun fichier du jeu n'est ici.** Il vous faut votre propre copie de la version Xbox
> Series v1.0.2.1 du jeu (le dossier qui contient `game_scarlett_master.exe`). Ce projet n'est
> ni affilié ni approuvé par le développeur ou l'éditeur du jeu, ni par NVIDIA ou AMD. Voir
> [docs/asset-policy.md](docs/asset-policy.md).

## Ce qu'il faut

- Windows 10 ou 11, 64 bits.
- Une carte Direct3D 12 avec mesh shaders et shader model 6.6 (NVIDIA RTX 20xx ou plus
  récente, AMD RX 6000 ou plus récente), pilotes à jour.
- 32 Go de RAM conseillés, et un SSD.
- Pour compiler : [Rust](https://rustup.rs) (la version, 1.98.1, est choisie par
  `rust-toolchain.toml`) et les Visual Studio Build Tools (« Développement Desktop en C++ »).

## Compiler

```powershell
cargo build --release --locked -p victory
```

Le programme arrive dans `target\release\fatality.exe`.

## Lancer

```powershell
target\release\fatality.exe play "<chemin>\game_scarlett_master.exe"
```

Par exemple `fatality.exe play "D:\Jeux\GTA6\game_scarlett_master.exe"`. Rien n'est écrit dans
le dossier du jeu. Le premier lancement est long : les shaders du jeu sont traduits pour votre
carte (dans le jeu, **F1** → **PRELOAD SHADERS** les prépare tous d'un coup).

Options utiles (voir `fatality.exe play --help` pour la liste complète) :

| Option | Effet |
|---|---|
| `--series-s` | Profil Series S (plus rapide) au lieu de Series X. |
| `FATALITY_FREEROAM=1` | Jeu libre : l'histoire ne se joue pas, le joueur apparaît à pied en ville (voir [docs/fatality.md](docs/fatality.md#free-roam-sans-mission)). |
| `FATALITY_FPS_LINE=0` | Pas de compteur d'images en haut à gauche. |
| `FATALITY_CAPTION_STATS=1` | Les statistiques dans la barre de titre. |
| `FATALITY_DUALSENSE=1` / `0` | Manettes Sony lues en plus de XInput / pas du tout. |
| `FATALITY_HOME=<dossier>` | Un autre dossier que `%LOCALAPPDATA%\Fatality`. |

Les options `FATALITY_...` sont des variables d'environnement, par exemple en PowerShell :

```powershell
$env:FATALITY_FREEROAM = "1"
target\release\fatality.exe play "<chemin>\game_scarlett_master.exe" --series-s
```

Chaque réglage `VICTORY_X` de VIctory-Neo peut aussi s'écrire `FATALITY_X` (qui l'emporte).
Tout ce que Neo sait faire (DLSS, génération d'images, `--set`, clavier et souris...) est
décrit dans [docs/README-neo.md](docs/README-neo.md), avec `fatality.exe` à la place de
`victory.exe`.

## En jeu

| Touche | Effet |
|---|---|
| **F1** | Menu des réglages (graphismes, DLSS, FPS, préchargement des shaders...). |
| **F3** | Panneau de statistiques. |

Réglages, journaux, caches et sauvegardes : `%LOCALAPPDATA%\Fatality`.

Manettes : les manettes Xbox marchent directement ; la DualSense, la DualSense Edge et la
DualShock 4 sont lues par Fatality lui-même (USB ou Bluetooth), sans DS4Windows.

## Licence

GPL-3.0-or-later, comme VIctory et VIctory-Neo : voir [LICENSE](LICENSE). Le seul fichier non
couvert est nommé dans [docs/asset-policy.md](docs/asset-policy.md). Les crédits sont dans
[CREDITS.md](CREDITS.md).

Une grande partie de ce code, à chaque maillon de la chaîne, a été écrite avec l'aide d'une IA.

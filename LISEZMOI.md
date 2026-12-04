# Fatality : démarrage rapide

Le guide complet est [README.md](README.md). En bref :

1. Il vous faut votre propre copie de la version Xbox Series v1.0.2.1 du jeu (le dossier qui
   contient `game_scarlett_master.exe`). Aucun fichier du jeu n'est fourni.
2. Installez [Rust](https://rustup.rs) et les Visual Studio Build Tools
   (« Développement Desktop en C++ »), puis compilez :

   ```powershell
   cargo build --release --locked -p victory
   ```

3. Lancez :

   ```powershell
   target\release\fatality.exe play "<chemin>\game_scarlett_master.exe"
   ```

   Ajoutez `--series-s` pour le profil Series S (plus rapide). Pour le jeu libre (sans
   mission), mettez d'abord `$env:FATALITY_FREEROAM = "1"`.
4. En jeu : **F1** pour les réglages, **F3** pour les statistiques. Réglages, journaux et
   sauvegardes : `%LOCALAPPDATA%\Fatality`.

**Mise à jour de Noël 🎄 :** un menu de triche pour le jeu solo s'ouvre avec **F2** si vous
mettez d'abord `$env:FATALITY_MOD_MENU = "1"` (désactivé par défaut) : mode dieu, soins, jamais
recherché, noclip, téléportations, véhicules, munitions, heure, météo et ralenti.

> Un antivirus peut mettre en quarantaine un `.exe` qui vient d'être compilé. Si
> `fatality.exe` disparaît ou si Windows dit « Accès refusé », regardez sa quarantaine.

Licence : GPL-3.0-or-later (voir [LICENSE](LICENSE)). Crédits : [CREDITS.md](CREDITS.md).

# Fatality: what this fork changes

Fatality is VIctory-Neo (KyleS98) under another name. Its
changes are kept small and in few places so that Neo's later commits merge.

## Names

| What the player sees | Neo | Fatality |
|---|---|---|
| The program | `victory.exe` | `fatality.exe` (`[[bin]]` of the `victory` package, which keeps its name) |
| Folder for settings, logs, caches, saves | `%LOCALAPPDATA%\victory` | `%LOCALAPPDATA%\Fatality` (`victory_core::fatality::HOME_DIR`) |
| Window title | the title's own text, then ` \| VIctory-NVIDIA <stats>` | `Grand Theft Auto VI`, then ` \| Fatality <stats>` (`VICTORY_CAPTION_STATS=0`: the title alone) |
| Window icon | Windows' default | the game's `xbs_logo_150.png` / `xbs_logo_44.png`, read at run time from the game folder (`VICTORY_GAME_ICON=0`: none) |
| Log and crash lines | `VIctory: ...` | `Fatality: ...` |
| F1 menu | `SETTINGS`, Neo's repository | `FATALITY SETTINGS`, the credit line, and `FPS IN THE TITLE BAR` |

Crates, modules and the `VICTORY_...` switches keep Neo's names.
`FATALITY_X` is read as `VICTORY_X` and wins over it
(`crates/victory-core/src/fatality.rs`; `play` applies them after the F1
menu's file and `--set`, since it clears every other `VICTORY_` variable).

Not moved: what Neo kept in `%LOCALAPPDATA%\victory`. Neo's saves (`data`)
can be copied by hand into `%LOCALAPPDATA%\Fatality\data`; caches are
rebuilt (or copied by hand).

## PlayStation pads

`crates/victory-hle/src/modules/gameinput/playstation.rs` (Neo) reads the
DualShock 4, DualSense and DualSense Edge over HID, USB and Bluetooth, with
rumble, into the pad slots XInput leaves empty; by default only while XInput
lists no pad at all (`VICTORY_DUALSENSE`: `1` both, `0` off). The report
layouts match Linux's `hid-playstation` / `hid-sony` and its unit tests.

What Fatality changed there, from reading the code (no pad was used to test
it):

- A pad that could not be opened was skipped without a word, at every scan.
  Now Windows' reason is logged once (access denied: DS4Windows in exclusive
  mode or HidHide; sharing violation: another program holds it alone).
- A pad another program opened sharing reads only (an overlay, a remapper not
  in exclusive mode) is now read without rumble instead of not at all.
- "Listed but not answering" (a paired pad that is off) is logged once at
  info level instead of only at debug level.

Why a player may still need DS4Windows: HidHide hides the pad from every
program not on its list; DS4Windows in exclusive mode keeps it to itself;
with DS4Windows running, its virtual Xbox pad is what the game uses (that is
the default's intent).

## PlayStation button icons

Not available. What was looked at:

- The game's executable (`game_scarlett_master.exe`, the Scarlett / Xbox
  Series build): "PlayStation", "PS4", "PS5" appear only as Xbox services'
  platform names (lists such as `XboxOne`, `Scarlett`, `iOS`, `Android`,
  `Nintendo`, `PlayStation`) and as byte noise; no "DualSense", "Prospero",
  "Orbis", nor any controller-type or prompt-style name.
- The archives (`*.rpf`, RPF9) are compressed and their names hashed: their
  plain bytes hold no such names, and this tree has no RPF reader.
- The layer's `GameInput` devices report vendor and product 0, and the
  title is only seen reading the device's id. Nothing suggests the title
  picks its button icons from the pad: a console build draws its own
  platform's.

A way would be replacing the button icons' textures when the title uploads
them (a texture override keyed by content hash) with pictures the player
supplies. This tree has no texture override, and no such pictures may be
part of it. Not done.

## Free roam (sans mission)

Les noms, cases d'arguments et rôles des natives utilisées ici viennent de la NativeDB de
[modpapi/scripthook-vi](https://github.com/modpapi/scripthook-vi)
(`nativedb/db/1794606036/natives.json`, **CC BY 4.0**).

`FATALITY_FREEROAM=1`. Au lancement, rien de l'histoire ne se joue : ni résumé
« précédemment », ni carte « CHAPTER I », ni cinématique, ni mission. Le joueur apparaît à pied
en ville. Sans l'option, rien ne change.

**Démarrage caché (défaut, `FATALITY_FREEROAM_START=hidden`).** Tenue dès sa création, la
mission ne met jamais en place l'interface du jeu : ni HUD, ni radar, ni roue des armes, ni
carte du menu pause, ni viseur, ni étoiles, ni invites. Le début de l'histoire se joue donc tel
quel, mais caché :
- un rideau noir que le présentateur dessine sur l'image (`victory_gpu::CURTAIN`, `host/curtain.rs`) ;
- le son du processus coupé (ses sessions WASAPI, comme le mélangeur de volume de Windows,
  `victory_gpu::audio_api`).
Au passage de main (story000 demande le contexte du HUD, 0x9477CE7F7543E254) :
- la mission se termine d'elle-même (TERMINATE_THREAD sur son propre thread, sans son
  nettoyage, donc ce qu'elle a mis en place reste) ;
- story000 la relance, et elle est tenue dès sa création ;
- son drapeau « mission en cours » est baissé ;
- le joueur est posé au point d'apparition, 14 h et beau temps, puis le rideau se lève et le
  son revient.
Les invites « maintenir pour passer » de la mission sont réputées maintenues pendant le
rideau : la native _UI_PROMPT_HAS_HOLD_MODE_COMPLETED répond oui pour la mission seule
(`script_hook::set_return_override`). La mission passe ainsi d'elle-même le résumé et la
cinématique du bateau. Le passage de main arrive vers 100 s après la fin de l'écran de
chargement, contre 280 s sans cela. Il reste une attente de 70 s, en temps réel, après le
résumé. `FATALITY_FREEROAM_FAST=1` accélère en plus le temps de jeu (environ 95 s).
Pendant ces 70 s, la mission ne fait que boucler (relevé `count` du REPL, 4 s) : à chaque
image IS_THREAD_EXIT_REQUESTED, 0xCF9EA4775A01F6EF(0x33824f3b, 1) = 1, PLAYER_PED_ID,
0x57C08508BA6108A5(0xe4ccac93, 0), _GET_PERSCHAR_INDEX_FROM_PED_INDEX et
VI_GET_PERSCHAR_CHARACTER_HASH ; rien d'autre ne passe par le verrou des natives. La condition
de sortie est donc lue par une native sans verrou (minuterie, son…). L'objet du thread
(0x590 octets) ne change pas d'un octet en 3 s : pas de minuterie TIMERA/TIMERB à avancer là.
Terminer la mission pendant cette attente (`FATALITY_FREEROAM_HANDOVER_AT=60000`, aide de
recherche : passage de main forcé à 60 s) fait planter le jeu une seconde après (lecture de
0xffffffffffffffff dans un memcpy, appelé depuis RVA 0x4F1414F ← 0x26778E0 ← 0x256FB83 ←
0x221C29C ; run k2) : la scène en cours tient des ressources que la fin brutale libère.
Pistes écartées (`FATALITY_FREEROAM_HANDOVER=kill|exit|hold`) :
- la mission tenue sans être terminée : échec « vous avez abandonné Donnie » dès que le
  joueur est déplacé ;
- REQUEST_THREAD_EXIT : son nettoyage retire le HUD.
`direct` est le démarrage précédent, tenue dès la création, sans interface.

**Comment (démarrage direct).** Les sauvegardes que nous avons reprennent toutes une mission (INT_CHASE
« Partie de pêche », 0x72e73a29, lancée par story000 0x5b5eeffe qui enchaîne l'histoire).
- La table des threads de scripts (pointeur RVA 0x9DF7858, nombre RVA 0x9DF7860 ; objet :
  hash +0x2B8, état +0x344, id +0x348, priorité +0x34C) est regardée après chaque native
  qu'un script termine. Le thread de la mission y est **tenu dès sa création**, avant sa
  première exécution : sa priorité passe à 100, et l'ordonnanceur (RVA 0x3DEC110) saute les
  threads de cette priorité. Il reste vivant, donc story000 ne relance rien.
- Le tenir plus tard ne suffit pas : pendant son initialisation, la mission enregistre des
  rappels que le moteur appelle quelle que soit la priorité (répartiteur RVA 0x29D1230).
  Le résumé et le chapitre passent alors quand même.
- La mission fermait l'écran de chargement et ouvrait le fondu. C'est donc fait à sa place,
  depuis le thread de story000 :
  - SHUTDOWN_LOADING_SCREEN ;
  - le fondu d'ouverture du jeu (fonction RVA 0x1D87EB0, slot 2, celui de la transition de
    chargement ; DO_SCREEN_FADE_IN n'a pas de nom dans la NativeDB) ;
  - CLEAR_PED_TASKS_IMMEDIATELY, puis SET_ENTITY_COORDS au point d'apparition, à la hauteur du
    sol (le joueur reste figé en l'air tant que le sol n'est pas chargé).
- Le code du jeu n'est pas modifié.

**Réglages**
- `FATALITY_FREEROAM_SPAWN=x,y,z,cap` : point d'apparition (cap en degrés ; `z` 0 = le sol).
  Défaut `-1271,313,0,0` : un parking au bout d'une ruelle, en ville.
- `FATALITY_FREEROAM_TIME=<h>[:<m>]` (défaut `14:00`) et `FATALITY_FREEROAM_WEATHER=<hash>`
  (défaut `0xe606165b`), ou `save` pour garder ceux de la sauvegarde. Ce sont l'heure et la
  météo que l'histoire pose au passage de main du bateau. La sauvegarde seule donnait 8 h 06
  et un ciel couvert (0x84afb8dc puis 0x065b91ae), d'où une image terne que l'utilisateur
  trouvait « plus moche ».
- `FATALITY_FREEROAM_HOLD=<hash>,...` ou `all` : scripts tenus dès leur création (défaut
  `0x72e73a29`). `all` tient tout sauf story000.
- `FATALITY_FREEROAM_HOLD_AFTER=<hash de native>` : ne les tenir qu'après cet appel (défaut 0 :
  dès la création).
- `FATALITY_FREEROAM_PLAN=<s>:<étape>,...` (défaut `0:log`), à partir du moment où le joueur
  est dans le monde :
  - `hold:<hash>` ;
  - `hold:others` (tient aussi les scripts d'ambiance) ;
  - `exit:<hash>` (REQUEST_THREAD_EXIT : story000 relance la mission en ~5 s) ;
  - `kill:<hash>` (TERMINATE_THREAD, depuis le thread lui-même seulement) ;
  - `nomissionflag` ;
  - `log`.
- Aides de recherche :
  - `FATALITY_FREEROAM_NATIVES=1|<ms>` : chaque native appelée par chaque script ;
  - `FATALITY_FREEROAM_FADES=1` : les natives juste avant le premier fondu ;
  - `FATALITY_FREEROAM_HELD_TRACE=1` : la pile quand un thread tenu tourne encore ;
  - `FATALITY_FREEROAM_CALLS=<hash>:<args>;...` : natives appelées une fois au point
    d'apparition.

**État** (sauvegarde du bateau)
- Joueur à pied en ville, caméra normale, déplacement au clavier.
- Le menu pause n'affiche plus de mission.
- Les scripts d'ambiance que story000 lance ensuite tournent normalement.
- L'écran de chargement du jeu dure environ 40 s après l'ouverture de la fenêtre.
- Le HUD et la mini-carte ne s'affichent pas encore. Avec la mission, ils apparaissent au
  passage de main après la cinématique. Pistes écartées :
  - rejouer les natives du passage de main et de l'initialisation de la mission avec
    leurs arguments relevés ;
  - les natives HUD/MAP de la NativeDB ;
  - 0x9477CE7F7543E254(0x10c4eb6e), que story000 appelle une seule fois à ce moment ;
  - écrire les octets des objets HUD (pointeurs aux RVA 0x74FC260, 0x74F8B28, 0x9E24DA0)
    qui diffèrent entre les deux modes. Deux de ces écritures ont fait planter le jeu.
  Les aides de recherche (`FATALITY_FREEROAM_CALLS`, `_HUD_SNAP`, `_COUNTS`…) restent
  désactivées par défaut.
- **Coffres de voiture.** Le jeu ne propose aucune invite pour ouvrir le coffre d'une voiture
  garée, même déverrouillée (SET_VEHICLE_DOORS_LOCKED 1), marquée comme au joueur
  (SET_VEHICLE_HAS_BEEN_OWNED_BY_PLAYER), après y être monté (le jeu propose alors de la
  démarrer sans clé) et en sortir, ni avec le regard (gâchette gauche : seule « INSPECTER »
  apparaît). Aucun script ne pose d'invite là : les invites d'interaction viennent du moteur
  (actions ACTION_VEH_ACCESS_TRUNK 0x47496305, _STORAGE 0x28ca46bf, ACTION_VEH_CLOSE_TRUNK
  0xc231bb0f, entrée INPUT_OPEN_VEHICLE_TRUNK_MENU 0x16b3b441 ; table de hachages à RVA
  0x6191D18). _MODIFY_PLAYER_UI_PROMPT(0, 0x47496305, 0|1|2, 0) n'en fait pas apparaître.
  Les voitures garées sont posées et verrouillées par le script d'ambiance 0x71bd9cf7
  (VI_CREATE_VEHICLE_ASYNC puis SET_VEHICLE_DOORS_LOCKED(voiture, 7)).
  En revanche, **une fois le coffre ouvert, le jeu montre lui-même ce qu'il contient** :
  « Y <objet> » pour en prendre un, « VIDER LE COFFRE (X) » maintenu pour tout prendre (runs
  k1 et k3). Le coffre s'ouvre par SET_VEHICLE_DOOR_OPEN(voiture, 5, 0, 0), même verrouillée
  (état 7 gardé). D'où, en jeu libre :
  - touche **G** (`FATALITY_FREEROAM_TRUNK_KEY=<lettre>`, `0` pour aucune) : ouvre ou ferme le
    coffre de la voiture derrière laquelle on se tient (à moins de 5 m de son centre, derrière,
    à moins de 1,6 m de son axe). Lue seulement quand la fenêtre du jeu est au premier plan,
    hors menu F1 ;
  - `FATALITY_FREEROAM_TRUNK_UNLOCK=1` déverrouille aussi la voiture (état 1) à l'ouverture.
- Aides de recherche du REPL (`FATALITY_NATIVE_REPL=<fichier>`) : `count on|off|dump [<script>]`
  (appels de chaque native par chaque script, derniers arguments et résultat), `car [any]`
  (voiture la plus proche, garée d'abord, gardée dans `$car`), `behind [<m>]` (le joueur
  derrière `$car`, face à elle), `trunk` (le coffre, comme la touche G).
- Entrer dans un véhicule : `FATALITY_FREEROAM_DRIVE=1` assoit Jason au volant du véhicule
  le plus proche. La caméra ne suit pas et l'accélérateur ne répond pas. C'est sans doute la
  même cause que le HUD.

## Synchronisation avec Neo et autres projets (2 décembre 2026)

Branche `neo-sync` (worktree `..\fn-neo-sync`), faite depuis main.

**Neo à jour.** Remote `neo-gh` = https://github.com/KyleS98/VIctory-Neo.git (GPL-3.0).
Fusion de `neo-gh/main` c85b5fd2 : 130 commits de la ligne de Neo (548 avec ce que Neo a
lui-même fusionné de l'amont et des pull requests), du 28 novembre au 2 décembre.
Ce que Neo apporte pour la vitesse, entre autres : le pilote NVIDIA sans travail de fond
(le chargement du monde ne s'arrête plus 30 s), mémoire rendue à Windows (6 à 16 Go au lieu
de 40), `--smooth`, le chien de garde de 30 s du jeu désactivé (une longue pause n'est plus
un plantage), le sondage des threads quand aucune image ne commence pendant 10 s, les
cibles de rendu sans aliasing (artefacts en blocs), des groupes de 64 threads pour la lumière ambiante, des réglages par
défaut pour les cartes de 8 Go et les processeurs à six cœurs, FSR 3 sans DLSS, le modèle
DLSS K par défaut sur RTX 20/30, l'import de sauvegardes PS5.

Conflits (11 fichiers), résolus en gardant le nom et les ajouts de Fatality :
- `resource.rs` (`let_go_idle`) : les deux passes de Neo (mémoire du PC, carte) ; le
  plafond VRAM de Fatality (`VICTORY_VRAM_CEILING`) pilote la passe de la carte (1,5 s,
  blocs inactifs vidés d'abord).
- `pool.rs` : `take_from` de Neo (bloc créé hors du verrou), avec le choix du bloc le plus
  plein (`VICTORY_POOL_FULLEST`), aucun bloc vide gardé au plafond, et `block_of` limité
  aux blocs de textures.
- `pipeline/make.rs` : la politique de Neo pour le ray tracing mort et l'usage « live
  mesh », avec nos passes uniques, le drapeau `urgent` et les statistiques par seconde.
- `host.rs` (temps d'image), `lib.rs`, `lifecycle.rs`, `Cargo.toml`, `play.rs`,
  `scripts/play.ps1`, `docs/windows-memory.md` : les deux côtés. `README.md` reste celui
  de Fatality ; `docs/README-neo.md` est le nouveau README de Neo.
- Les nouveaux messages de Neo disent « Fatality: » et « fatality play ».

Réglages par défaut que Neo a changés et que nous gardons : `VICTORY_TEXTURE_CATCHUP`
0 → 1, `VICTORY_TEXTURE_STAGE_MS` 16 → 24, `VICTORY_BVH_MISS=1`, `VICTORY_NAN_SCRUB=1`,
`VICTORY_CACHE_CORES=0`, `VICTORY_SUBMIT_CORE=0`, `VICTORY_CARD_AWAKE` retiré. Aucun
n'annule un correctif de Fatality. Les cartes de moins de 9 Go reçoivent en plus
`VICTORY_TEXTURE_POOL=0` (et `VICTORY_TEXTURE_MAX=1024`) : sur elles, le choix du bloc le
plus plein et le vidage des blocs au plafond n'agissent plus (le plafond lui-même reste).

**Repris d'autres projets** (un commit chacun, source dans le message) :

| Changement | Source (GPL-3.0) | Réglage |
|---|---|---|
| mimalloc réellement utilisé en release (le seul `#[global_allocator]` de Neo n'était compilé qu'avec `diagnostics`) | brendanbell87/VIctory-Neo 99650f07 | toujours |
| Copies de la carte comparées seulement là où elles ont été écrites | brendanbell87/VIctory-Neo a27de7f0 (code déjà dans Neo, 8556a378, désactivé par défaut) | `VICTORY_LAZY_COMPARE_MB=64`, `VICTORY_LAZY_NARROW=1` ; `=0` : comme avant |
| Présentations à rythme régulier (thread `victory-pace`) | SandBar-developer/VIctory-SandBar 0f2cbc436 (thatblend ; amont VIctory-NVIDIA 0484229c) | `VICTORY_PRESENT_PACE`, actif ; `=0` : comme avant ; sans effet avec la génération d'images |

**Mesures** (2 décembre au soir, même PC, réglages de l'utilisateur : Series S, DLSS
qualité, scène 720p, sans génération d'images, sans plafond ; fenêtre 944x531 sur l'écran
2 ; copie de la sauvegarde `data-user2` ; caches tièdes, neo-sync ayant fait un premier
passage à froid ; une partie de 7 min par cas, 150 dernières secondes, puis 300 ;
`FATALITY_FRAME_TIMES_FILE`). main = 5b16b5ac, neo-sync = 21c93835.

| Scène | Build | FPS moyen | 1 % bas | > 50 ms | > 100 ms |
|---|---|---|---|---|---|
| Jeu normal (enchaînement d'intro), 150 s | main | 39,6 | 20,7 | 3 | 1 |
| | neo-sync | **44,1** | **29,6** | 2 | 0 |
| idem, 300 s | main | 39,6 | 14,6 | 60 | 10 |
| | neo-sync | **43,8** | **20,8** | 31 | 1 |
| Jeu libre en ville (parking), 150 s | main | 31,1 | 13,0 | 36 | 4 |
| | neo-sync | **36,6** | **19,8** | 21 | 0 |
| idem, 300 s | main | 33,5 | 14,6 | 67 | 7 |
| | neo-sync | **37,5** | **19,3** | 40 | 1 |

Une seule partie par cas : l'écart (+11 à +18 % de moyenne, +35 à +50 % de 1 % bas) dépasse
de loin le bruit d'une partie à l'autre, mais la part de chaque changement n'est pas isolée
(`FATALITY_PRESENT_PACE=0` et `FATALITY_LAZY_COMPARE_MB=0` permettent de les retirer un à
un). Avec le rythme régulier, presque chaque image est retenue ~9 ms : l'image affichée
arrive un peu plus tard (latence), sans perte de cadence.

Projets passés en revue et pistes non reprises : voir le rapport du 2 décembre (tableau des
dépôts). Retenu pour plus tard : envoi des listes sur un thread à part (foxhound 662ed95,
Mandy `SUBMIT_SENDER`), modes 3/4 de `INDIRECT_BATCH` et moins de passes de clamp (Mandy
19d3484d7, 955e7d9cf : -3,7 ms de carte), copies write-combined par sous-plage (Mandy
f85d1790a), clavier en Raw Input (cool_fox 2263ef842), listes d'étapes réutilisées (cool_fox
b2c0275a7), fusion des trois `ExecuteCommandListsX` du jeu (ReTerryDavis/ReVIctory 59143e23),
`VICTORY_GUARD_REST=500` (foxhound 9c20cc1f7). Marvisak/VIctory, trustno1-coder/VIctory-NVIDIA,
fxceless/victory-fork et edsuuu/VI-BR-PORT sont bloqués sur GitHub (DMCA de Take-Two,
1er décembre).

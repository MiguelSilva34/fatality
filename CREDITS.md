# Crédits

Fatality n'existe que grâce au travail des projets et des personnes ci-dessous. Tout le code
repris l'est sous GPL-3.0-or-later ou une licence compatible ; les mentions d'auteur du code
sont gardées telles quelles.

## Projets d'origine

- **[Marvisak/VIctory](https://github.com/Marvisak/VIctory)** : le projet d'origine (chargeur,
  runtime des API de la console, rendu Direct3D 12, recompilateur de shaders).
- **[KyleS98/VIctory-Neo](https://github.com/KyleS98/VIctory-Neo)** : la base de Fatality.
- Les forks de VIctory réunis dans Neo : **fxceless/victory-fork**,
  **[readmet3xt-lab/foxhound](https://github.com/readmet3xt-lab/foxhound)**,
  **trustno1-coder/VIctory-NVIDIA** et leurs contributeurs (voir
  [docs/README-neo.md](docs/README-neo.md) et les README gardés dans [docs/](docs/)).

## Code porté d'autres projets

- **[brendanbell87/VIctory-Neo](https://github.com/brendanbell87/VIctory-Neo)** (GPL-3.0) :
  mimalloc en release, copies de la carte comparées seulement là où elles ont été écrites.
- **[SandBar-developer/VIctory-SandBar](https://github.com/SandBar-developer/VIctory-SandBar)**
  (GPL-3.0, par thatblend) : présentations à rythme régulier.
- **[ZigZagBoi1/ScarlettPort](https://github.com/ZigZagBoi1/ScarlettPort)** : l'import des
  sauvegardes de la version PS5 (via Neo).
- **[modpapi/scripthook-vi](https://github.com/modpapi/scripthook-vi)** : la NativeDB
  (CC BY 4.0) d'où viennent les hachages et les arguments des natives utilisées par le jeu
  libre.
- Le menu F2 (version 2) reprend le trainer de Fatality-Neo (notre code) et, crédités dans
  `crates/victory-hle/src/trainer.rs` : **modpapi/scripthook-vi** (GPL-3.0-or-later ; sa
  NativeDB et ses noms des véhicules et des kits, CC BY 4.0, sont ce qui est repris),
  **edupode/Xbox-game-trainer** (GPL-3.0, « Xbox Game
  Trainer by edupode » : gardes du corps, lieux), **RomanFama592/victory-probe-mod** (GPL-3.0 :
  lieux), **viper-community/viper** et **tsuremen2/MandyMenu** (GPL-3.0 : clés des
  personnages), **yrndeen/ghst-trainer** et **Keel62155/VIctoryTrainer** (GPL-3.0 : usage de
  natives), **0x000NULL/vicehook** (MIT : noms des météos, super saut, balles explosives ;
  des valeurs et des noms, pas de code ; licence ci-dessous) et
  **[oakboat/gta6master](https://github.com/oakboat/gta6master)** (MIT : le rôle de la
  native sans nom du plein d'essence, un fait, pas de code).
- **[dashdogy/MFG-Unlocker](https://github.com/dashdogy/MFG-Unlocker)**,
  **[NVIDIA-RTX/Streamline](https://github.com/NVIDIA-RTX/Streamline)** et
  **[AMD FidelityFX SDK](https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK)** : DLSS,
  génération d'images et FSR (les SDK sont téléchargés à part, jamais inclus ici).

Le détail de ce qui a été repris, avec les commits d'origine, est dans
[docs/fatality.md](docs/fatality.md) et [docs/neo-changes.md](docs/neo-changes.md).

### Licence de 0x000NULL/vicehook

Le menu F2 reprend des valeurs et des noms de ViceHook (noms des météos, chiffres du super
saut, réglage des balles explosives), pas son code. Sa licence :

```text
MIT License

Copyright (c) 2026 Ethan Aldrich

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Auteurs du code

Les noms des auteurs des commits de ce dépôt (`git log --format=%an`), par ordre
alphabétique :

- 0xkn0wh3r3
- 101Leafy
- 1mosce
- 9hvn9yt2vk-netizen
- Abdellah K.
- adhd-speed
- Advait Palve
- adwen-007
- AgneyaK
- Ahyildiz
- AlanQiang0418
- alessiodeia
- Alxspb
- Andrea Casale
- AnoHunted
- Anxwiety
- artor410
- ashrafsdrop
- Aurélien Boudoux
- aventureroestelar-source
- AwkGrep256
- Aws
- BaggyALPHA
- ballsimulation
- BastienRdz
- BE29ZZ
- BlackBookOfficial
- Blitzball996
- Bloxive
- broccolize
- Burak Bayraktaroglu
- burgmarcos
- bvtterbroot
- Calvix2k
- Cannnabis
- Capt-Speed
- Carlos Sant'Anna
- cccw
- Claude
- cnuonr
- codec_d
- Codex
- compaccount1-coder
- CowboyBingus
- CristianCiubancan
- CuteBooty
- cxccxc
- Czer0xx
- Damokles2
- Dathinel
- David Palacios
- Davide
- dcastell1
- Devin
- DexNom
- Diego
- Diego Casares
- DiosET3RN0
- divyeshganta
- DocBlack89
- DoubleD17
- DueTonight
- Duff
- EatCodeSleep2
- Eduardo Bertozzi
- Eduardo Oliveira
- Elijah Rosen
- Enzo Souza Duarte
- Erwan Leboucher
- EspressU
- Ethan Anderson
- Exorion
- Fama Roman
- Fatality
- fever308
- FIocker
- flav
- Fleurrenza
- fluffyflattershy-afk
- fromrivertothesea
- fuzeofficial
- fxceless
- GANESH.G R
- Gaussian
- ghptc
- Gilles
- gilmar-sales
- Giuseppe Rainone
- grosterr
- HailLucifer666
- harrisotiropoulos-jpg
- henriazz10
- Henrique Bueno
- heromike405-arch
- hophaver
- ifBars
- illuminatedfellow
- imjustprism
- Indy2l
- ismailchaka1
- ItsMK1
- itsRevela
- JARVIX
- jaschinski97-ops
- Jeremy Goldberg
- jhon17parizotto-byte
- JoeY54
- jptorres96
- JRamos1993
- julio
- k0ma
- kc01-8
- Kikoarl
- KoLolX3
- kp
- krofty
- Kyle S
- Kyle Soderlund
- lameloball2813-ui
- LaunchDoesntCode
- LF2000 Builder
- local
- Local Test
- lordon1a
- Louis Faust
- LUIS LARIOS
- Luiz Gustavo Benicio Neves
- Luiz Neves
- Luiz Otavio Mello de Campos
- Lyrnc
- Maledetto
- Manley.B
- Manuel Pérez
- Maraco91
- marquezini
- Marvis
- Mateo
- mattiolocoding
- Melow-code
- meower
- Mericas77
- mgunes1311-lab
- Mikael Järvinen
- mikan123pro
- mikey
- mint17
- Mit1123
- mlodyadrian
- MMaddoux
- moe-miau
- MrSquirrel489
- nathanbzrr
- Nazzgy
- nino-exe
- Nixitov
- Noelmo Melo
- Noname0202
- Nostyxx
- NuraadGit
- oddiums
- Omeya Sawant
- Pedro Fortunato
- pes7
- pgm1207
- psttt432454
- PsyloZ
- qlfu
- quaternion
- r4.
- Rafa7046
- raffclar
- readmet3xt-lab
- regiumlepidi
- Robbie Groenewoudt
- robzombie91
- RVZO6
- Saitken91
- seabed-dev
- Shawn
- shreezzz
- Sinan Mutlu
- SlopComp
- smolpupperino
- spacede
- superboynick
- T1bolus
- t90
- tedin7
- Tex
- TG0000
- tharun-37
- Thomas Askharoun
- Togicx
- Tolko
- trustno1-code
- trustno1-coder
- txmazing
- uiliannn
- Vanthys
- Vax
- VI Personal
- victory-4060
- victory-contributor
- Victorywillbeours222
- Vladimir
- vvzxcvv
- Vyacheslav Venglovsky
- Walid ben miled
- Walking Sim Game
- warmooff-ops
- wike1701
- Wiktorxd-1
- Xiaobonor
- xiepeixuan
- xss3009
- Yaekai
- yeedgrthfgv
- Yorivel
- Yoshi-233
- yujqitm
- Yumaste
- Yusuf Al-Khawaldeh
- Yve
- ZazaJr24
- ZBZD-p
- Zevorn(Chao Liu)
- 给伊莉雅补魔

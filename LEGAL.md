# Legal notice: what Fatality is, and the law it relies on

*Version 1.0 · effective 5 December 2026*

This document explains how Fatality is built to stay within the law, which legal texts it relies
on, and what remains your responsibility. It is information, not legal advice: no court has ruled
on Fatality, and the answer can differ from one country to another. If you need certainty for
your own situation, ask a lawyer.

Related documents: [DISCLAIMER.md](DISCLAIMER.md) · [COPYRIGHT_POLICY.md](COPYRIGHT_POLICY.md) ·
[LICENSE](LICENSE) · [CREDITS.md](CREDITS.md) · [docs/asset-policy.md](docs/asset-policy.md)

---

## 1. What Fatality is

Fatality is an independent, open-source **compatibility layer**. It lets a Windows PC run Xbox
Series software from files the user already has, by providing, in its own code, what that software
expects to find on the console: a program loader, the console's system functions, a Direct3D 12
renderer, a shader translator, input and audio.

Fatality is a fork of [VIctory-Neo](https://github.com/KyleS98/VIctory-Neo) and
[VIctory](https://github.com/Marvisak/VIctory). Its code is published under the
**GNU General Public License v3.0 or later** ([LICENSE](LICENSE)); every author is credited in
[CREDITS.md](CREDITS.md).

## 2. What Fatality is not

- **It contains no game.** No game file, asset, executable, code, text or sound of any game is
  stored in or distributed with the code. This rule is written down and checked automatically
  before every commit ([docs/asset-policy.md](docs/asset-policy.md)). The only pictures of a
  game are a few screenshots taken while playing with Fatality, shown in the README to illustrate
  what it does, under the conditions in [docs/asset-policy.md](docs/asset-policy.md)
  ("Screenshots"). They remain the property of the game's rightholders and are removed on their
  request.
- **It does not provide game files** and does not explain how to obtain them. You must already
  have them.
- **It contains no program code from Microsoft, Rockstar Games or Take-Two Interactive.** The
  console's functions are re-implemented in the project's own code. The single piece of
  third-party data in the repository is named in [docs/asset-policy.md](docs/asset-policy.md)
  ("The one exception"): the constant tables of a compression format, which the format cannot be
  decoded without. They are not covered by the project's licence.
- **It is not an official product.** Fatality is not affiliated with, sponsored or endorsed by
  Rockstar Games, Take-Two Interactive, Microsoft, NVIDIA or AMD.
- **It is not a piracy tool.** The project does not authorize, encourage or help anyone to copy,
  share or use games they have not lawfully acquired.
- **It is for single player only.** The mod menu acts on the player's own game on their own PC and
  sends nothing over the network.

## 3. The legal principles Fatality relies on

### 3.1 Ideas, interfaces and file formats are not protected by copyright

Copyright protects the **expression** of a program (its code), not the ideas and principles behind
it, including those behind its interfaces.

- Directive 2009/24/EC on the legal protection of computer programs, **Article 1(2)**: "Ideas and
  principles which underlie any element of a computer program, including those which underlie its
  interfaces, are not protected by copyright under this Directive."
- CJEU, ***SAS Institute v World Programming*, C-406/10, 2 May 2012**: the functionality of a
  program, its programming language and the format of its data files are not protected as such.
  Writing a program that reproduces that functionality, without copying the code, is not an
  infringement.

Fatality writes its own code to provide the functions and read the file formats that the
software expects. It does not copy the console's code.

### 3.2 The lawful user of a program may study it, and run it as intended

- Directive 2009/24/EC, **Article 5(1)**: the lawful acquirer of a program may perform the acts
  necessary to use it in accordance with its intended purpose, including error correction.
- **Article 5(3)**: a person entitled to use a copy of a program may observe, study or test how it
  works to determine its underlying ideas and principles, while loading, displaying, running or
  storing it.
- France: **Code de la propriété intellectuelle (CPI), article L122-6-1, I and III**, which
  transpose these rules.
- CJEU, ***Top System v Belgian State*, C-13/20, 6 October 2021**: the lawful acquirer may
  decompile all or part of a program where necessary to correct errors affecting its operation.

### 3.3 Interoperability

- Directive 2009/24/EC, **Article 6**, and **CPI article L122-6-1, IV**: reproducing and
  translating code is permitted, without the rightholder's authorization, where it is
  indispensable to obtain the information needed for an independently created program to work
  with other programs. Strict conditions apply: it is done by a person entitled to use a copy, the
  information was not readily available, only the necessary parts are used, and the information is
  not used for another purpose, given to others without need, or used to build a substantially
  similar program.
- **Article 8** of the Directive and the last paragraph of **CPI article L122-6-1**: a contract
  clause contrary to these exceptions (Article 6, and Article 5(2) and (3)) is null and void.

Fatality is an independently created program whose purpose is interoperability: making software
written for one platform work on another. The information about a game that Fatality's code keeps
is limited to what this requires: per-build function addresses under names chosen by the project,
byte patterns that locate functions, and small constants such as format identifiers
([docs/asset-policy.md](docs/asset-policy.md), "Allowed").

### 3.4 Names of products, for identification only

Product names such as *Grand Theft Auto VI*, *Xbox*, *DirectX*, *DLSS* or *FSR* appear in this
project only to say what Fatality is compatible with. This referential use is allowed by trademark
law where it is necessary and in line with honest practices:

- Regulation (EU) 2017/1001, **Article 14(1)(c)**, and Directive (EU) 2015/2436,
  **Article 14(1)(c)**; France: **CPI article L713-6**.
- CJEU, ***Gillette v LA-Laboratories*, C-228/03, 17 March 2005**.

Fatality does not use any third-party logo and does not present itself as an official product. All
trademarks remain the property of their owners.

## 4. What is your responsibility

The principles above protect the **lawful user** of a program. They only apply to you if:

1. **Your game files come from a copy you lawfully acquired** (bought, or otherwise obtained with
   the rightholder's permission). Files downloaded from a leak, a pirate site or someone else's
   console are not your lawful copy, and nothing in this document covers them.
2. **You obtained them without breaking the law of your country.** Getting files off a console can
   involve getting around its technical protection measures (encryption, copy protection). Those
   measures are protected separately: Directive 2001/29/EC, **Article 6**; France: **CPI articles
   L331-5 and following, and L335-3-1**. On the protection of game consoles, see CJEU,
   ***Nintendo v PC Box*, C-355/12, 23 January 2014**. Fatality does not provide any means to do
   this, and you remain responsible for how you obtained your files.
3. **You keep the files and everything derived from them to yourself.** Do not share game files,
   extracted assets, or caches built from them.
4. **You respect the rest of the law that applies to you**, including the terms of the game's
   licence where they are valid, and the rules of online services: Fatality is for single-player
   use only and must not be used to cheat against others or to access any online service.

## 5. Limits of this document

- It describes the project's legal position; it does not guarantee that every use of Fatality is
  lawful everywhere.
- It does not override the mandatory rights you have as a user or consumer under the law of your
  country, and it does not change the GPL-3.0 licence of the code.
- It may be updated. The version and date at the top tell which one you are reading.

## 6. Rightholders

A rightholder who believes something in this project infringes their rights can follow the
procedure in [COPYRIGHT_POLICY.md](COPYRIGHT_POLICY.md).

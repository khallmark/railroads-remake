<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/logo-dark.svg">
    <img src="docs/images/logo.svg" width="460" alt="railroads-re">
  </picture>
</p>

> This is the `next` branch with Extended. Classic is on [`main`](../../tree/main).

**railroads-re** is an open-source remake of Sid Meier's Railroads! (2006) by Firaxis Games, written in Rust. It runs on Windows
and macOS and needs the files of the original game.

There are two versions:

- **Classic** follows the rules of the original game with patch 1.1.
- **Extended** is Classic with mod support, custom maps, larger maps, up to 10 AI players and configurable rules. See the
  [**full list of changes**](docs/extended.md).

## Download

You need the original game. On Windows, use the Steam, GOG or disc version. On a Mac, install the Mac version from Steam.

| | Windows | macOS |
|---|---|---|
| **Classic** | [Download](../../releases/latest/download/Railroads-RE-windows.zip) | [Download](../../releases/latest/download/Railroads-RE-macos.zip) |
| **Extended** | [Download](../../releases/latest/download/Railroads-RE-Extended-windows.zip) | [Download](../../releases/latest/download/Railroads-RE-Extended-macos.zip) |

If you are not sure which one to get, start with Classic. Extended is experimental and less tested. You can have both.

The downloads are not signed, so Windows and macOS block them the first time. The
[**installation guide**](docs/getting-the-game-data.md) shows what to click. The keys are listed in
[**Controls**](docs/controls.md). All versions are on the [**Releases**](../../releases) page.

<p align="center">
  <img src="docs/images/a4.jpg" width="820" alt="A blue A4 express engine leaves a British town">
</p>

<p align="center">
  <img src="docs/images/route.jpg" width="270" alt="Choosing the stops of a new train">
  <img src="docs/images/mods.jpg" width="270" alt="The list of mods in the options">
  <img src="docs/images/rivals.jpg" width="270" alt="A game against ten computer rivals">
</p>

*The blue engine is from the SMRI mod.*

## Mods

Extended supports mods that add new engines, cars, goods and industries, or replace the models, textures and sounds of the game.
It can also play custom maps made for the original game.

To install a mod, extract it into its own folder in the mods folder. Custom maps can stay packed as `.7z` files.
If the mod is an installer, such as SMR Intercontinental, put its `.exe` file there. The game loads the mod straight from
that file, so you don't have to install it.

| System | Mods folder |
|---|---|
| Windows | `C:\Users\<name>\Documents\railroads-re-experimental\mods` |
| macOS | `~/Documents/railroads-re-experimental/mods` |

It should look like this:

```
mods/
├── SomeMod/
│   ├── CustomAssets/
│   └── Lists/
├── SomeModSetup.exe
└── SomeMap.7z
```

Turn mods on or off in *Mods & Maps* in the main menu. Changes apply to the next game. Custom maps are under *Player Maps* when
you start a new game.

To create your own mod, see the [**modding guide**](docs/modding.md).

## Mac Steam edition

Extended plays the Mac WebM opening films and menu background directly from the installation.
Choose *A Tycoon's Tale* in Scenario Setup for the holiday map.

<details>
<summary>View full Mac screenshots (3456 × 2169)</summary>

[![A Tycoon's Tale with a decorated tree in the snow](docs/images/mac-santa.webp)](docs/images/mac-santa.webp)

[![Feral opening film](docs/images/mac-opening.webp)](docs/images/mac-opening.webp)

[![Station at the start of the menu film](docs/images/mac-menu.webp)](docs/images/mac-menu.webp)

[![Steam rising behind the trees later in the menu film](docs/images/mac-menu-train.webp)](docs/images/mac-menu-train.webp)

</details>

## Known limitations

- No multiplayer
- No guided tutorial
- English only

## Copyright

Sid Meier's Railroads! © 2006 Take-Two Interactive Software and its subsidiaries. All rights reserved. Developed by Firaxis Games
and published by 2K. Sid Meier's Railroads!, 2K, Firaxis Games and Take-Two Interactive Software are trademarks of Take-Two
Interactive Software, Inc.

railroads-re is a non-commercial fan project. It is not developed, supported or endorsed by Take-Two Interactive, 2K or Firaxis
Games.

This repository and the releases do not contain any files of the original game. All rights to its artwork, music, sounds and other
resources belong to their owners. We do not support any form of illegal use of the original game. You must own a legal copy to
play, which you can buy on [**Steam**](https://store.steampowered.com/app/7600/) or
[**GOG**](https://www.gog.com/en/game/sid_meiers_railroads).

## License

The source code is licensed under the [**GNU General Public License v3.0**](LICENSE). Third-party code is listed in
[**THIRD-PARTY-NOTICES**](THIRD-PARTY-NOTICES.txt).

## Contributing

Bug reports and pull requests are welcome. Press `Ctrl`+`B` in the game to create a bug report and attach it to a
[**new issue**](../../issues/new/choose). To build the project from source, see the [**build instructions**](docs/development.md).

[![CI](https://github.com/gluchy1/railroads-remake/actions/workflows/ci.yml/badge.svg?branch=next)](https://github.com/gluchy1/railroads-remake/actions/workflows/ci.yml)

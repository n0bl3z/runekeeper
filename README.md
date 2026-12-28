**English** · [Русский](README.ru.md) · [简体中文](README.zh-CN.md) · [Español](README.es.md)

# Runekeeper

**Try Elden Ring mods without losing track of your saves and game files.**

[![CI](https://github.com/n0bl3z/runekeeper/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/n0bl3z/runekeeper/actions/workflows/ci.yml)
![Linux x64](https://img.shields.io/badge/Linux-x64-2ea44f?logo=linux&logoColor=white)
![Windows](https://img.shields.io/badge/Windows-no%20build%20yet-lightgrey)
![Rust](https://img.shields.io/badge/Rust-1.100-b7410e?logo=rust&logoColor=white)
![Tauri](https://img.shields.io/badge/Tauri-2-24c8db?logo=tauri&logoColor=white)
![Svelte](https://img.shields.io/badge/Svelte-5-ff3e00?logo=svelte&logoColor=white)
![ME3](https://img.shields.io/badge/ME3-0.14.0-c9a24b)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue)](LICENSE)

Runekeeper is a local mod manager for Elden Ring on Linux, built on [ME3](https://github.com/garyttierney/me3). It is for a legally installed copy of the game. The name is a working title.

> [!IMPORTANT]
> **This is an early preview.** Everything has been tested only against a fake game, fake Steam and test mods. It has **never been run with the real game**. The app interface is currently **in Russian only**.

![Runekeeper home screen](docs/ui-screenshots/1586x992/home.jpg)

<sub>All screenshots show demo data: the mods, numbers and versions are made up. Some buttons are locked because the feature is not ready yet.</sub>

## Features

- **Finds the game** in Steam libraries, or takes a folder you point to, and checks the Proton or Wine environment.
- **Profiles.** Each has its own mods, load order and save file. Switching does not require reinstalling anything.
- **Safe import** from ZIP, 7z or a folder, with a preview before anything is installed. RAR, password-protected and multi-part archives are refused with advice.
- **Conflicts and dependencies.** File overlaps are shown; dependencies are the links you specify yourself.
- **Versions and rollback** for a mod or a whole build, plus file verification and repair.
- **Mod Doctor** collects problems in one place and exports a report without personal data.
- **Safe mode** helps you find the mod that breaks the game, on a copy of the profile with a test save.
- **Save backups** with integrity checks, pinning and restore.
- **ME3 on demand.** A pinned version is downloaded when you press a button, and its hash is checked.

## Screenshots

Demo data.

### Mods and load order

![Mods and load order](docs/ui-screenshots/1586x992/mods.jpg)

### Mod Doctor

![Mod Doctor](docs/ui-screenshots/1586x992/doctor-warnings.jpg)

### Save backups

![Save backups](docs/ui-screenshots/1586x992/saves.jpg)

### Safe mode

![Safe mode](docs/ui-screenshots/1586x992/safe-mode-step.jpg)

## What is ready

“Done” means implemented and checked on test fixtures, **not** on the real game.

| Feature | State |
|---|---|
| Game discovery (Steam, extra libraries, Proton, Wine) | Done |
| ZIP, 7z and folder import | Done |
| Profiles, load order, conflicts | Done |
| Versions, rollback, file verification | Done |
| Mod Doctor, dependencies, safe mode | Done |
| Separate saves, backups, restore | Done |
| Manual deletion of history entries | Done |
| Launch through Steam + Proton and return to Vanilla | Done, not verified with the real game |
| Launch outside Steam through Wine ([details](docs/testing/C02.md)) | **Experimental** |
| Your own proxy DLLs ([details](docs/testing/C04.md)) | **Experimental** |
| Big mods: import and setup | **Experimental**, launch is blocked |
| Downloads from GitHub and Nexus Mods | Planned |
| Export and share builds | Planned |
| Seamless Co-op settings | Planned |
| English interface, installers, signed updates | Planned |
| Windows and Steam Deck support | Planned |

## Platforms

| Platform | State |
|---|---|
| Linux x64 | Main platform. Developed on CachyOS; the window has not been checked on other distributions |
| Windows | No build yet. CI covers building and tests, but launching the game, save operations and ME3 installation are closed |
| SteamOS / Steam Deck | Not verified |

## Installation

**There is no release yet.** The first preview will be **Linux only** (AppImage) and will appear on the [Releases page](https://github.com/n0bl3z/runekeeper/releases). Until then, build from source (see below). Once it is out:

1. Download the AppImage.
2. Make it executable: `chmod +x Runekeeper*.AppImage`.
3. Run it. If it complains about FUSE, add `--appimage-extract-and-run`.

You need Elden Ring installed through Steam with Proton. There is no Windows download.

## Quick start

The buttons are in Russian, so their labels are given here.

1. Open the app. It looks for the game; if it is not found, point it to the folder.
2. Choose the launch environment and create a profile: **Создать профиль**.
3. Install the engine: **Установить ME3…**.
4. Add a mod: **Добавить мод**. Check the preview before installing.
5. Open **Диагностика** (diagnostics) and fix what it reports.
6. Start Steam, press **Играть** (play), pick the account with your saves, agree to the save copy and launch.
7. To play without mods, use the Vanilla profile: the game is started by Steam.

## Building from source

You need Rust 1.100.1 (`rust-toolchain.toml`, picked up by rustup), Node 26.15.0 (`.node-version`), npm 12.2.3 and the [Tauri 2 system dependencies](https://v2.tauri.app/start/prerequisites/) (WebKitGTK 4.1 on Linux).

```sh
git clone https://github.com/n0bl3z/runekeeper.git
cd runekeeper/apps/desktop
npm ci
npm run tauri dev                    # development mode
npm run tauri build -- -- --locked   # release binary: ../../target/release/runekeeper
```

Checks (`test:ui` needs Chromium):

```sh
# apps/desktop
npm run lint && npm run check && npm test && npm run build && npm run test:ui
# repository root (after npm run build)
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

## How your saves and game files are protected

- **Your regular save `ER0000.sl2` is not modified by a modded launch.** A profile gets its own copy, and only after you agree.
- **Backups** are verified by SHA-256. Up to 10 are kept per profile; extra ones are deleted only with your consent, pinned ones never.
- **Restore** first saves a copy of the current state and is refused while the game is running.
- A modded save is never moved back to Vanilla automatically.
- **Game files are not modified.** The one exception is the experimental proxy DLL feature: it places files into the game folder for one launch and removes them afterwards. Recovery after failures is still being fixed, so do not rely on it. While those DLLs are there, do not start the game separately from Steam.
- Modded launches go through ME3 without official online play. This is **not** a promise of protection against bans.

No tool replaces your own copy of an important save. Make one before the first try.

## Big mods

Large overhauls (Reforged, The Convergence and others) can be imported, recognised, configured and versioned. **Launching a build with such a base is currently blocked**: a separate save has not been proven for them. No real releases have been tested and no ready-made recipes are included.

## How the project is organised

The logic lives in Rust crates; the Svelte interface calls it through Tauri commands.

```
apps/desktop/src/          Svelte 5 interface
apps/desktop/src-tauri/    Tauri 2 application and commands
apps/desktop/e2e/          UI and end-to-end checks
crates/er-core/            models, rules, dependencies, safe mode
crates/er-storage/         SQLite and workspace folders
crates/er-platform/        Steam, Proton, Wine and game discovery
crates/er-providers/       archives, import, big mods
crates/er-launch/          launch sessions, saves, ME3 profile
docs/                      requirements, decisions, test reports (in Russian)
```

## Roadmap

| Stage | Contents | State |
|---|---|---|
| 0.0–0.1 | Experiments and MVP: local mods, profiles, launch | Done on fixtures |
| 0.2 | Reliability, Wine, safe mode, proxy DLLs, Flatpak/SteamOS | In progress |
| 0.3 | Sources: GitHub, Nexus Mods, dependency-aware install | Planned |
| 1.0 | Sharing builds, Seamless Co-op, English UI, Steam Deck, installers | Planned |
| Later | Legacy ME2, more sources, merging game parameters and texts | Ideas |

## Contributing

Issues and pull requests are welcome, especially reports from real Linux setups (never attach saves or personal paths). Start with [AGENTS.md](AGENTS.md), [docs/SPEC.md](docs/SPEC.md), [docs/STATUS.md](docs/STATUS.md) and [docs/DESIGN.md](docs/DESIGN.md) (all in Russian), and run the checks above before sending changes.

## Thanks

Runekeeper stands on [ME3](https://github.com/garyttierney/me3) by Gary Tierney and contributors, which does the actual mod loading. Thank you!

## License

The code is under the [MIT License](LICENSE). The bundled fonts are under SIL OFL 1.1 separately: [Noto Sans](apps/desktop/src/assets/fonts/NotoSans-OFL.txt) and [Source Serif 4](apps/desktop/src/assets/fonts/SourceSerif4-OFL.txt).

## Disclaimer

This project is not affiliated with, or endorsed by, FromSoftware or Bandai Namco. Elden Ring is a trademark of its owners.

# NexusDeck Documentation

NexusDeck is a game launcher for Linux and Windows. It brings Steam, Epic Games, GOG, Lutris, your own
Windows/native games and emulated console games into one library, with a desktop interface for mouse
and keyboard and a fullscreen **Big Picture** interface for controllers.

## Contents

| Guide | What it covers |
|---|---|
| [Getting started](getting-started.md) | Installation, dependencies, first launch, updates, where NexusDeck stores its data |
| [Your library](library.md) | Game sources (Steam, Epic, GOG, Lutris, custom), sidebar, search, sorting, collections, the context menu |
| [Game settings](game-settings.md) | Per-game configuration: Wine/Proton runner, prefix, tweaks, Gamescope, DLL overrides, environment variables, profiles, Wine tools |
| [Wine & Proton runners](runners.md) | Runner Manager, downloading GE-Proton, the default runner, installing Windows games from a setup `.exe` |
| [Epic Games](epic-games.md) | Login, installing, downloads, updates, cloud saves, Heroic integration |
| [GOG](gog.md) | Login, installing from GOG's installers, Heroic integration, uninstalling |
| [Emulation](emulation.md) | Supported systems and emulators, ROM folders, Emulator Manager, RetroArch cores, BIOS files, quitting with the controller |
| [Big Picture mode](big-picture.md) | Controller navigation, tabs, the two-level library, on-screen keyboard, game options, quick settings |
| [Save backups](backups.md) | Backing up and restoring game saves |
| [Customization](customization.md) | Theme Centre, launcher configuration, system tray, language |
| [Troubleshooting](troubleshooting.md) | The launch log and solutions to common problems |

## Feature overview

**Library**
- Steam games (installed and not installed), with titles and artwork filled in automatically
- ProtonDB ratings on Linux for Steam, Epic and GOG games
- Epic Games library through [legendary](https://github.com/derrod/legendary): install, pause/resume, update, uninstall, cloud saves
- GOG library: install from GOG's official installers, uninstall, and launch GOG games installed by Heroic
- Epic and GOG games installed by Heroic are detected and launched with Heroic's settings
- Lutris library import
- Custom games: any Windows `.exe` or native executable, or install a game from its setup `.exe`
- Emulated games from ROM folders (23 systems, from NES to Xbox 360)
- Favorites, hidden games, collections (tags), search, sorting, grid and list views
- Automatic playtime tracking

**Running games (Linux)**
- Per-game Wine / Proton runner and prefix, with GE-Proton downloads built in
- DXVK, vkd3d-proton, Esync, Fsync, FSR, BattlEye and Easy Anti-Cheat runtimes, DLL overrides, environment variables
- GameMode, MangoHud and Gamescope support
- Wine tools (winecfg, regedit, task manager, control panel, console) and running any `.exe` inside a game's prefix
- A log of every launch, with login tokens hidden, for troubleshooting

**Big Picture**
- Controller-first fullscreen interface with Xbox, PlayStation and Nintendo button glyphs
- A **Continue** row with the games you played last
- Two-level navigation for stores (installed games first) and emulation (systems, then games)
- On-screen keyboard, game options, per-game properties
- Quick settings: volume, brightness, night light, Wi-Fi, Bluetooth, updates, power options

**Everything else**
- Save backups with automatic safety snapshots
- Theme Centre with presets, a custom theme studio and background patterns
- System tray, start in Big Picture or in the background
- English and Romanian interface
- In-app updates

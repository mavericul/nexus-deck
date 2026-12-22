# NexusDeck Documentation

NexusDeck is a game launcher for Linux and Windows. It brings Steam, Epic Games, GOG, itch.io, Amazon Games, EA, Ubisoft, Battle.net, Lutris, your own
Windows/native games and emulated console games into one library, with a desktop interface for mouse
and keyboard and a fullscreen **Big Picture** interface for controllers.

## Contents

| Guide | What it covers |
|---|---|
| [Getting started](getting-started.md) | Installation, dependencies, first launch, updates, where NexusDeck stores its data |
| [Your library](library.md) | Game sources (Steam, Epic, GOG, Lutris, custom), sidebar, the game page, search, sorting, collections, the context menu |
| [Game settings](game-settings.md) | Per-game configuration: Wine/Proton runner, prefix, tweaks, Gamescope, DLL overrides, environment variables, profiles, Wine tools |
| [Wine & Proton runners](runners.md) | Runner Manager, downloading GE-Proton, the default runner, installing Windows games from a setup `.exe` |
| [Epic Games](epic-games.md) | Login, installing, downloads, updates, cloud saves, Heroic integration |
| [GOG](gog.md) | Login, installing from GOG's installers, cloud saves, updates, Heroic integration, uninstalling |
| [itch.io](itch.md) | Connecting with an API key, installing native and Windows builds, uninstalling |
| [EA app, Ubisoft Connect and Battle.net](ea-ubisoft.md) | Installing the official apps in their own prefix, finding and launching their games |
| [Amazon Games](amazon.md) | Prime Gaming and Amazon Games through nile: login, installing, launching, uninstalling |
| [Emulation](emulation.md) | Supported systems and emulators, ROM folders, Emulator Manager, RetroArch cores, BIOS files, quitting with the controller |
| [Big Picture mode](big-picture.md) | Controller navigation, tabs, the two-level library, on-screen keyboard, game options, quick settings |
| [Save backups](backups.md) | Backing up and restoring game saves, automatic backups before each launch |
| [Dashboard](dashboard.md) | Play statistics and top games, disk usage per game, deleting unused runners and prefixes, system information |
| [Customization](customization.md) | Theme Centre, launcher configuration, system tray, language |
| [Troubleshooting](troubleshooting.md) | The launch log and solutions to common problems |

## Feature overview

**Library**
- Steam games (installed and not installed), with titles and artwork filled in automatically
- ProtonDB ratings on Linux for Steam, Epic and GOG games
- Epic Games library through [legendary](https://github.com/derrod/legendary): install, pause/resume, update, uninstall, cloud saves
- GOG library: install from GOG's official installers, cloud saves, updates, uninstall, and launch GOG games installed by Heroic
- itch.io library with an API key: install native Linux or Windows builds, uninstall
- Amazon Games / Prime Gaming through [nile](https://github.com/imLinguin/nile): install, launch, uninstall
- EA app, Ubisoft Connect and Battle.net: NexusDeck installs the official app in its own prefix and adds the games you install there
- Epic and GOG games installed by Heroic are detected and launched with Heroic's settings
- Lutris library import
- Custom games: any Windows `.exe` or native executable, or install a game from its setup `.exe`
- Emulated games from ROM folders (23 systems, from NES to Xbox 360)
- Favorites, hidden games, collections (tags), search, sorting, grid and list views
- A page for every game: play stats and a per-day chart, recent sessions, HowLongToBeat times, size on disk,
  a description from Steam or PCGamingWiki, save backups and your own notes
- Automatic playtime tracking, with a [Dashboard](dashboard.md) of play statistics and a chart of your top
  games
- A download queue (up to 3 downloads) and an optional speed limit for GOG and GE-Proton downloads
- Desktop shortcuts and "Add to Steam" for any installed game

**Running games (Linux)**
- Per-game Wine / Proton runner and prefix, with GE-Proton downloads built in and a notification when a new
  GE-Proton is released
- Disk usage per game, and deleting unused runners and orphaned prefixes
- DXVK, vkd3d-proton, Esync, Fsync, FSR, BattlEye and Easy Anti-Cheat runtimes, DLL overrides, environment variables
- GameMode, MangoHud and Gamescope support
- Wine tools (Winetricks, winecfg, regedit, task manager, control panel, console) and running any `.exe` inside a game's prefix
- A log of every launch, with login tokens hidden, for troubleshooting

**Big Picture**
- Controller-first fullscreen interface with Xbox, PlayStation and Nintendo button glyphs
- A **Continue** row with the games you played last
- A **Stores** tab (Steam, Epic, GOG, then installed games first), a **Sideloaded** tab (Linux Native,
  Lutris, Wine) and emulation (systems, then games)
- On-screen keyboard, game options, per-game properties
- Quick settings: volume, brightness, night light, Wi-Fi, Bluetooth, updates, power options

**Everything else**
- Save backups with automatic save-folder detection (Ludusavi manifest), safety snapshots, and optional
  backups before every launch
- System information (CPU, GPU, memory, drives, OS) in About
- Theme Centre with presets, a custom theme studio and background patterns
- System tray, start in Big Picture or in the background
- Discord Rich Presence (optional)
- Interface in English, Deutsch, Español, Français, Italiano, Polski, Português, Română and Українська
- In-app updates, with a card that offers **Install now** or **Install later**

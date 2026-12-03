# Your library

## Layout

- **Top bar**: the version (click it for **About**), the **Add Game** menu, search, light/dark mode, **Theme Centre**, the resource
  monitor (CPU, RAM, GameMode), and the **Big Picture** button.
- **Sidebar**:
  - **Library**: Installed, Favorites, Hidden.
  - **Sources**: Steam, Epic Games, GOG Galaxy, Lutris / Wine, Emulation, each with its game count.
  - **Collections**: your tags.
  - **Management**: Dashboard, Runner Manager, Emulator Manager, Launcher Config.
  - **Downloads**: the active Epic download, with pause, resume and cancel, or GOG installation, with cancel,
    and the queued downloads below it.
- **Library area**: the games of the current view, as a grid of cards or as a list.

## Game sources

### Steam

Steam games are detected from your Steam installation (native, `~/.steam`, or the Flatpak version),
including games you own but haven't installed and non-Steam shortcuts you added to Steam.

- Missing titles and artwork are filled in from Steam automatically.
- **Install** on an uninstalled Steam game asks the Steam client to install it. NexusDeck follows the
  installation and marks the game as installed when Steam finishes.
- Steam games launch through the Steam client (`steam://`). Their launch options are set in Steam.
- On Linux, cards show the game's **ProtonDB** rating (Native, Platinum, Gold, Silver, Bronze, Borked).

Refresh with the **Connect** button next to Steam, or right-click Steam → **Resync Library**.

### Epic Games

Log in with the **Login** button next to Epic Games. Your whole Epic library appears, installed or not.
Epic games installed by Heroic are detected too. Everything about Epic is in [Epic Games](epic-games.md).

### Lutris

Games from your Lutris library (`~/.local/share/lutris/pga.db`) are imported and launched through Lutris.
Refresh them with **Scan** next to Lutris / Wine.

### GOG Galaxy

Log in with the **Login** button next to GOG Galaxy. Your whole GOG library appears, installed or not, and
GOG games are installed from GOG's official installers. GOG games installed by Heroic are detected too.
Everything about GOG is in [GOG](gog.md).

### Emulation

Games from your ROM folders. See [Emulation](emulation.md).

### Adding your own games

The **Add Game** menu in the top bar:

| Option | What it does |
|---|---|
| **Add Game** | Add any executable: a Windows `.exe` (run through Wine/Proton on Linux) or a native program or `.sh` script. Fill in the title, the executable, and optionally the runner, prefix, arguments and cover. See [Game settings](game-settings.md). |
| **Install .exe Setup** | Linux only. Install a Windows game from its setup program into a new prefix. See [Runners](runners.md#installing-a-windows-game-from-its-setup). |
| **Import Game Profile (.json)** | Add a game from a profile exported by NexusDeck. See [Game settings](game-settings.md#game-profiles). |
| **Scan ROM folders** | Look for new ROMs in your emulation folders. |

## Finding games

- **Search** (top bar) filters the current view by title as you type.
- **Sort**: by name (A-Z, Z-A) or by source (A-Z, Z-A).
- **View**: grid (cover cards) or list (compact rows). The choice is remembered.
- In a source view (Steam, Epic, Lutris), installed games are listed first and the rest are grouped under
  **Uninstalled Games (Cloud)**.

## Game cards

Each card shows the cover, the title, the runner or emulator, playtime, collections, and a status:
Installed, Uninstalled, Installing %, Starting, Playing, or **Update** when an Epic update is available.

On hover:
- **Play** (or **Stop** while the game runs, **Install** if it's not installed)
- **Settings**: opens the [game settings](game-settings.md)
- **Delete**: removes the game from the library. Tick **Uninstall game** in the dialog to also delete its
  files from disk.
- **Star**: favorite

Playtime is counted automatically, from the moment the game actually starts until it closes, including
games started through Steam, Lutris or a launcher.

## Context menu (right-click a game)

| Item | |
|---|---|
| **Launch Game** | |
| **Update game** | Only when an Epic update is available. See [Epic Games](epic-games.md#updates). |
| **Browse Game Files** | Opens the game's folder in your file manager. |
| **Last launch log** | What happened at the last launch. See [Troubleshooting](troubleshooting.md#the-launch-log). |
| **Run .EXE in Prefix** | Runs another Windows program (a patch, a mod installer, a trainer) inside this game's prefix (Linux). |
| **Wine Tools** | Task Manager, Control Panel, Registry editor, Wine Configuration, Wine console, or a Bash terminal set up for the game's prefix (Linux). |
| **Create Desktop Shortcut** | Puts a shortcut on your desktop (and, on Linux, in the applications menu) that starts the game through NexusDeck. See [Shortcuts](#shortcuts). |
| **Add to Steam** | Adds the game to Steam as a non-Steam game, with its cover. See [Shortcuts](#shortcuts). |
| **Toggle Favorite** | |
| **Fetch Cover Art** | Searches for a cover by title. Uses SteamGridDB when the `STEAMGRIDDB_API_KEY` environment variable is set, otherwise the Steam store. |
| **Manage Collections / Tags** | Add or remove collections (comma-separated), with quick presets. |
| **Hide Game** / **Unhide Game** | Hidden games appear only under **Hidden**. |
| **Export Profile** | Saves the game's configuration as a `.json` profile. |
| **Configure** | Opens the game settings. |
| **Remove from library** | |

## Downloads queue

Epic and GOG downloads run one at a time. Installing or updating another game while a download is running
adds it to the queue (up to **3 downloads** in total, including the running one); queued games appear under
**Up next** in the sidebar's Downloads panel, where **×** removes one. When a download finishes, fails or is
cancelled, the next one starts. A paused Epic download keeps its place: resume or cancel it to continue the
queue.

An optional **Download Speed Limit** is in [Launcher Config → General](customization.md#general). It applies
to GOG installers and GE-Proton downloads, which NexusDeck downloads itself. Epic downloads are made by
legendary, which has no speed limit option.

## Shortcuts

Both shortcuts start NexusDeck with `--launch <game id>`; NexusDeck then starts the game with all its
settings. If NexusDeck is already running, only the game starts.

- **Create Desktop Shortcut**: on Linux, a `.desktop` file in `~/.local/share/applications` (the
  applications menu) and on the desktop, with the game's cover as its icon. On Windows, a `.lnk` on the
  desktop.
- **Add to Steam**: adds the game to every Steam account on the computer as a non-Steam game (Steam's
  `shortcuts.vdf`), with the game's cover and banner as its artwork. **Close Steam first**: Steam rewrites
  that list when it exits and would drop the new entry. NexusDeck refuses while Steam is running, and keeps a
  copy of the original file as `shortcuts.vdf.nexusdeck.bak`. Adding the same game again updates its entry.

When NexusDeck runs from an AppImage, shortcuts point to the AppImage; if you move it, create them again.
Steam games don't offer **Add to Steam**.

Right-clicking a **source** in the sidebar offers **Resync Library** and **Disconnect & Remove**, which
removes that source's games from your library.

## Collections

Collections are tags you assign to games (**Manage Collections / Tags**). Every collection appears in
the sidebar. Hover a collection to **rename** it or **delete** it from all games.

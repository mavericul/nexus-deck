# Your library

## Layout

- **Top bar**: the version (click it for **About**), **Add Game** and its menu, search, **Theme Centre**,
  the resource monitor (CPU and RAM, can be turned off in [Launcher Config](customization.md#interface)),
  and the **Big Picture** button.
- **Sidebar**:
  - **Library**: Installed, Favorites and Hidden, as three tiles with their game counts. Hover a tile to see
    its name.
  - **Stores**: Steam, Epic Games, GOG Galaxy, itch.io, Amazon, EA app, Ubisoft and Battle.net, as tiles in four
    columns with the store's logo and game count. Hover a tile for the store's name. A store you haven't
    connected yet shows a faded logo and a small key (log in) or download (set up) icon: click the tile to
    start. Click the **Stores** heading to collapse or expand the section; NexusDeck remembers your choice.
  - **Sideloaded**, **Linux Native** and **Emulation**. Sideloaded holds your Lutris games and the
    Windows games you added yourself, like the Sideloaded tab in Big Picture.
  - **Collections**: your collections (see [Collections](#collections)).
  - **Management**: Dashboard, Runner Manager, Emulator Manager, Launcher Config.
  - **Downloads**: the active Epic download, with pause, resume and cancel, or GOG installation, with cancel,
    and the queued downloads below it.
- **Library area**: the games of the current view, as a grid of cards or as a list. In **Installed**, with
  no search or filter, it starts with **Continue playing**: up to 4 games you played recently, as wide
  banners with a **Play** button.

### Play history from Steam

For Steam games, NexusDeck also reads the last played date and the total play time that the Steam client
keeps (`userdata/<account>/config/localconfig.vdf`). It reads them every time it starts and when you sync
Steam, so Continue playing and play times are filled in from the first launch, and games you start from
Steam itself show up too. For each game NexusDeck keeps the larger value, so time is never counted twice.
The per-day chart only shows sessions started from NexusDeck.

## Game page

Click a game card (anywhere but its buttons), or **Details** on hover, to open its page:
- a banner with the title, **Play** / **Stop** / **Install**, **Settings**, the game folder and **⋯**
  (the same menu as right-click)
- chips for the source, ProtonDB rating, **HowLongToBeat** time (the main story; hover it for Main + Extras and
  Completionist, click it to open the game on HowLongToBeat), size on disk, runner, GameMode, MangoHud and
  collections
- time played in the last 7 and 30 days, total playtime (with when you last played) and the number of
  sessions (with the average session length)
- a chart of the last 7 or 30 days, one bar per day; click **Last 7 days** or **Last 30 days** to switch.
  The **ⓘ** next to its title explains that sessions are recorded from NexusDeck 1.5.5 on.
- **About**: a short description of the game with its developer, publisher, release date and genres,
  from the Steam store (in your interface language when the game's page is translated) or, for games that are not on
  Steam, from PCGamingWiki. It's saved on your PC for 30 days, so the page doesn't wait for the network
  every time. When a game has no description (for example emulated games), the stats take the whole row.
- **Save backups**: the save folder, the game's backups and the option to back up before each launch.
  See [Save backups](backups.md).
- **Recent sessions**: your last 8 sessions, with the date, start time and length.
- **Notes**: free text for the game (where you left off, settings that work, codes). Saved automatically.

**Back** or **Esc** returns to the library.

## Game sources

### Steam

Steam games are detected from your Steam installation (native, `~/.steam`, or the Flatpak version),
including games you own but haven't installed and non-Steam shortcuts you added to Steam.

- Missing titles and artwork are filled in from Steam automatically.
- **Install** on an uninstalled Steam game asks the Steam client to install it. NexusDeck follows the
  installation and marks the game as installed when Steam finishes.
- Steam games launch through the Steam client (`steam://`). Their launch options are set in Steam.
- On Linux, cards show the game's **ProtonDB** rating (Native, Platinum, Gold, Silver, Bronze, Borked).

Refresh by right-clicking the Steam tile → **Resync Library** (before any game is found, a click on the tile connects Steam).

### Epic Games

Log in with the **Login** button next to Epic Games. Your whole Epic library appears, installed or not.
Epic games installed by Heroic are detected too. Everything about Epic is in [Epic Games](epic-games.md).

### Lutris

Games from your Lutris library (`~/.local/share/lutris/pga.db`) are imported and launched through Lutris.
They appear under **Sideloaded**; refresh them with **Scan** next to it.

### itch.io and Amazon Games

Connect itch.io with an API key and Amazon Games (Prime Gaming) through nile; see [itch.io](itch.md) and
[Amazon Games](amazon.md). EA, Ubisoft and Battle.net games come from their official apps; see
[EA app, Ubisoft Connect and Battle.net](ea-ubisoft.md).

### GOG Galaxy

Log in with the **Login** button next to GOG Galaxy. Your whole GOG library appears, installed or not, and
GOG games are installed from GOG's official installers. GOG games installed by Heroic are detected too.
Everything about GOG is in [GOG](gog.md).

### Linux Native

Native Linux games you added yourself (runner **Linux Native** in their [settings](game-settings.md)), with
a green **NATIVE** badge. **Add** next to Linux Native in the sidebar opens the **Add Game** window. A `.sh`
script without the executable permission is started through `bash`.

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
- **Filters** (next to Sort): narrow the current view by
  - **Type**: Windows (Wine / Proton), Linux native, Steam, emulated;
  - **ProtonDB** rating (Linux);
  - **Genre**: from the game details (Steam / PCGamingWiki). The first time you open Filters, NexusDeck
    fetches the details it doesn't have yet in the background, so genres fill in over a minute or two;
  - **Activity**: played in the last 30 days, not played for 3+ months, never played.

  Options in the same group add up (Gold *or* Platinum); different groups must all match (Steam *and*
  not played for 3+ months). The number next to each option is how many games in the current view have
  it. **Clear filters** removes them all. Filters last until you close NexusDeck.
- **Sort**: by name (A-Z, Z-A), by source (A-Z, Z-A), by last played or by playtime.
- **View**: grid (cover cards) or list (compact rows). The choice is remembered.
- In a source view (Steam, Epic, Lutris), installed games are listed first and the rest are grouped under
  **Uninstalled Games (Cloud)**.

## Game cards

Each card shows the cover, the title (up to 2 lines) and when you last played it with your total hours.
The source, runner or emulator and collections are badges at the bottom of the cover. A status badge
appears only when something is going on: Uninstalled, Installing %, Starting, Playing, or **Update** when an
Epic update is available. The star is shown only on favorites; on other games it appears on hover.

On hover:
- **Play** (or **Stop** while the game runs, **Install** if it's not installed), a big round button
- **Details**: opens the [game page](#game-page)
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
| **Browse Game Files** | Opens the game's folder in your file manager. |
| **Update game** | Only when an Epic or GOG update is available. See [Epic Games](epic-games.md#updates) and [GOG](gog.md#updates). |
| **Last launch log** | What happened at the last launch. See [Troubleshooting](troubleshooting.md#the-launch-log). |
| **Run .EXE in Prefix** | Runs another Windows program (a patch, a mod installer, a trainer) inside this game's prefix (Linux). |
| **Wine Tools** | Winetricks (GUI), Task Manager, Control Panel, Registry editor, Wine Configuration, Wine console, or a Bash terminal set up for the game's prefix (Linux). |
| **Create Desktop Shortcut** | Puts a shortcut on your desktop (and, on Linux, in the applications menu) that starts the game through NexusDeck. See [Shortcuts](#shortcuts). |
| **Add to Steam** | Adds the game to Steam as a non-Steam game, with its cover. See [Shortcuts](#shortcuts). |
| **Toggle Favorite** | |
| **Fetch Cover Art** | Searches for a cover by title. Uses SteamGridDB when the `STEAMGRIDDB_API_KEY` environment variable is set, otherwise the Steam store. |
| **Add to Collection** | Tick or untick the game in any of your collections. **New Collection / Edit...** opens the list of the game's collections (comma-separated), with quick presets. |
| **Hide Game** / **Unhide Game** | Hidden games appear only under **Hidden**. |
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

Collections are tags you assign to games: right-click a game → **Add to Collection**, then tick an
existing collection or choose **New Collection / Edit...** to type new ones. Every collection appears in
the sidebar with its game count; click it to see its games. Hover a collection to **rename** it or
**delete** it from all games.

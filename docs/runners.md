# Wine & Proton runners (Linux)

A **runner** is the Wine or Proton build that runs a Windows game. Each game can use a different runner;
choose it in the [game settings](game-settings.md).

## Runner Manager

Open it from **Management → Runner Manager** in the sidebar.

### Installed Locally

Lists every runner NexusDeck found:

| Location | Runners |
|---|---|
| `/usr/bin/wine` | System Wine |
| `~/.nexusdeck/runners/` | Runners downloaded through NexusDeck |
| `~/.local/share/lutris/runners/wine/` | Lutris Wine builds |
| `~/.steam/root/compatibilitytools.d/` | Proton builds installed for Steam (GE-Proton and others) |

- **Set Default**: the runner used by games that don't have one chosen. **Auto (First available)** picks
  the first runner found.
- **Delete**: removes a runner. Only runners downloaded through NexusDeck can be deleted.

### Download GE-Proton

Lists the latest [GE-Proton](https://github.com/GloriousEggroll/proton-ge-custom) releases from GitHub.
**Install** downloads and unpacks one into `~/.nexusdeck/runners/`, with a progress bar. Downloads are
accepted only from the GE-Proton releases page.

GE-Proton is a good default for most Windows games: it includes DXVK, vkd3d-proton, many game fixes and
media codecs.

### New GE-Proton notification

When a new GE-Proton is released and you don't have it yet, a card appears in the bottom-right corner a few
seconds after NexusDeck starts. **Install** downloads it like the Runner Manager does. With **Make it the
default runner...** checked (the default), the new version also becomes the default runner, and the games
that were set to the previous default runner are moved to it. **Skip this version** hides the card until the
next release.

NexusDeck asks GitHub at most every 6 hours. Turn the notification off in
[Launcher Config → General](customization.md#general).

### Cleaning up old runners

The [Dashboard](dashboard.md#storage--cleanup) lists every GE-Proton / Proton runner with its size, shows
which ones are in use, and deletes the ones you don't need, including those in Steam's
`compatibilitytools.d`.

## Installing a Windows game from its setup

**Add Game → Install .exe Setup** installs a game that comes with a Windows installer (GOG offline
installers, CDs, other stores):

1. Enter the game's name and choose the setup `.exe` and a runner.
2. NexusDeck creates a new prefix in `~/Games/Prefixes/<game name>` (or in the folder set in
   [Launcher Config → Paths](customization.md#paths--libraries)) and starts the installer in it.
   Follow the installer's steps as on Windows.
3. When the installer finishes, NexusDeck looks for the game's executable in the prefix, adds the game
   to your library (with GameMode and MangoHud enabled) and fetches a cover.

If the executable can't be found automatically, add the game with **Add Game** and point it to the
installed `.exe` and the same prefix.

## Running other programs in a game's prefix

Right-click a game → **Run .EXE in Prefix** runs any Windows program inside that game's prefix, with the
game's runner: patches, mod managers, trainers, DirectX or Visual C++ redistributables. **Wine Tools**
in the same menu opens winecfg, regedit, the task manager, the control panel, the Wine console or a Bash
terminal for the prefix.

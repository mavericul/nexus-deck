# Dashboard

Open it from **Management → Dashboard** in the sidebar. It has two tabs.

## Play Stats

- **Last 7 days**, **Last 30 days**, **All time** and **Sessions** (with the average session length).
- **Chart**: a bar per day with the time you played, labelled with the date; today's bar is highlighted.
  It shows the last 7 days by default; click **Last 7 days** or **Last 30 days** above it to switch. The
  choice also applies to the chart on each game's page, until NexusDeck restarts. The **ⓘ** next to the
  chart's title explains that sessions are recorded from NexusDeck 1.5.5 on.
- **Top games**: a donut chart of the 5 games you played most in the selected range (7 or 30 days), with
  the rest grouped as **Other** and the total in the middle. Hover a game in the legend to highlight its
  slice.
- **Most played (all time)**: the games with the most total playtime.
- **Library**: how many games you have, how many are installed and favorited, and how many come from each
  source.

**All time** uses the playtime NexusDeck has always tracked. The daily and weekly numbers need the session
history, which NexusDeck records from version 1.5.5 on: games you played before that count in the totals but
not in the chart. Sessions are stored with each game in your library (the last 500 per game).

## Storage & Cleanup

The first time you open this tab, NexusDeck measures your games; **Rescan** measures again. On large
libraries this can take a moment.

- **Games**, **Prefixes**, **Runners**: the space each one uses, and **Can be freed**: what deleting the
  unused runners and prefixes and the shader cache of uninstalled Steam games would free.
- **Space per game**: the game folder plus its Wine prefix (the second color on the bar). Steam sizes come
  from Steam's own manifests, Epic sizes from legendary; GOG and custom games are measured on disk. Games
  whose folder NexusDeck doesn't know (for example a custom game whose executable is inside its prefix) are
  counted with their prefix.
- **Runners**: everything in `~/.nexusdeck/runners/` and `~/.steam/root/compatibilitytools.d/`. A runner
  is **In use** when a game uses it, it is your default runner, or Steam is set to use it for one of your
  Steam games. The others can be deleted.
- **Wine prefixes**: the prefixes NexusDeck creates in `~/Games/Prefixes` (or the prefix folder chosen in
  [Launcher Config](customization.md#paths--libraries)), including the `GOG` and `Epic` subfolders. A prefix
  that no game in your library uses can be deleted, for example after removing a game from the library
  without uninstalling it.
- **Steam shader cache**: the shaders Steam compiled for each game (`steamapps/shadercache/<appid>`), in all
  your Steam libraries, largest first. Games no longer installed are marked **not installed**. Deleting is
  safe: Steam rebuilds the cache, so the next launch of that game may load longer or stutter for a while.
- **Proton prefixes of uninstalled Steam games**: the `steamapps/compatdata/<appid>` folders Steam keeps
  after you uninstall a game. Games without Steam Cloud may keep their saves here, so back them up first.
  Prefixes of installed games and of non-Steam shortcuts are never listed.

On Windows, where games run without Wine, the tab is called **Storage** and shows only **Games**, the number
of installed games and the space per game.

Deleting asks for confirmation and can't be undone. Saves kept inside a prefix (in its `Documents` or
`AppData`) are deleted with it, so back them up first if you may come back to the game.

## About your system

Click the version in the top bar to open **About NexusDeck**. Below the app details, **About your system**
shows your operating system, kernel and desktop (Linux), processor (cores, threads, maximum clock), graphics
cards (with video memory and driver on Linux), memory and your drives with their free space. Useful to
include when you report a problem.

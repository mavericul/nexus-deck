# EA app, Ubisoft Connect and Battle.net

EA, Ubisoft and Blizzard have no open-source download tools, so NexusDeck works with their official
apps, the same way Heroic and Lutris do: you sign in and install games in the official app, and
NexusDeck finds the installed games, adds them to your library and launches them.

## Linux

1. Click the EA app, Ubisoft or Battle.net tile in the sidebar's Stores section (it shows a download
   icon until it's set up) and confirm.
2. NexusDeck downloads the official installer and installs the app in its own prefix at
   `~/Games/Prefixes/Launchers/EA`, `.../Ubisoft` or `.../BattleNet` (or under the prefix folder chosen
   in **Launcher Config**), with the best runner you have (GE-Proton first). Progress shows in the
   sidebar download panel. The EA app and Battle.net installers open their own window: follow their
   steps. Ubisoft Connect installs silently.
3. The app then starts. Sign in and install your games there, as on Windows.
4. Click the store's tile in the sidebar (or right-click → **Resync Library**): the installed games
   appear in the library with their cover art. NexusDeck also looks for new games every time it starts.

The app itself is in the library too (**EA app**, **Ubisoft Connect**, **Battle.net**), and right-click
on the store → **Open app** starts it, so you can install more games or change settings, also from Big
Picture.

How games start:

- **Ubisoft** games start through Ubisoft Connect (`uplay://launch/<id>`), which signs in and then runs
  the game.
- **Battle.net** games start through Battle.net (`--exec="launch <code>"`), which signs in and then runs
  the game. NexusDeck knows the codes of the Blizzard and Call of Duty games on Battle.net (World of
  Warcraft, Diablo, Overwatch, StarCraft, Hearthstone, Heroes of the Storm, Warcraft III and others);
  for a game it doesn't know, it opens Battle.net, where you press **Play**.
- **EA** games start from their own executable in the EA prefix; the game opens the EA app when it needs
  it.

Battle.net games are found from the uninstall entries Battle.net writes for each game it installs
(publisher Blizzard Entertainment), so a game shows up once Battle.net has finished installing it.

Things to know:

- Only installed games appear, not your whole library, and downloads happen in the official app.
- Ubisoft Connect and Battle.net sometimes stay open after you quit a game, so NexusDeck keeps showing
  the game as running. Close the app (or press **Stop**) to end it.
- The official apps change often and sometimes break under Wine. If one stops working, update GE-Proton
  in **Runner Manager** and pick it in the app's game settings.
- **Uninstall** in NexusDeck doesn't delete these games: uninstall them in the official app, then resync.
  **Disconnect & Remove** only removes them from the library; the prefix stays.

## Windows

Install the EA app, Ubisoft Connect or Battle.net from their official sites as usual. **Scan** on the
store's tile in the sidebar finds the installed games: Ubisoft games from the registry (they start
through `uplay://launch/<id>`), Battle.net games from their uninstall entries in the registry (they start
through `Battle.net.exe --exec="launch <code>"`), EA games from `Program Files\EA Games`.

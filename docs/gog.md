# GOG

NexusDeck shows your whole GOG library, installs games from GOG's official offline installers, and
launches GOG games installed by Heroic.

## Logging in

1. Click the GOG tile in the sidebar's Stores section (it shows a key until you log in).
2. **Open GOG Login Page** opens GOG's sign-in page in your browser. Sign in as usual.
3. GOG then shows an empty page. Copy its whole address from the address bar (it contains `code=`)
   and paste it into the box. Pasting just the code works too.
4. **Authenticate & Fetch Library**.

Every game you own appears in the library with its cover art, installed or not. The session is kept in
`~/.config/nexusdeck/gog_session.json` (readable only by your user) and renewed automatically, so you log in
once.

Once logged in, the **Login** button, or right-click on GOG Galaxy → **Resync Library**, refreshes the
library. **Disconnect & Remove** (right-click on GOG Galaxy) removes GOG games from the library and logs
you out.

## Installing

Click **Install** on a GOG game (or **Install** in Big Picture). NexusDeck:

1. downloads the game's official installer from GOG, with progress in the sidebar download panel;
2. runs it silently:
   - **Linux**: the native Linux version when the game has one, otherwise the Windows installer through
     Wine/Proton (a recent GE-Proton is preferred), in its own prefix at `~/Games/Prefixes/GOG/<game id>`
     (or the prefix folder chosen in **Launcher Config**);
   - **Windows**: the Windows installer. If it asks for administrator rights, Windows shows the usual prompt;
3. deletes the installer files and finds the game's executable from GOG's own launch information.

Games are installed in `~/Games/GOG/<title>`, or in a `GOG` folder inside the games folder chosen in
**Launcher Config**. The English version is installed when available.

Installing another game while one is downloading adds it to the [downloads queue](library.md#downloads-queue).
The optional **Download Speed Limit** from Launcher Config applies to GOG downloads.

The **X** button in the download panel cancels the installation and removes what was installed so far.
GOG installers can't be paused.

DLCs aren't installed automatically: install them with their own installer through
[Run .EXE in Prefix](game-settings.md) in the game's settings.

## Launching

GOG games installed through NexusDeck run like any Windows game: you can change the runner, prefix and
every other option in the [game settings](game-settings.md). On Linux, DXVK is turned on for them by
default. Linux versions start through their
`start.sh`.

## Cloud saves

For Windows games installed through NexusDeck, saves are synced with the GOG cloud, like GOG Galaxy does:

- before the game starts, saves that are newer in the cloud are downloaded;
- after the game closes, saves that are newer on your disk are uploaded.

NexusDeck uses the save locations GOG publishes for each game, inside the game's prefix on Linux. Games
without cloud saves on GOG are skipped. A notification tells you when something was downloaded or uploaded,
or when the sync failed. Turn it off per game with **Sync saves with the GOG cloud** in the game's
settings.

## Updates

A few seconds after startup (and after every GOG sync), NexusDeck compares the installer version of each GOG
game installed through NexusDeck with the one GOG offers now. Games with a newer version show an **Update**
badge; **Update game** in the right-click menu (or in Big Picture's game menu) downloads the new installer
and runs it over the installed game, in the same prefix. Saves aren't touched.

Games installed with NexusDeck 1.5.1 or older didn't record their version: at the first check, the current
version is taken as the installed one, and updates are detected from then on.

## Heroic

GOG games installed by Heroic (`~/.config/heroic/gog_store/installed.json`, including the Flatpak version)
are detected when you sync, and launched with Heroic's prefix and Wine/Proton version. Uninstall them from
Heroic; NexusDeck notices it at the next sync. Heroic also handles their cloud saves and updates.

## Uninstalling

Click the **Delete** button (trash icon) on the game's card, or **Remove from library** in the right-click
menu, and tick **Uninstall game** (in Big Picture: **X → Manage → Uninstall**). NexusDeck deletes the game
folder and its NexusDeck prefix. The game stays in your library, ready to be installed again.

## Not supported

- Cloud saves for native Linux versions (GOG publishes save locations only for Windows and macOS)
- GOG Galaxy achievements and friends

# GOG

NexusDeck shows your whole GOG library, installs games from GOG's official offline installers, and
launches GOG games installed by Heroic.

## Logging in

1. Click **Login** next to GOG Galaxy in the sidebar.
2. **Open GOG Login Page** opens GOG's sign-in page in your browser. Sign in as usual.
3. GOG then shows an empty page. Copy its whole address from the address bar (it contains `code=`)
   and paste it into the box. Pasting just the code works too.
4. **Authenticate & Fetch Library**.

Every game you own appears in the library with its cover art, installed or not. The session is kept in
`~/.config/nexusdeck/gog_session.json` (readable only by your user) and renewed automatically, so you log in
once.

Once logged in, the **Login** button, or right-click on GOG Galaxy → **Resync Library**, refreshes the
library. **Disconnect** removes GOG games from the library and logs you out.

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

The **X** button in the download panel cancels the installation and removes what was installed so far.
GOG installers can't be paused. One GOG game is installed at a time.

DLCs aren't installed automatically: install them with their own installer through
[Run .EXE in Prefix](game-settings.md) in the game's settings.

## Launching

GOG games installed through NexusDeck run like any Windows game: you can change the runner, prefix and
every other option in the [game settings](game-settings.md). On Linux, DXVK is turned on for them by
default. Linux versions start through their
`start.sh`.

## Heroic

GOG games installed by Heroic (`~/.config/heroic/gog_store/installed.json`, including the Flatpak version)
are detected when you sync, and launched with Heroic's prefix and Wine/Proton version. Uninstall them from
Heroic; NexusDeck notices it at the next sync.

## Uninstalling

**Uninstall** deletes the game folder and its NexusDeck prefix. The game stays in your library, ready to be
installed again.

## Not supported (yet)

- GOG cloud saves (use [Save backups](backups.md))
- Automatic game updates: reinstall the game to update it
- GOG Galaxy achievements and friends

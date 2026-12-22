# Epic Games

NexusDeck uses [legendary](https://github.com/derrod/legendary), an open-source Epic Games client, for
logging in, downloading, updating and launching Epic games. Install it first: from your distribution's
packages, with `pip install legendary-gl`, or through the [dependency wizard](getting-started.md#dependency-wizard).

## Logging in

1. Click the Epic Games tile in the sidebar's Stores section (it shows a key until you log in).
2. **Open Epic Login Page** opens the official Epic login in your browser. Log in there.
3. Epic then shows a page with an `authorizationCode`. Copy the code, paste it into NexusDeck and choose
   **Authenticate & Fetch Library**.

Your whole Epic library appears in the library: installed games first, the rest under **Uninstalled
Games (Cloud)**. To refresh it later, right-click Epic Games → **Resync Library**. **Disconnect &
Remove** removes the Epic games from the library.

## Installing games

Click **Install** on an Epic game. The install window shows:

- **Install Base Directory**: the game is downloaded into its own subfolder here. The default comes from
  [Launcher Config → Paths](customization.md#launcher-configuration).
- **Required disk space** and **Available free space**. NexusDeck won't start a download that doesn't
  fit.

**Start Download** begins the download. Progress, speed and the remaining time appear in the
**Downloads** panel at the bottom of the sidebar and on the game's card. From the panel you can:

- **Pause** and **Resume**: the download continues where it stopped, even after restarting NexusDeck.
- **Cancel**: stops the download and deletes the partially downloaded files.

Downloads run one at a time; others wait in the [downloads queue](library.md#downloads-queue).

## Launching games

On Linux, Epic games run through the runner and prefix set in their [settings](game-settings.md). If no
prefix is set, NexusDeck uses `~/Games/Prefixes/Epic/<game>` (or `<folder>/Epic/<game>` when a default
prefix folder is set in [Launcher Config → Paths](customization.md#paths--libraries)). On Windows they run
natively.

**Rockstar games** (Red Dead Redemption 2, GTA V) need the Rockstar Games Launcher and an Epic
ownership check. NexusDeck handles both: it installs the Rockstar launcher into the game's prefix on the
first launch and provides what the ownership check needs, so the game starts instead of showing
"Buy now" in the Rockstar launcher.

## Updates

NexusDeck checks for updates of your installed Epic games in the background, a few seconds after it
starts and after every library resync. When updates are found, a notification tells you how many.

- Games with an update show **Update** instead of **Installed** on their card. Hover it to see the
  installed and the available version.
- Update a game from the right-click menu → **Update game**, or in Big Picture with
  **X → Update game**.
- The update uses the same **Downloads** panel as an installation, with pause and resume.
- **Cancelling an update** keeps the version you had: nothing is deleted.

## Cloud saves

For games that support Epic cloud saves:

- **Before a game starts**, NexusDeck downloads the cloud save if it is newer than the one on your
  computer.
- **After you quit** (including when you stop the game from NexusDeck), it uploads your save if it is
  newer than the one in the cloud.

legendary decides which save is newer by date. You get a notification only when a save was downloaded or
uploaded, or when something failed. Launching an Epic game takes a few seconds longer while the cloud is
checked.

**Turn it off for a game** in its settings: **Sync saves with the Epic cloud**.

legendary finds the save folder from the game's Wine prefix. NexusDeck writes the prefix into legendary's
configuration (`~/.config/legendary/config.ini`) for games whose save folder legendary doesn't know yet.
Games whose save location can't be worked out are skipped without an error.

## Games installed by Heroic

Epic games you installed with [Heroic](https://heroicgameslauncher.com/) appear in your library
automatically and launch with the runner, prefix and settings you chose in Heroic (through `umu-run`
with Proton, as Heroic does, when it is installed).

Updates and cloud saves of these games stay with Heroic: NexusDeck's update check and save sync cover
only the games it installed itself.

## Uninstalling

Click the **Delete** button (trash icon) on the game's card when you hover it, or **Remove from library**
in the right-click menu, and tick **Uninstall game**. NexusDeck uninstalls the game through legendary and
deletes its files; the game stays in your library under **Uninstalled Games (Cloud)**, ready to be installed
again. In Big Picture, use **X → Manage → Uninstall**.

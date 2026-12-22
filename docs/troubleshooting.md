# Troubleshooting

## Before a game starts

NexusDeck checks a few things first, so a game doesn't just fail to start without a word:

- **The game's file is gone** (moved, deleted, or on a drive that isn't mounted): the game doesn't start
  and the message shows the path. Choose the file again in the game's settings, or reinstall the game.
- **The runner was removed** (for example a GE-Proton you deleted in the Runner Manager): choose another
  runner in the game's settings.
- **Less than 1 GB free** on the drive of the game's prefix (or of the game, if it has none): you get a
  warning, and the game still starts. Saves and shader caches need room to be written.

Games started through Steam, Epic (legendary) or Lutris are left to them.

## The launch log

Every launch is recorded. When a game doesn't start, crashes, or behaves oddly, start here.

- **Desktop**: right-click the game → **Last launch log**.
- **Big Picture**: **X** → **Manage** → **Last launch log**.
- When a launch fails, the error notification tells you where to find the log.

The log contains:

- the game and the time it started;
- the exact command (Wine, Proton/umu-run, legendary, the emulator, Gamescope…) and working folder;
- the environment variables NexusDeck set or removed;
- everything the game, Wine or the emulator printed;
- how the process ended (exit code or signal), or the error if the launch failed before anything started.

**Copy** puts the log on the clipboard and **Open file** opens it in your text editor. Login data (Epic
`-AUTH_PASSWORD`, `-epicusername`, tokens, authorization headers) is replaced with `<hidden>`,
so you can share the log safely. Logs are kept in `~/.local/share/nexusdeck/logs/`, one per game, limited
to 4 MB and replaced at every launch.

## Common problems

### A Windows game doesn't start or crashes (Linux)

1. Check the launch log for the last lines before the crash.
2. Try another runner, preferably a recent GE-Proton ([Runners](runners.md)).
3. DirectX 12 games need **vkd3d-proton** (on by default); DirectX 9–11 games usually run better with
   **DXVK**. See [Game settings](game-settings.md#advanced-options--wine-tweaks-linux).
4. Missing runtimes (Visual C++, .NET) can be installed into the prefix with **Run .EXE in Prefix** or
   **Wine Tools → Winetricks** in the right-click menu.
5. Check the game on [ProtonDB](https://www.protondb.com) for game-specific tips.

### "`legendary` is not installed"

Install legendary (`pip install legendary-gl` or your distribution's package), or use the
[dependency wizard](getting-started.md#dependency-wizard).

### An Epic game shows "Buy now" in the Rockstar launcher

Launch Rockstar games (Red Dead Redemption 2, GTA V) from NexusDeck, which sets up the ownership check. If
you installed them with Heroic, make sure Heroic's settings for the game work in Heroic first: NexusDeck
uses them.

### Epic cloud saves aren't synced

- Check that the game supports cloud saves on Epic.
- Look for lines starting with `[NexusDeck] salvări Epic` in the terminal output (when NexusDeck is
  started from a terminal): they show legendary's answer.
- Games whose save location legendary can't work out are skipped.
- Games installed through Heroic are synced by Heroic, not NexusDeck.

### A DirectX game doesn't start with DXVK off ("d3d9.dll not found", c0000135)

Without DXVK, Wine draws DirectX 9–11 through wined3d, which needs Wine's vkd3d libraries. NexusDeck copies
them from the Proton runner into the game's prefix at every launch. If the error stays, turn on **Enable
DXVK** in the game's settings, which is faster anyway.

### A GOG installation fails

- The error notification tells you at which step it failed. If the installer finished but the game's
  executable wasn't found, the installer most likely failed inside Wine: install a recent GE-Proton
  ([Runners](runners.md)), which NexusDeck prefers for installers, and try again.
- If the GOG session has expired, log in again with the **Login** button.
- Make sure the games folder has room for both the installer and the installed game.

### An emulated game doesn't start

- **The emulator closes immediately**: open the launch log. A missing BIOS, core or firmware is the most
  common cause; the [Emulator Manager](emulation.md#emulator-manager) shows what's missing for each system.
- **Flatpak emulators**: NexusDeck gives them access to the ROM folder for each launch. If your ROMs are
  elsewhere, make sure the system's ROM folder is set correctly.
- **xemu asks for its system files at every start**: give the Flatpak permanent access to the folder
  holding them, then choose them again in xemu (see [Emulation](emulation.md#bios-files)), and close xemu
  normally so it saves its settings.
- **RetroArch core missing**: **Install core** in the Emulator Manager.

### MangoHud doesn't show in a Flatpak emulator

Flatpak apps need the MangoHud extension from Flathub:

```bash
flatpak install --user flathub org.freedesktop.Platform.VulkanLayer.MangoHud
```

GameMode can't reach into Flatpak apps through `gamemoderun`; RetroArch has its own GameMode option
(**Settings → Power Management → GameMode**).

### Select + Start doesn't close the emulator

- RetroArch: the combo is pressed together, not held.
- Other emulators: hold both buttons for about 1.5 seconds. On Windows this works with controllers seen
  as Xbox controllers (XInput); a PlayStation controller needs Steam Input or DS4Windows.
- Your user needs read access to the controller (`/dev/input/event*`). On desktop distributions this is
  granted automatically for game controllers.

### The interface feels slow

Turn on **Performance Mode** in **Launcher Config → Interface**. It turns off blur, translucent panels, glow and animations.

### The dependency wizard keeps opening

It opens at startup while a dependency is missing. Install it, or tick **Don't show automatically on
startup**.

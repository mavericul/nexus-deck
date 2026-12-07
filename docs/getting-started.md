# Getting started

## Installation

Download the latest release from the [Releases](https://github.com/mavericul/nexus-deck/releases) page:

- **Linux**: the `.AppImage`. Make it executable (`chmod +x NexusDeck-*.AppImage`) and run it. It adds
  itself to the application menu (turn this off in **Launcher Config → General**).
- **Arch / CachyOS**: the `PKGBUILD` attached to the release (`makepkg -si`), or the `.tar.gz` archive.
- **Windows 10 / 11**: the `-setup.exe` installer (Start Menu entry, uninstaller), or the portable `.zip`.

Coming from NexusDeck 1.x: install 2.0 next to it. On the first start, 2.0 finds your library and
playtime (and on Linux your theme and settings too). 1.x doesn't update itself to 2.0.

NexusDeck allows only one running instance. Starting it again brings the existing window to the front.

## Dependencies (Linux)

NexusDeck itself needs nothing extra, but several features rely on tools from your distribution:

| Tool | Needed for |
|---|---|
| `wine` | Running Windows games and installers |
| `winetricks` | Installing DLLs and runtimes into a game's prefix |
| `gamemode` | Feral GameMode (CPU/GPU performance mode while playing) |
| `mangohud` | The in-game FPS and hardware overlay |
| `legendary` | Epic Games: library, downloads and launching |
| `umu-run` (optional) | Running Epic games through Proton with game-specific fixes, and Xenia (Xbox 360) for Windows |
| `gamescope` (optional) | Running a game inside Gamescope |
| `flatpak` (optional) | Installing emulators from the Emulator Manager |

### Dependency wizard

**Launcher Config → General → System Dependencies Wizard** (or **Settings → System → Check Dependencies**
in Big Picture) detects your distribution and package manager, shows which of Wine, Winetricks, GameMode,
MangoHud and Legendary are installed, and can install the missing ones. Installation asks for your
password once, through Polkit (`pkexec`). The wizard also shows the equivalent terminal command, which you
can copy and run yourself. It opens automatically at startup while something is missing; tick
**Don't show automatically on startup** to stop that.

## First launch

1. **Steam and Lutris** games are found automatically. To refresh them later, use the button next to Steam
   or Lutris in the sidebar, or right-click the source and choose **Resync Library**.
2. **Epic Games**: click **Login** next to Epic Games in the sidebar. See [Epic Games](epic-games.md).
3. **GOG**: click **Login** next to GOG Galaxy. See [GOG](gog.md).
4. **Your own games**: **Add Game** in the top bar. See [Your library](library.md#adding-your-own-games).
5. **Emulation**: click **Setup** next to Emulation in the sidebar. See [Emulation](emulation.md).

## Updating NexusDeck

NexusDeck checks GitHub Releases for new versions. Open **Launcher Config → General → Application
Updates** (or **Settings → System** in Big Picture), then choose **Download & Install**. NexusDeck
restarts with the new version.

Download & Install works for the Linux AppImage and for the Windows version installed with the setup.
The `.tar.gz`, the PKGBUILD and the portable Windows `.zip` open the release page instead.

## Where NexusDeck stores data

**Linux:**

| Path | Contents |
|---|---|
| `~/.config/nexusdeck/games.json` | Your library and every game's settings |
| `~/.config/nexusdeck/emulation.json` | ROM folder and emulator choices per system |
| `~/.config/nexusdeck/backups/` | Save backups, one folder per game |
| `~/.local/share/nexusdeck/logs/` | The last launch log of each game |
| `~/.nexusdeck/runners/` | Wine / Proton runners downloaded through NexusDeck |
| `~/.local/share/nexusdeck/prefixes/` | Prefixes for Windows emulators run through Wine (Xenia) |
| `~/Games/Prefixes/<game>` | Prefixes created by the setup installer |
| `~/Games/Prefixes/Epic/<game>` | Default prefixes of Epic games |
| `~/.config/nexusdeck/gog_session.json` | Your GOG login |
| `~/Games/GOG/<title>` | GOG games installed through NexusDeck |
| `~/Games/Prefixes/GOG/<game id>` | Prefixes of GOG games |

**Windows:** the same files live under `%APPDATA%\nexusdeck\`.

Interface preferences such as the theme, language, view mode and Big Picture settings are stored by the
interface itself and survive updates.

## Linux and Windows

NexusDeck runs on both, but some features exist only on Linux, where games run through Wine or Proton:

- Runners, Wine prefixes, Wine tools and Wine tweaks (on Windows, games run natively)
- GameMode, MangoHud and Gamescope
- ProtonDB ratings
- Big Picture quick settings for volume, brightness, Wi-Fi, Bluetooth and dependencies
- Installing emulators from Flathub
- **Add Game → Install .exe Setup**, the **Performance** tab and the default Wine prefix folder in Launcher
  Config, and the runners and prefixes in the [Dashboard](dashboard.md#storage--cleanup)

On Windows these options are hidden, and texts that differ (for example launch scripts, which run through
`cmd`) show the Windows version.

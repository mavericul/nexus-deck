# Game settings

Open a game's settings with the **Settings** button on its card, **Configure** in the right-click menu,
or **Properties** in [Big Picture](big-picture.md#properties). Changes are saved when you click
**Save Changes**.

## Basic settings

| Setting | |
|---|---|
| **Game Title** | The name shown in the library. |
| **Executable File** | The `.exe` (Windows games, run through Wine/Proton on Linux), a native program, or a `.sh` script. For Steam, Lutris and emulated games this is set automatically. |
| **Wine / Proton Runner Version** | Which Wine or Proton build runs the game (Linux). See [Runners](runners.md). Choose **Linux Native** for a native Linux game (a binary, a `.sh` script or an AppImage): it starts directly, without Wine, and the Wine prefix, the Wine tweaks and the DLL overrides are hidden. Picking an executable that isn't an `.exe` selects **Linux Native** by itself. Hidden for emulated games. |
| **Wine Prefix** | The folder that acts as the game's Windows installation (Linux). Leave empty for the default. Hidden for emulated games. |
| **Launch Arguments** | Extra arguments for the game, for example `-dx11 -nolauncher`. Quotes group arguments with spaces. For emulated games, the arguments go to the emulator, before the ROM. |
| **Cover Image URL** | The cover shown on the card. |
| **Enable GameMode** | Runs the game through `gamemoderun` (Linux, needs GameMode installed). |
| **Enable MangoHud** | Shows the MangoHud overlay in the game (Linux, needs MangoHud installed). |
| **Sync saves with the Epic cloud** | Epic games only. See [Epic Games](epic-games.md#cloud-saves). |
| **Sync saves with the GOG cloud** | GOG games installed through NexusDeck only. See [GOG](gog.md#cloud-saves). |

GameMode and MangoHud also have global master switches in [Launcher Config](customization.md#performance)
and in Big Picture's quick settings: when one is off, no game uses it.

Emulated games have their own **Emulation** section with the emulator and the RetroArch core. See
[Emulation](emulation.md#per-game-emulator-and-core).

## Advanced Options & Wine Tweaks (Linux)

| Option | What it does |
|---|---|
| **Enable DXVK** | Runs Direct3D 9, 10 and 11 through Vulkan. NexusDeck installs the DXVK files into the prefix from your runner (for example GE-Proton) or from the Lutris runtime, and sets the matching DLL overrides. |
| **vkd3d-proton** | Runs Direct3D 12 through Vulkan. **On by default**, as in Lutris: many recent games need it to start. |
| **Enable Esync** / **Enable Fsync** | Wine synchronization methods that reduce CPU overhead. Fsync needs kernel support. |
| **FSR Upscaling** | AMD FidelityFX Super Resolution through Wine's fullscreen upscaling (Proton / GE-Proton). |
| **BattlEye Runtime** / **Easy Anti-Cheat** | Enables the Proton runtimes for games that use these anti-cheats (and support Linux). |

### Gamescope

Runs the game inside [Gamescope](https://github.com/ValveSoftware/gamescope), Valve's micro-compositor.
The options are visible but inactive until **Enable Gamescope** is ticked.

| Option | |
|---|---|
| **Enable HDR (Experimental)** | HDR output through Gamescope. |
| **Game Resolution** | The resolution the game renders at, as `WIDTHxHEIGHT` (default `1920x1080`). |
| **Window Mode** | Fullscreen (default), Borderless or Windowed. |
| **Framerate Limiter** | Caps the frame rate. Empty means unlimited. |

### DLL Overrides

Choose how Wine loads specific DLLs: `n,b` (native, then built-in), `b,n`, `n` or `b`. Example:
`xinput1_3` = `n,b`. Your overrides take priority over the ones NexusDeck sets for DXVK and vkd3d-proton.

### Windows components (Winetricks)

Many games need Microsoft libraries that Wine doesn't ship: Visual C++ runtimes, .NET, DirectX pieces,
fonts. Pick them here and **Install** puts them into the game's prefix with
[Winetricks](https://github.com/Winetricks/winetricks), using the game's runner, without any windows to
click through.

- The list has the usual ones: `vcrun2022` (Visual C++ 2015–2022), `vcrun2013`, `vcrun2010`, `vcrun2008`,
  `dotnet48`, `dotnetdesktop6`, `d3dcompiler_47`, `d3dx9`, `corefonts`, `xact`, `physx` and `xna40`.
  Anything else Winetricks knows goes in the text field (for example `xinput dinput8`).
- A check mark shows what is already in the prefix (read from its `winetricks.log`). Other components
  installed there are listed under the grid.
- A hint from the game's error: `MSVCP140.dll` or `VCRUNTIME140.dll` missing → `vcrun2022`;
  `mscoree.dll` → `dotnet48`; `d3dcompiler_47.dll` → `d3dcompiler_47`; `XINPUT1_3.dll` or
  `d3dx9_43.dll` → `d3dx9`.
- It can take several minutes (.NET especially). You can close the window meanwhile; a notification
  tells you when it's done. If it fails, the message names the file with Winetricks' full output.

It needs `winetricks` installed (the [dependency wizard](getting-started.md#dependency-wizard) offers it) and a prefix
set for the game.

### Environment Variables

Any variable to set for the game, for example `DXVK_HUD` = `fps`. Variables also reach emulators
installed as Flatpak.

## Launch Scripts

Two shell commands per game, in the advanced options:

- **Before launch**: runs before the game starts; NexusDeck waits for it to finish (up to 2 minutes). Its
  output appears in the [launch log](troubleshooting.md#the-launch-log). Examples: mount a network drive,
  start a VPN, sync mods.
- **After the game closes**: runs when the game session ends, including when you stop the game from
  NexusDeck (up to 5 minutes). Examples: unmount, back up saves, send a notification.

The commands run through `sh -c` on Linux and `cmd /C` on Windows, with these variables:

| Variable | |
|---|---|
| `NEXUSDECK_GAME_ID` | The game's ID in NexusDeck |
| `NEXUSDECK_GAME_TITLE` | The game's title |
| `NEXUSDECK_GAME_EXE` | The executable (or ROM) |
| `NEXUSDECK_WINEPREFIX` | The game's Wine prefix, if it has one |

A command that fails doesn't stop the game from launching. Scripts are not included in exported
[profiles](#game-profiles), so a shared profile can't run commands on someone else's computer.

## Game profiles

A profile is a `.nexusprofile.json` file with a game's configuration: the runner (by name), launch
arguments, Wine tweaks, DLL overrides and environment variables, GameMode / MangoHud, Gamescope settings,
the cover and collections. Paths on your disk (executable, prefix) are not included, so profiles can be
shared.

- **Export Profile** (in the game's settings window) saves the profile.
- **Import Profile** (in the game's settings window) applies a profile to the current game.
- In the **Add Game** window, **Import Profile** fills in a new game from a profile; you then pick its
  executable.

When an imported profile contains variables that can change how programs are loaded (`LD_PRELOAD`,
`LD_LIBRARY_PATH`, `PATH` and similar), NexusDeck points them out, since a profile from someone else
could use them to run unwanted code.

## Wine tools (Linux)

From the right-click menu of a game:

- **Run .EXE in Prefix**: runs any Windows program inside the game's prefix, with the game's runner.
  Useful for patches, mod installers or redistributables.
- **Wine Tools**: Winetricks (its graphical interface, for installing DLLs and runtimes), Wine Task
  Manager, Control Panel, Registry editor (regedit), Wine Configuration (winecfg), the Wine console, or a
  Bash terminal with `WINEPREFIX` already set for the game.

## How a game is launched (Linux)

For a Windows game, NexusDeck:

1. picks the runner you chose (or the default one) and the game's prefix;
2. installs DXVK / vkd3d-proton into the prefix when needed and builds the DLL overrides;
3. applies Esync, Fsync, FSR, the anti-cheat runtimes, asynchronous shader compilation
   ([Launcher Config](customization.md#performance)) and your environment variables;
4. wraps the game with GameMode, MangoHud and Gamescope if enabled;
5. removes variables that NexusDeck's own process carries (from the AppImage) so they can't break the
   game;
6. writes everything to the [launch log](troubleshooting.md#the-launch-log).

If the runner you chose no longer exists, the launch stops with an error instead of silently using
another one.

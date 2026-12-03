# Emulation

NexusDeck turns your ROM folders into a game library and starts each game in the right emulator, in
fullscreen. It doesn't include emulators or games: it finds the emulators you have (or installs them from
Flathub) and the ROMs you put in your folders.

## Quick start

1. Click **Setup** next to **Emulation** in the sidebar (or **Management → Emulator Manager**).
2. Install an emulator, for example **RetroArch**, which covers most systems.
3. Click **Create missing folders**. NexusDeck creates `~/ROMs/<system>` for every system.
4. Click **Install all missing cores** to download the RetroArch cores.
5. Copy your games into the matching folders (for example `~/ROMs/snes`, `~/ROMs/psx`).
6. Click **Scan ROMs**. Your games appear under **Emulation** and in the Big Picture **Emulation** tab.

## Supported systems

The folder names follow the ES-DE / RetroDECK convention, so existing ROM collections work as they are.

| System | Folder | File types | Emulators (in order of preference) | RetroArch cores | BIOS |
|---|---|---|---|---|---|
| Nintendo Entertainment System | `nes` | .nes, .fds, .unf, .unif, .zip, .7z | RetroArch | mesen, nestopia, fceumm | — |
| Super Nintendo | `snes` | .sfc, .smc, .fig, .swc, .bs, .zip, .7z | RetroArch | snes9x, bsnes, bsnes_hd_beta | — |
| Nintendo 64 | `n64` | .n64, .z64, .v64, .zip, .7z | RetroArch | mupen64plus_next, parallel_n64 | — |
| Game Boy | `gb` | .gb, .zip, .7z | RetroArch | gambatte, sameboy, mgba | — |
| Game Boy Color | `gbc` | .gbc, .zip, .7z | RetroArch | gambatte, sameboy, mgba | — |
| Game Boy Advance | `gba` | .gba, .zip, .7z | RetroArch | mgba, vba_next, vbam | — |
| Nintendo DS | `nds` | .nds, .zip, .7z | melonDS, RetroArch | melondsds, melonds, desmume | — |
| Nintendo GameCube | `gc` | .iso, .gcm, .rvz, .gcz, .ciso | Dolphin, RetroArch | dolphin | — |
| Nintendo Wii | `wii` | .iso, .wbfs, .rvz, .gcz, .wad | Dolphin, RetroArch | dolphin | — |
| Nintendo Wii U | `wiiu` | .wud, .wux, .wua, .rpx | Cemu | — | — |
| Nintendo Switch | `switch` | .nsp, .xci | Ryujinx | — | keys + firmware |
| PlayStation | `psx` | .cue, .chd, .pbp, .m3u, .ecm | DuckStation, RetroArch | swanstation, mednafen_psx_hw, pcsx_rearmed | required |
| PlayStation 2 | `ps2` | .iso, .chd, .cso, .gz, .bin | PCSX2 | — | required |
| PlayStation 3 | `ps3` | .iso | RPCS3 | — | firmware |
| PlayStation Portable | `psp` | .iso, .cso, .pbp, .chd | PPSSPP, RetroArch | ppsspp | — |
| Sega Mega Drive / Genesis | `megadrive` | .md, .gen, .smd, .bin, .zip, .7z | RetroArch | genesis_plus_gx, picodrive | — |
| Sega Master System | `mastersystem` | .sms, .zip, .7z | RetroArch | genesis_plus_gx, picodrive | — |
| Sega Game Gear | `gamegear` | .gg, .zip, .7z | RetroArch | genesis_plus_gx | — |
| Sega CD | `segacd` | .cue, .chd, .m3u | RetroArch | genesis_plus_gx, picodrive | required |
| Sega Saturn | `saturn` | .cue, .chd, .m3u | RetroArch | mednafen_saturn, yabasanshiro, kronos | required |
| Sega Dreamcast | `dreamcast` | .cdi, .gdi, .chd, .m3u | RetroArch | flycast | — |
| Microsoft Xbox | `xbox` | .iso, .xiso | xemu | — | system files |
| Microsoft Xbox 360 | `xbox360` | .iso, .xex, .zar | Xenia | — | — |

## Emulators

| Emulator | Flathub ID | Launched with |
|---|---|---|
| RetroArch | `org.libretro.RetroArch` | `-L <core> -f <rom>` |
| DuckStation | `org.duckstation.DuckStation` | `-fullscreen -batch -- <rom>` |
| PCSX2 | `net.pcsx2.PCSX2` | `-fullscreen -batch -- <rom>` |
| RPCS3 | `net.rpcs3.RPCS3` | `--no-gui <rom>` |
| PPSSPP | `org.ppsspp.PPSSPP` | `--fullscreen <rom>` |
| Dolphin | `org.DolphinEmu.dolphin-emu` | `-b -e <rom>` |
| Cemu | `info.cemu.Cemu` | `-f -g <rom>` |
| Ryujinx | `io.github.ryubing.Ryujinx` | `--fullscreen <rom>` |
| melonDS | `net.kuribo64.melonDS` | `-f <rom>` |
| xemu | `app.xemu.xemu` | `-full-screen -dvd_path <rom>` |
| Xenia Canary | — (manual install) | `--fullscreen <rom>` |

### How emulators are found

NexusDeck looks for emulators every time the Emulator Manager opens, in this order:

1. **The executable you chose**: the folder button next to each emulator lets you pick its executable
   yourself, for emulators installed anywhere else. The ✕ button next to a chosen emulator returns to
   automatic detection.
2. **`PATH`**: distribution packages and the AUR on Linux (`retroarch`, `duckstation-qt`, `pcsx2-qt`,
   `dolphin-emu`, `rpcs3`, `PPSSPPSDL`, `cemu`, `Ryujinx`, `melonDS`, `xemu`, `xenia_canary`), Scoop on
   Windows.
3. **Flatpak** (Linux): system-wide and per-user installations.
4. **Usual install folders**:
   - **Windows**: `C:\RetroArch-Win64`, `Program Files`, `Program Files (x86)`, `%LOCALAPPDATA%` and
     `%LOCALAPPDATA%\Programs`, Scoop's `apps` folder, `C:\Emulators`, `C:\Emulation`, `C:\Games`, and
     your `Emulation`, `Emulators`, `Games`, `Desktop`, `Downloads` and `Documents` folders, including
     subfolders, for portable emulators you just unpacked. The Windows executable names are recognized
     (for example `duckstation-qt-x64-ReleaseLTCG.exe`, `PPSSPPWindows64.exe`, `Dolphin.exe`).
   - **Linux**: `xenia_canary.exe` in `~/Applications`, `~/AppImages`, `~/.local/bin`, `~/Emulation/tools`,
     `~/Desktop`, `~/Games`, `~/.local/share/xenia` or `~/Emulation`, including one level of subfolders
     (for example `~/Applications/xenia/xenia_canary.exe`).
5. **AppImage** (Linux): in `~/Applications`, `~/AppImages`, `~/.local/bin`, `~/Emulation/tools` or
   `~/Desktop`, when the file name contains the emulator's name (for example `PCSX2-v2.2.0.AppImage`).

**RetroArch** keeps its cores, `system` folder (BIOS) and settings next to its executable on Windows and
in portable installations (with `retroarch.cfg` next to the executable); NexusDeck uses that folder in
those cases, and `~/.config/retroarch` (or the Flatpak's folder) otherwise. **DuckStation** and **PCSX2**
use `Documents\DuckStation\bios` and `Documents\PCSX2\bios` on Windows, or a `bios` folder next to the
executable in portable mode.

### Installing from Flathub

On Linux, emulators that aren't installed have an **Install** button in the Emulator Manager. NexusDeck installs
them for your user from Flathub (`flatpak install --user`), adding the Flathub remote if needed, and shows
the progress. This needs `flatpak` on your system.

**Xenia** has no Flatpak. Download Xenia Canary from its GitHub page and unpack it into
`~/Applications/xenia`: either the Linux build or `xenia_canary.exe`. NexusDeck runs the Windows build
through `umu-run` (Proton) if installed, or Wine otherwise, in its own prefix
(`~/.local/share/nexusdeck/prefixes/xenia`).

## Emulator Manager

- **ROM folder**: the root folder for all systems (default `~/ROMs`). **Browse** to change it.
- **Emulators**: installed emulators (with how they're installed: Native, Flatpak, AppImage, Wine, or
  *chosen manually*), install buttons for the rest on Linux, and the button for choosing each emulator's
  executable.
- **Systems**: one row per system with its folder and the emulator used. The dropdown changes the
  emulator for the whole system. Warnings appear when something is missing:
  - *no emulator installed*;
  - *RetroArch core missing*, with an **Install core** button;
  - *BIOS missing*, with **Import BIOS** and an explanation of how to get the BIOS legally.
- **Create missing folders**: creates the folder of every system.
- **Install all missing cores**: downloads the missing RetroArch cores, one after another.
- **Scan ROMs**: adds new games, updates existing ones and marks games whose files are gone as not
  installed.

### RetroArch cores

Cores are downloaded from the official libretro buildbot into the cores folder of the RetroArch you have
(the Flatpak's own folder for the Flatpak). If the preferred core of a system isn't available, the next
one in its list is tried.

### BIOS files

The BIOS is the console maker's copyrighted code, so NexusDeck can't download it. The legal way is to dump
it from a console you own. **Import BIOS** copies the file you choose into the folder of the emulator used
for that system, and gives it the exact file name the emulator looks for when it matches one of the
accepted names regardless of upper or lower case.

| System | Accepted files | Where it goes |
|---|---|---|
| PlayStation | `scph5501.bin` (USA, recommended), `scph5500.bin` (Japan), `scph5502.bin` (Europe), `scph1001.bin`, `scph7001.bin`, `scph101.bin`, `ps1_rom.bin` | RetroArch `system/` or DuckStation's `bios/` |
| PlayStation 2 | any name | PCSX2's `bios/` |
| Sega CD | `bios_CD_U.bin`, `bios_CD_E.bin`, `bios_CD_J.bin` | RetroArch `system/` |
| Sega Saturn | `sega_101.bin`, `mpr-17933.bin`, `saturn_bios.bin` | RetroArch `system/` |

Other emulators handle their own system files:

- **xemu** (Xbox) asks for the MCPX boot ROM, the BIOS (flash) and the hard disk image on its first start.
  With the Flatpak, give it permanent access to the folder holding those files first, otherwise it forgets
  them on the next start:
  ```bash
  flatpak override --user --filesystem=~/Emulation/bios/xbox app.xemu.xemu
  ```
- **RPCS3** (PS3) needs the PS3 firmware: download `PS3UPDAT.PUP` from the official PlayStation website
  and install it in RPCS3 with **File → Install Firmware**.
- **Ryujinx** (Switch) needs `prod.keys` and the firmware, installed from its own menu.

## Your emulated library

- **Desktop**: the **Emulation** view has one section per system, with the emulator used and an
  **Open folder** button. Systems that have an emulator but no games yet are shown as cards with their ROM
  folder, so you know where to put your games. Filter chips at the top show one system at a time.
- **Big Picture**: the **Emulation** tab shows your systems first, then the games of the system you pick.
  See [Big Picture](big-picture.md#emulation).

Titles come from the file names, without tags like `(USA)` or `[!]`; disc numbers are kept. Discs listed
in a `.m3u` or `.cue` file aren't shown separately. Extracted Xbox 360 games (`default.xex`) and Wii U games
(`code/*.rpx`) are named after their folder. Covers come from
[libretro-thumbnails](https://github.com/libretro-thumbnails).

## Per-game emulator and core

In a game's settings, the **Emulation** section lets you use another installed emulator for that game, and
for RetroArch, another core (for example `bsnes` instead of `snes9x`). In Big Picture, the same options are
under **X → Properties**.

GameMode, MangoHud, Gamescope, environment variables and launch arguments work for emulated games too.
Launch arguments are passed to the emulator, before the ROM.

## Quitting a game with the controller

- **RetroArch**: press **Select + Start**. NexusDeck sets this combo when it starts RetroArch, without
  changing your RetroArch configuration.
- **Other emulators**: **hold Select + Start for about 1.5 seconds**. NexusDeck reads the controller
  directly, so it works while the emulator has focus:
  - on **Linux**, with Xbox, PlayStation and Switch controllers;
  - on **Windows**, through XInput: Xbox controllers and controllers presented as Xbox (Steam Input,
    DS4Windows and similar).

  The emulator gets a normal close request first, so it can save memory cards and settings; if it doesn't
  close within 8 seconds, it is stopped.

## Flatpak emulators and your ROM folders

Flatpak emulators can't always see your files. For every launch, NexusDeck gives the emulator access to
the system's ROM folder (for example `~/ROMs/ps2`), and to the real location when that folder is a link to
another drive. The access lasts only for that launch; the emulator's permissions don't change.

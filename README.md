<div align="left">
  <h1>🎮 NexusDeck</h1>
  <p><strong>All your gaming in one place.</strong></p>
  <p>
    A fast, native game launcher for <strong>Linux</strong> and <strong>Windows</strong>, written in <strong>Rust</strong> with a <a href="https://slint.dev">Slint</a> interface (no WebView), featuring both a sleek Desktop library and a console-style <strong>Big Picture</strong> mode.
  </p>
  <p>
    🌐 <a href="https://mavericul.github.io/nexus-deck/"><strong>Website</strong></a> &nbsp;·&nbsp; 📥 <a href="../../releases/latest"><strong>Download</strong></a>
  </p>
</div>

---

## 🚀 NexusDeck 2

NexusDeck 2.0 replaces the Tauri (WebView) app with a native interface drawn by the GPU, on top of the same Rust core (`crates/nexusdeck-core`). Same library, same themes, same features, with a much smaller download, a faster start and a fraction of the memory. Your library, playtime, themes and settings carry over on the first start.

The 1.x Tauri app is archived in the [`tauri-legacy`](../../tree/tauri-legacy) branch; its releases (`v1.x`) stay on the Releases page.

---

## ✨ Features

### 📚 Unified Game Library
* **Steam Integration**: Automatically detects installed and uninstalled Steam games, enriches missing titles/artwork, and displays live **ProtonDB** compatibility badges on Linux.
* **Epic Games Integration**: Full login and library sync powered by [`legendary`](https://github.com/derrod/legendary), including disk-space verification, pause/resume downloads, progress tracking, and clean uninstallation.
* **GOG Integration**: Log in, sync your GOG library, install and update games, with cloud save sync.
* **itch.io, Amazon, EA, Ubisoft and Battle.net**: Connect itch.io with an API key and Amazon Games / Prime Gaming through nile; set up the official EA app, Ubisoft Connect and Battle.net in their own prefix and play their games from the same library.
* **Emulation**: Emulator Manager with ROM folders, per-system emulators and RetroArch cores, BIOS import and ROM scanning.
* **Lutris & Custom Games** (Linux): Auto-scans existing Lutris libraries, installs Windows `.exe` setups via the built-in **Installer Wizard**, or lets you add custom native/Windows executables manually.
* **Collections, Favorites & Search**: Organize games into collections, filter by store or status, hide titles, and track playtime automatically.
* **Game Page**: Play stats with a per-day chart, recent sessions, **HowLongToBeat** times, size on disk, a description from Steam or PCGamingWiki, save backups and your own notes for every game.
* **Dashboard**: Weekly and monthly play statistics, a donut chart of your top games, most played games of all time, disk usage per game, and one-click cleanup of unused runners, orphaned Wine prefixes and Steam shader caches.
* **Discord Rich Presence** (optional): Show what you're playing on your Discord profile.
* **Download Queue**: Queue up to 3 Epic / GOG downloads, with an optional speed limit for GOG and GE-Proton downloads.
* **Shortcuts**: Create desktop shortcuts (`.desktop` / `.lnk`) or add any game to Steam as a non-Steam game, with artwork.

### 📺 Big Picture Mode
* Fullscreen, couch-friendly interface designed for **Gamepad / Controller**, with Xbox, PlayStation and Nintendo button glyphs.
* Full **keyboard** control: arrows to move, `Enter` to launch, `Esc` to go back, `A` for game options, `S` to search, `W` for settings, `Q` / `E` to switch tabs. The hints at the bottom follow the last device you used.
* Built-in **On-Screen Keyboard** for searching your library directly with a controller.
* Quick Settings, live system status (**Wi-Fi / Ethernet**, **battery**, controller battery) and per-game launch properties.

### 🐧 Linux Compatibility & Runner Management
* **Runner Manager**: Auto-detects system Wine, Lutris Wine, and Steam Proton installations, and lets you download and manage **GE-Proton** releases directly inside NexusDeck, with a notification and one-click install when a new GE-Proton is released.
* **Per-Game Tweaks**: Toggle **Feral GameMode**, **MangoHud**, **DXVK**, **VKD3D**, **Esync**, **Fsync**, **FSR Upscaling**, **Gamescope**, **BattlEye**, and **Easy Anti-Cheat**, or configure custom **DLL overrides** and **environment variables**.
* **Wine Prefix Utilities**: Launch `.exe` mods/patches inside a game's prefix or open `winetricks`, `winecfg`, `regedit`, `taskmgr`, `control`, or a terminal with one click.

### 💾 Save Backups & Shareable Profiles
* **Save Backup Manager**: Create, restore, and manage compressed save-game archives with automatic save-folder detection (based on the [Ludusavi manifest](https://github.com/mtkennerly/ludusavi-manifest)), pre-restore safety backups, and optional automatic backups before every launch.
* **Config Profiles**: Export and import per-game configuration profiles (runner, launch arguments, and environment tweaks).

### 🎨 Customization & Built-in Updater
* **Theme engine** with preset themes, a studio for building custom themes and import/export custom theme profiles.
* **Blur effects** with a Performance Mode for slower machines, a choice of text fonts, UI scaling, and font-size controls.
* **System Tray Support**: Minimize on game launch, close to tray, or start in the background.
* **Multi-Language UI**: **English**, **Deutsch**, **Español**, **Français**, **Italiano**, **Polski**, **Português**, **Română** and **Українська**, each with its flag in the language picker.
* **In-App Updater**: Automatic update checks at startup and every 6 hours, with an **Install now / Install later** card; the AppImage and the Windows installer update themselves from GitHub Releases.
* *...plus a hidden 🐧 Easter Egg waiting to be discovered!*

---

## 📦 Installation

Download the latest release from the [**Releases**](../../releases) page:

* **Linux, any distribution**: `NexusDeck-<version>-x86_64.AppImage` (make it executable and run it; it adds itself to the application menu)
* **Arch / CachyOS**: the `PKGBUILD` attached to the release (`makepkg -si`), or the `.tar.gz` archive
* **Windows 10 / 11**: `NexusDeck-<version>-x64-setup.exe`, or the portable `.zip`

Every file has a `.sha256` checksum next to it.

### Optional Runtime Dependencies (Linux)
For full functionality on Linux, having the following packages installed on your system is recommended:
* `legendary` — required for Epic Games library sync & downloads (`pip install legendary-gl` or via your distro's package manager)
* `wine` / `winetricks` — required for running Windows executables and Wine tools
* `gamemode` — required for per-game/global Feral GameMode optimizations
* `mangohud` — required for the in-game FPS & hardware overlay

On Windows, Epic Games needs `legendary` too (`pip install legendary-gl`).

---

## 🛠️ Building from Source

### Prerequisites
* [Rust & Cargo](https://rustup.rs/) (latest stable)
* Linux: GTK 3 and libayatana-appindicator (tray), fontconfig, libxkbcommon, Wayland / X11 and ALSA development packages
  (Arch: `pacman -S gtk3 libayatana-appindicator fontconfig freetype2 libxkbcommon wayland libglvnd alsa-lib`)

### Steps
```bash
git clone https://github.com/mavericul/nexus-deck.git
cd nexus-deck
cargo run --release --manifest-path app/Cargo.toml
```

`-- --bp` starts directly in Big Picture. More details (packaging, the release workflow, every screen) are in [`app/README.md`](app/README.md).

---

### 🗺️ Coming Next
* Additional store integrations and community refinements
* More QOL improvements in the UI

---

## 📄 License
Distributed under the MIT License. See `LICENSE` for more information.
